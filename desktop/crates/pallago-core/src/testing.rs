//! Test fakes shared by every module's tests (the former Swift `TestSupport` and the fakes inside the
//! former Swift test files). Timers use tokio's paused clock (`#[tokio::test(start_paused = true)]`)
//! instead of the former Swift `ManualSleeper`.
#![allow(dead_code)] // each module's tests use a different subset

use crate::seams::*;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};

// ---------- Processes ----------

/// A fake child process. Push stdout lines with `push`, end the process with `finish`.
pub struct FakeChannel {
    sent: Mutex<Vec<String>>,
    stopped: Mutex<bool>,
    fail_sends: Mutex<bool>,
    out: Mutex<Option<mpsc::UnboundedSender<String>>>,
}

impl FakeChannel {
    /// The channel and the receiving end a launcher hands out.
    pub fn new() -> (Arc<FakeChannel>, Lines) {
        let (tx, rx) = mpsc::unbounded_channel();
        let channel = Arc::new(FakeChannel {
            sent: Mutex::new(Vec::new()),
            stopped: Mutex::new(false),
            fail_sends: Mutex::new(false),
            out: Mutex::new(Some(tx)),
        });
        (channel, rx)
    }

    /// A channel that has already printed these lines and exited, like a finished one-shot script.
    pub fn finished(lines: &[&str]) -> (Arc<FakeChannel>, Lines) {
        let (channel, rx) = FakeChannel::new();
        for line in lines {
            channel.push(line);
        }
        channel.finish();
        (channel, rx)
    }

    pub fn push(&self, line: &str) {
        if let Some(tx) = self.out.lock().unwrap().as_ref() {
            let _ = tx.send(line.to_string());
        }
    }

    /// The process exits: `Lines` ends after the lines already pushed.
    pub fn finish(&self) {
        self.out.lock().unwrap().take();
    }

    pub fn set_fail_sends(&self, fail: bool) {
        *self.fail_sends.lock().unwrap() = fail;
    }

    pub fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }

    /// The "cmd" of each sent JSON line.
    pub fn commands(&self) -> Vec<String> {
        self.sent()
            .iter()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v.get("cmd").and_then(|c| c.as_str()).map(str::to_string))
            .collect()
    }

    pub fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap()
    }
}

impl HelperChannel for FakeChannel {
    fn send(&self, line: &str) -> Result<(), HelperClosed> {
        if *self.fail_sends.lock().unwrap() {
            return Err(HelperClosed);
        }
        self.sent.lock().unwrap().push(line.to_string());
        Ok(())
    }

    fn stop(&self) {
        *self.stopped.lock().unwrap() = true;
    }
}

type Script = Box<dyn Fn(&HelperConfig) -> Option<Vec<String>> + Send + Sync>;

/// Records every launch's config. Hands out queued channels first; after that a fresh
/// `FakeChannel` each time, which `script` may answer at once (its lines pushed, then finished)
/// when it returns `Some`. `fail_on(n)` makes the n-th launch (0-based) fail; `missing_on(n)` makes
/// it fail as a program that isn't there would.
#[derive(Default)]
pub struct FakeLauncher {
    configs: Mutex<Vec<HelperConfig>>,
    channels: Mutex<Vec<Arc<FakeChannel>>>,
    queued: Mutex<VecDeque<Launched>>,
    fail_on: Mutex<Option<(usize, io::ErrorKind)>>,
    script: Mutex<Option<Script>>,
}

impl FakeLauncher {
    pub fn new() -> Arc<FakeLauncher> {
        Arc::new(FakeLauncher::default())
    }

    pub fn queue(&self, launched: (Arc<FakeChannel>, Lines)) {
        self.channels.lock().unwrap().push(launched.0.clone());
        self.queued
            .lock()
            .unwrap()
            .push_back((launched.0, launched.1));
    }

    pub fn fail_on(&self, n: usize) {
        *self.fail_on.lock().unwrap() = Some((n, io::ErrorKind::Other));
    }

    // snes-sni:
    pub fn missing_on(&self, n: usize) {
        *self.fail_on.lock().unwrap() = Some((n, io::ErrorKind::NotFound));
    }

    pub fn script(&self, f: impl Fn(&HelperConfig) -> Option<Vec<String>> + Send + Sync + 'static) {
        *self.script.lock().unwrap() = Some(Box::new(f));
    }

