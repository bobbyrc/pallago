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
/// when it returns `Some`. `fail_on(n)` makes the n-th launch (0-based) fail.
#[derive(Default)]
pub struct FakeLauncher {
    configs: Mutex<Vec<HelperConfig>>,
    channels: Mutex<Vec<Arc<FakeChannel>>>,
    queued: Mutex<VecDeque<Launched>>,
    fail_on: Mutex<Option<usize>>,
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
        *self.fail_on.lock().unwrap() = Some(n);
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
        if *self.fail_on.lock().unwrap() == Some(n) {
            return Err(io::Error::other("launch failed"));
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
}

/// A fresh temp directory for one test, removed by the caller or left in the OS temp dir.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pallago-test-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