    pub fn configs(&self) -> Vec<HelperConfig> {
        self.configs.lock().unwrap().clone()
    }

    /// Every channel handed out or queued, in order.
    pub fn channels(&self) -> Vec<Arc<FakeChannel>> {
        self.channels.lock().unwrap().clone()
    }

    pub fn launches(&self) -> usize {
        self.configs.lock().unwrap().len()
    }
}

impl Launcher for FakeLauncher {
    fn launch(&self, config: &HelperConfig) -> io::Result<Launched> {
        let n = self.configs.lock().unwrap().len();
        if let Some((at, kind)) = *self.fail_on.lock().unwrap()
            && at == n
        {
            return Err(io::Error::new(kind, "launch failed"));
        }
        self.configs.lock().unwrap().push(config.clone());
        if let Some(launched) = self.queued.lock().unwrap().pop_front() {
            return Ok(launched);
        }
        let (channel, rx) = FakeChannel::new();
        if let Some(lines) = self.script.lock().unwrap().as_ref().and_then(|f| f(config)) {
            for line in &lines {
                channel.push(line);
            }
            channel.finish();
        }
        self.channels.lock().unwrap().push(channel.clone());
        Ok((channel, rx))
    }
}

pub fn config(executable: &str, arguments: &[&str]) -> HelperConfig {
    HelperConfig {
        executable: PathBuf::from(executable),
        arguments: arguments.iter().map(|s| s.to_string()).collect(),
        working_directory: PathBuf::from("/"),
        environment: BTreeMap::new(),
    }
}

// ---------- WebSocket ----------

/// Hands out scripted frames, then either errors (`closes`) or waits until `close` is called.
pub struct FakeTransport {
    queue: Mutex<VecDeque<String>>,
    closes: bool,
    sent: Mutex<Vec<String>>,
    closed: watch::Sender<bool>,
}

impl FakeTransport {
    pub fn new(frames: &[&str], closes: bool) -> Arc<FakeTransport> {
        Arc::new(FakeTransport {
            queue: Mutex::new(frames.iter().map(|s| s.to_string()).collect()),
            closes,
            sent: Mutex::new(Vec::new()),
            closed: watch::channel(false).0,
        })
    }

    /// Adds a frame for a later `receive`.
    pub fn push(&self, frame: &str) {
        self.queue.lock().unwrap().push_back(frame.to_string());
        self.closed.send_modify(|_| {}); // wakes a waiting receive
    }

    pub fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }

    /// The "cmd" of the first packet in each sent frame.
    pub fn sent_commands(&self) -> Vec<String> {
        self.sent()
            .iter()
            .filter_map(|t| serde_json::from_str::<serde_json::Value>(t).ok())
            .filter_map(|v| v.get(0)?.get("cmd")?.as_str().map(str::to_string))
            .collect()
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }
}

fn closed_error() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "closed")
}

impl Transport for FakeTransport {
    fn send(&self, text: String) -> BoxFuture<'_, io::Result<()>> {
        self.sent.lock().unwrap().push(text);
        Box::pin(async { Ok(()) })
    }

    fn receive(&self) -> BoxFuture<'_, io::Result<String>> {
        Box::pin(async move {
            let mut changes = self.closed.subscribe();
            loop {
                if let Some(frame) = self.queue.lock().unwrap().pop_front() {
                    return Ok(frame);
                }
                if self.closes || *changes.borrow_and_update() {
                    return Err(closed_error());
                }
                if changes.changed().await.is_err() {
                    return Err(closed_error());
                }
            }
        })
    }

    fn close(&self) {
        self.closed.send_replace(true);
    }
}

/// Hands out the given transports in order; records each URL and when it was asked (tokio's
/// clock, so back-off delays can be read off a paused clock). URLs whose scheme is in `failing`
/// fail to open.
pub struct FakeConnector {
    pending: Mutex<VecDeque<Arc<FakeTransport>>>,
    failing: Vec<String>,
    asked: Mutex<Vec<(String, tokio::time::Instant)>>,
    handed_out: Mutex<Vec<Arc<FakeTransport>>>,
}

impl FakeConnector {
    pub fn new(transports: Vec<Arc<FakeTransport>>, failing: &[&str]) -> Arc<FakeConnector> {
        Arc::new(FakeConnector {
            pending: Mutex::new(transports.into()),
            failing: failing.iter().map(|s| s.to_string()).collect(),
            asked: Mutex::new(Vec::new()),
            handed_out: Mutex::new(Vec::new()),
        })
    }

    pub fn urls(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(u, _)| u.clone())
            .collect()
    }

    pub fn times(&self) -> Vec<tokio::time::Instant> {
        self.asked.lock().unwrap().iter().map(|(_, t)| *t).collect()
    }

    pub fn handed_out(&self) -> Vec<Arc<FakeTransport>> {
        self.handed_out.lock().unwrap().clone()
    }
}

impl Connector for FakeConnector {
    fn connect(&self, url: String) -> BoxFuture<'static, io::Result<Arc<dyn Transport>>> {
        self.asked
            .lock()
            .unwrap()
            .push((url.clone(), tokio::time::Instant::now()));
        let scheme = url.split("://").next().unwrap_or("").to_string();
        let result: io::Result<Arc<dyn Transport>> = if self.failing.contains(&scheme) {
            Err(closed_error())
        } else {
            match self.pending.lock().unwrap().pop_front() {
                Some(t) => {
                    self.handed_out.lock().unwrap().push(t.clone());
                    Ok(t)
                }
                None => Err(closed_error()),
            }
        };
        Box::pin(async move { result })
    }
}

// ---------- HTTP ----------

type Answer = Result<(u16, Vec<u8>), FetchError>;

/// Answers each URL from a table (404 with an empty body when missing); records what was asked.
#[derive(Default)]
pub struct FakeFetch {
    answers: Mutex<BTreeMap<String, Answer>>,
    asked: Mutex<Vec<String>>,
    // runfix-setup:
    /// When set, `get_counting` reports a body this many bytes at a time.
    chunk: Mutex<Option<usize>>,
}

impl FakeFetch {
    pub fn new() -> Arc<FakeFetch> {
        Arc::new(FakeFetch::default())
    }

    pub fn answer(&self, url: &str, status: u16, body: impl Into<Vec<u8>>) {
        self.answers
            .lock()
            .unwrap()
            .insert(url.to_string(), Ok((status, body.into())));
    }

    pub fn fail(&self, url: &str, error: FetchError) {
        self.answers
            .lock()
            .unwrap()
            .insert(url.to_string(), Err(error));
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    // runfix-setup:
    /// Bodies arrive `bytes` at a time, each counted, instead of all at once.
    pub fn in_chunks(&self, bytes: usize) {
        *self.chunk.lock().unwrap() = Some(bytes);
    }
}

impl Fetch for FakeFetch {
    fn get(&self, url: String) -> BoxFuture<'_, Result<(u16, Vec<u8>), FetchError>> {
        self.asked.lock().unwrap().push(url.clone());
        let answer = self
            .answers
            .lock()
            .unwrap()
            .get(&url)
            .cloned()
            .unwrap_or(Ok((404, Vec::new())));
        Box::pin(async move { answer })
    }

    // runfix-setup: counts the body in the chunks the test chose, in order.
    fn get_counting<'a>(
        &'a self,
        url: String,
        got: &'a (dyn Fn(u64) + Send + Sync),
    ) -> BoxFuture<'a, Result<(u16, Vec<u8>), FetchError>> {
        let chunk = *self.chunk.lock().unwrap();
        Box::pin(async move {
            let answer = self.get(url).await;
            if let Ok((_, body)) = &answer {
                let len = body.len();
                let step = chunk.unwrap_or(len).max(1);
                for end in (step..len).step_by(step).chain([len]) {
                    got(end as u64);
                }
            }
            answer
        })
    }
}

/// A fresh temp directory for one test, removed by the caller or left in the OS temp dir.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pallago-test-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// twitch:
// ---------- Twitch ----------

/// A fake keychain. `unavailable` fails every call; `set_fail` fails only `set`.
pub struct FakeKeychain {
    unavailable: bool,
    fail_set: Mutex<bool>,
    secrets: Mutex<BTreeMap<String, String>>,
    ops: Mutex<Vec<String>>,
}

impl FakeKeychain {
    pub fn new() -> Arc<FakeKeychain> {
        Arc::new(FakeKeychain::with(false))
    }

    pub fn unavailable() -> Arc<FakeKeychain> {
        Arc::new(FakeKeychain::with(true))
    }

    fn with(unavailable: bool) -> FakeKeychain {
        FakeKeychain {
            unavailable,
            fail_set: Mutex::new(false),
            secrets: Mutex::new(BTreeMap::new()),
            ops: Mutex::new(Vec::new()),
        }
    }

    pub fn set_fail(&self, fail: bool) {
        *self.fail_set.lock().unwrap() = fail;
    }

    pub fn stored(&self, key: &str) -> Option<String> {
        self.secrets.lock().unwrap().get(key).cloned()
    }

    /// Every call so far, in order: "get twitch", "set twitch" or "delete twitch".
    pub fn ops(&self) -> Vec<String> {
        self.ops.lock().unwrap().clone()
    }
}

impl Keychain for FakeKeychain {
    fn get(&self, key: &str) -> Result<Option<String>, KeychainError> {
        self.ops.lock().unwrap().push("get twitch".to_string());
        if self.unavailable {
            return Err(KeychainError::Unavailable);
        }
        Ok(self.stored(key))
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        self.ops.lock().unwrap().push("set twitch".to_string());
        if self.unavailable {
            return Err(KeychainError::Unavailable);
        }
        if *self.fail_set.lock().unwrap() {
            return Err(KeychainError::Failed);
        }
        self.secrets
            .lock()
            .unwrap()
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), KeychainError> {
        self.ops.lock().unwrap().push("delete twitch".to_string());
        if self.unavailable {
            return Err(KeychainError::Unavailable);
        }
        self.secrets.lock().unwrap().remove(key);
        Ok(())
    }
}

/// A scriptable fake Twitch. Routes are "{METHOD} {url without query string}".
#[derive(Default)]
pub struct FakeTwitch {
    routes: Mutex<BTreeMap<String, VecDeque<Answer>>>,
    delays: Mutex<BTreeMap<String, std::time::Duration>>,
    requests: Mutex<Vec<HttpRequest>>,
}

fn route_of(method: &str, url: &str) -> String {
    format!("{method} {}", url.split('?').next().unwrap_or(url))
}

impl FakeTwitch {
    pub fn new() -> Arc<FakeTwitch> {
        Arc::new(FakeTwitch::default())
    }

    /// Queues an answer for the route. `Value::Null` is an empty body.
    pub fn reply(&self, method: &str, url: &str, status: u16, body: serde_json::Value) {
        let bytes = if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&body).unwrap()
        };
        self.push(route_of(method, url), Ok((status, bytes)));
    }

    /// Queues a transport error for the route.
    pub fn fail(&self, method: &str, url: &str, error: FetchError) {
        self.push(route_of(method, url), Err(error));
    }

    /// Requests on the route wait this long before they are answered.
    pub fn delay(&self, method: &str, url: &str, delay: std::time::Duration) {
        self.delays
            .lock()
            .unwrap()
            .insert(route_of(method, url), delay);
    }

    fn push(&self, route: String, answer: Answer) {
        self.routes
            .lock()
            .unwrap()
            .entry(route)
            .or_default()
            .push_back(answer);
    }

    /// The front answer, which is removed unless it is the last one left.
    fn take(&self, route: &str) -> Answer {
        let mut routes = self.routes.lock().unwrap();
        match routes.get_mut(route) {
            Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
            Some(queue) if !queue.is_empty() => queue.front().unwrap().clone(),
            _ => {
                let body = serde_json::json!({"status": 404, "message": "Not Found"});
                Ok((404, serde_json::to_vec(&body).unwrap()))
            }
        }
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self, method: &str, url: &str) -> usize {
        let route = route_of(method, url);
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| route_of(request.method, &request.url) == route)
            .count()
    }

    /// The fields of an `application/x-www-form-urlencoded` body, percent-decoded.
    pub fn form(request: &HttpRequest) -> BTreeMap<String, String> {
        let body = request.body.as_deref().unwrap_or("");
        body.split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                (form_decode(key), form_decode(value))
            })
            .collect()
    }

    /// A header's value; the name is matched case-insensitively.
    pub fn header(request: &HttpRequest, name: &str) -> Option<String> {
        request
            .headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    }
}

impl Http for FakeTwitch {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, FetchError>> {
        let route = route_of(request.method, &request.url);
        self.requests.lock().unwrap().push(request);
        let answer = self.take(&route);
        let delay = self.delays.lock().unwrap().get(&route).copied();
        Box::pin(async move {
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            answer.map(|(status, body)| HttpResponse { status, body })
        })
    }
}

/// Decodes `+` as a space and `%XX` escapes; a malformed escape is kept as it is.
fn form_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const TWITCH_TIMESTAMP: &str = "2026-12-13T12:00:00Z";

fn es_metadata(message_id: &str, message_type: &str) -> serde_json::Value {
    serde_json::json!({
        "message_id": message_id,
        "message_type": message_type,
        "message_timestamp": TWITCH_TIMESTAMP,
    })
}

fn es_subscription(kind: &str, status: &str) -> serde_json::Value {
    serde_json::json!({
        "id": "sub-1",
        "status": status,
        "type": kind,
        "version": "1",
        "cost": 0,
        "condition": {},
        "transport": {"method": "websocket", "session_id": "s"},
        "created_at": TWITCH_TIMESTAMP,
    })
}

/// The EventSub `session_welcome` message.
pub fn es_welcome(session_id: &str, keepalive_seconds: u64) -> String {
    serde_json::json!({
        "metadata": es_metadata(&uuid::Uuid::new_v4().to_string(), "session_welcome"),
        "payload": {"session": {
            "id": session_id,
            "status": "connected",
            "connected_at": TWITCH_TIMESTAMP,
            "keepalive_timeout_seconds": keepalive_seconds,
            "reconnect_url": null,
        }},
    })
    .to_string()
}

/// The EventSub `session_keepalive` message.
pub fn es_keepalive() -> String {
    serde_json::json!({
        "metadata": es_metadata(&uuid::Uuid::new_v4().to_string(), "session_keepalive"),
        "payload": {},
    })
    .to_string()
}

/// An EventSub `notification` for `kind`, with a fresh message id.
pub fn es_notification(kind: &str, event: serde_json::Value) -> String {
    es_notification_with_id(&uuid::Uuid::new_v4().to_string(), kind, event)
}

/// An EventSub `notification` with a fixed message id, for duplicate tests.
pub fn es_notification_with_id(message_id: &str, kind: &str, event: serde_json::Value) -> String {
    let mut metadata = es_metadata(message_id, "notification");
    metadata["subscription_type"] = serde_json::json!(kind);
    metadata["subscription_version"] = serde_json::json!("1");
    serde_json::json!({
        "metadata": metadata,
        "payload": {"subscription": es_subscription(kind, "enabled"), "event": event},
    })
    .to_string()
}

/// The EventSub `session_reconnect` message, pointing at `url`.
pub fn es_reconnect(url: &str) -> String {
    serde_json::json!({
        "metadata": es_metadata(&uuid::Uuid::new_v4().to_string(), "session_reconnect"),
        "payload": {"session": {
            "id": "s",
            "status": "reconnecting",
            "keepalive_timeout_seconds": null,
            "reconnect_url": url,
            "connected_at": TWITCH_TIMESTAMP,
        }},
    })
    .to_string()
}

/// The EventSub `revocation` message for `kind`, with the subscription in `status`.
pub fn es_revocation(kind: &str, status: &str) -> String {
    let mut metadata = es_metadata(&uuid::Uuid::new_v4().to_string(), "revocation");
    metadata["subscription_type"] = serde_json::json!(kind);
    serde_json::json!({
        "metadata": metadata,
        "payload": {"subscription": es_subscription(kind, status)},
    })
    .to_string()
}

#[cfg(test)]
mod twitch_fake_tests {
    use super::*;

    fn request(method: &'static str, url: &str, body: Option<&str>) -> HttpRequest {
        HttpRequest {
            method,
            url: url.to_string(),
            headers: vec![(
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            )],
            body: body.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn queued_answers_are_taken_in_order_and_the_last_one_repeats() {
        let twitch = FakeTwitch::new();
        let url = "https://id.twitch.tv/oauth2/token";
        twitch.reply("POST", url, 500, serde_json::json!({"n": 1}));
        twitch.reply("POST", url, 200, serde_json::json!({"n": 2}));

        let mut statuses = Vec::new();
        for _ in 0..3 {
            let response = twitch.send(request("POST", url, None)).await.unwrap();
            statuses.push(response.status);
        }
        assert_eq!(statuses, vec![500, 200, 200]);
        assert_eq!(twitch.count("POST", url), 3);
    }

    #[tokio::test]
    async fn unanswered_route_is_404_and_query_string_is_ignored() {
        let twitch = FakeTwitch::new();
        let missing = twitch
            .send(request("GET", "https://api.twitch.tv/helix/users", None))
            .await
            .unwrap();
        assert_eq!(missing.status, 404);

        twitch.reply(
            "GET",
            "https://api.twitch.tv/helix/users",
            200,
            serde_json::Value::Null,
        );
        let answered = twitch
            .send(request(
                "GET",
                "https://api.twitch.tv/helix/users?login=a",
                None,
            ))
            .await
            .unwrap();
        assert_eq!(answered.status, 200);
        assert!(answered.body.is_empty());
    }

    #[tokio::test]
    async fn fail_answers_with_the_error() {
        let twitch = FakeTwitch::new();
        twitch.fail(
            "GET",
            "https://api.twitch.tv/helix/users",
            FetchError::Offline,
        );
        let result = twitch
            .send(request("GET", "https://api.twitch.tv/helix/users", None))
            .await;
        assert_eq!(result.err(), Some(FetchError::Offline));
    }

    #[test]
    fn form_decodes_percent_escapes_and_plus() {
        let req = request(
            "POST",
            "https://id.twitch.tv/oauth2/token",
            Some("grant_type=refresh_token&refresh_token=a%2Bb+c%21"),
        );
        let form = FakeTwitch::form(&req);
        assert_eq!(
            form.get("grant_type").map(String::as_str),
            Some("refresh_token")
        );
        assert_eq!(
            form.get("refresh_token").map(String::as_str),
            Some("a+b c!")
        );
    }

    #[test]
    fn header_lookup_ignores_case() {
        let req = request("GET", "https://api.twitch.tv/helix/users", None);
        assert_eq!(
            FakeTwitch::header(&req, "content-type").as_deref(),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(FakeTwitch::header(&req, "Client-Id"), None);
    }

    #[test]
    fn keychain_stores_reads_and_deletes() {
        let keychain = FakeKeychain::new();
        assert_eq!(keychain.get("refresh").unwrap(), None);
        keychain.set("refresh", "secret").unwrap();
        assert_eq!(keychain.get("refresh").unwrap().as_deref(), Some("secret"));
        assert_eq!(keychain.stored("refresh").as_deref(), Some("secret"));
        keychain.delete("refresh").unwrap();
        keychain.delete("refresh").unwrap();
        assert_eq!(keychain.stored("refresh"), None);
        assert_eq!(
            keychain.ops(),
            vec![
                "get twitch",
                "set twitch",
                "get twitch",
                "delete twitch",
                "delete twitch"
            ]
        );
    }

    #[test]
    fn keychain_failure_modes() {
        let keychain = FakeKeychain::new();
        keychain.set_fail(true);
        assert_eq!(keychain.set("refresh", "x"), Err(KeychainError::Failed));
        assert_eq!(keychain.stored("refresh"), None);

        let gone = FakeKeychain::unavailable();
        assert_eq!(gone.get("refresh"), Err(KeychainError::Unavailable));
        assert_eq!(gone.set("refresh", "x"), Err(KeychainError::Unavailable));
        assert_eq!(gone.delete("refresh"), Err(KeychainError::Unavailable));
        assert_eq!(gone.ops().len(), 3);
    }

    #[test]
    fn eventsub_builders_produce_the_message_types() {
        let welcome: serde_json::Value = serde_json::from_str(&es_welcome("sess-1", 10)).unwrap();
        assert_eq!(welcome["metadata"]["message_type"], "session_welcome");
        assert_eq!(welcome["payload"]["session"]["id"], "sess-1");
        assert_eq!(
            welcome["payload"]["session"]["keepalive_timeout_seconds"],
            10
        );

        let note: serde_json::Value = serde_json::from_str(&es_notification_with_id(
            "m-1",
            "channel.follow",
            serde_json::json!({"x": 1}),
        ))
        .unwrap();
        assert_eq!(note["metadata"]["message_id"], "m-1");
        assert_eq!(note["metadata"]["subscription_type"], "channel.follow");
        assert_eq!(note["payload"]["subscription"]["type"], "channel.follow");
        assert_eq!(note["payload"]["event"]["x"], 1);

        let revoked: serde_json::Value =
            serde_json::from_str(&es_revocation("channel.follow", "authorization_revoked"))
                .unwrap();
        assert_eq!(revoked["metadata"]["message_type"], "revocation");
        assert_eq!(
            revoked["payload"]["subscription"]["status"],
            "authorization_revoked"
        );

        let reconnect: serde_json::Value =
            serde_json::from_str(&es_reconnect("wss://new")).unwrap();
        assert_eq!(
            reconnect["payload"]["session"]["reconnect_url"],
            "wss://new"
        );
    }
}
