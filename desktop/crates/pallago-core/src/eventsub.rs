//! twitch: the live event stream (EventSub over WebSocket), on the `Connector` and `Transport`
//! seams. A list of subscriptions goes in; typed events come out. The next project adds a
//! subscription and a `TwitchNotice` variant, nothing more.

use crate::seams::{BoxFuture, Connector, Transport};
use crate::twitch_api::ApiError;
use serde_json::Value;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use tokio::time::timeout;

pub const EVENTSUB_URL: &str = "wss://eventsub.wss.twitch.tv/ws";

/// Twitch closes a connection that has not been subscribed within this long of its welcome.
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
/// A connect that takes longer counts as lost, or a hung connect would stall the stream forever.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Seconds to wait before each reconnect; the last one repeats.
const RETRY_DELAYS: [u64; 5] = [1, 2, 4, 8, 15];
/// How many message ids are remembered, to skip a message Twitch resends.
const SEEN_IDS: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    /// e.g. "channel.prediction.begin".
    pub kind: String,
    pub version: String,
    /// The subscription's `condition` object.
    pub condition: serde_json::Value,
}

/// Begin, lock and end of predictions on this channel, version 1.
pub fn prediction_subscriptions(broadcaster_id: &str) -> Vec<Subscription> {
    ["begin", "lock", "end"]
        .into_iter()
        .map(|stage| Subscription {
            kind: format!("channel.prediction.{stage}"),
            version: "1".to_string(),
            condition: serde_json::json!({ "broadcaster_user_id": broadcaster_id }),
        })
        .collect()
}

/// A notification pallago understands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwitchNotice {
    PredictionBegan {
        id: String,
    },
    PredictionLocked {
        id: String,
    },
    /// `resolved`: false when it was canceled.
    PredictionEnded {
        id: String,
        resolved: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    /// Subscribed on a new session. `resync`: this follows a drop (not the first connection, and
    /// not a seamless `session_reconnect`), so events may have been missed: re-read the current
    /// prediction.
    Ready {
        resync: bool,
    },
    /// The connection is lost; reconnecting.
    Down,
    Notice(TwitchNotice),
    /// Twitch revoked a subscription; `status` is its reason, e.g. "authorization_revoked".
    Revoked {
        status: String,
    },
    /// Subscribing failed because the login is no longer accepted. The stream has stopped.
    SignedOut,
}

/// Subscribes `Subscription` on the session id; the app passes `Helix::subscribe`.
pub type SubscribeFn =
    Arc<dyn Fn(String, Subscription) -> BoxFuture<'static, Result<(), ApiError>> + Send + Sync>;

/// The sockets open now, shared by the task and `stop`.
type Live = Arc<Mutex<Vec<Arc<dyn Transport>>>>;

pub struct EventStream {
    task: Mutex<Option<JoinHandle<()>>>,
    live: Live,
}

impl EventStream {
    /// Spawns the stream's task on the current tokio runtime; it connects to `url`.
    pub fn start(
        connector: Arc<dyn Connector>,
        url: String,
        subscriptions: Vec<Subscription>,
        subscribe: SubscribeFn,
        events: UnboundedSender<StreamEvent>,
    ) -> EventStream {
        let live: Live = Arc::default();
        let session = Session {
            connector,
            url,
            subscriptions,
            subscribe,
            events,
            live: live.clone(),
            seen: VecDeque::new(),
            first: true,
            ready_sent: false,
            failures: 0,
        };
        let task = tokio::spawn(session.run_stream());
        EventStream {
            task: Mutex::new(Some(task)),
            live,
        }
    }

    /// Closes the socket and ends the task. Safe to call more than once.
    pub fn stop(&self) {
        let task = self.task.lock().unwrap().take();
        if let Some(task) = task {
            task.abort();
        }
        close_all(&self.live);
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Why a connection ended: `Lost` reconnects after a back-off, `Ended` finishes the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Lost,
    Ended,
}

/// The task's state, owned by the task alone.
struct Session {
    connector: Arc<dyn Connector>,
    url: String,
    subscriptions: Vec<Subscription>,
    subscribe: SubscribeFn,
    events: UnboundedSender<StreamEvent>,
    live: Live,
    /// The last `SEEN_IDS` message ids.
    seen: VecDeque<String>,
    /// No Ready has been sent yet, so the next one is not a resync.
    first: bool,
    /// A Ready went out and no Down has since: a lost connection owes its listener a Down.
    ready_sent: bool,
    failures: usize,
}

impl Session {
    async fn run_stream(mut self) {
        loop {
            let stop = match self.session().await {
                Err(stop) => stop,
                Ok(()) => Stop::Lost,
            };
            close_all(&self.live);
            if stop == Stop::Ended {
                return;
            }
            if std::mem::take(&mut self.ready_sent) && self.emit(StreamEvent::Down).is_err() {
                return;
            }
            let delay = RETRY_DELAYS[self.failures.min(RETRY_DELAYS.len() - 1)];
            tokio::time::sleep(Duration::from_secs(delay)).await;
            self.failures += 1;
        }
    }

    /// One fresh connection: welcome, subscribe, Ready, then read until it fails.
    async fn session(&mut self) -> Result<(), Stop> {
        let socket = self.open(self.url.clone()).await?;
        let (session_id, keepalive) = welcome(&socket).await.ok_or(Stop::Lost)?;
        for subscription in &self.subscriptions {
            match (self.subscribe)(session_id.clone(), subscription.clone()).await {
                Ok(()) => {}
                Err(ApiError::SignedOut) => {
                    let _ = self.events.send(StreamEvent::SignedOut);
                    return Err(Stop::Ended);
                }
                Err(_) => return Err(Stop::Lost),
            }
        }
        self.announce_ready()?;
        self.run(socket, keepalive).await
    }

    async fn open(&self, url: String) -> Result<Arc<dyn Transport>, Stop> {
        let socket = connect(self.connector.clone(), url).await?;
        self.live.lock().unwrap().push(socket.clone());
        Ok(socket)
    }

    fn announce_ready(&mut self) -> Result<(), Stop> {
        self.emit(StreamEvent::Ready {
            resync: !self.first,
        })?;
        self.first = false;
        self.failures = 0;
        self.ready_sent = true;
        Ok(())
    }

    /// Reads the socket until it fails, following Twitch's moves to a new session.
    async fn run(
        &mut self,
        mut socket: Arc<dyn Transport>,
        mut keepalive: Duration,
    ) -> Result<(), Stop> {
        loop {
            let text = match timeout(keepalive, socket.receive()).await {
                Ok(Ok(text)) => text,
                _ => return Err(Stop::Lost),
            };
            let Some(message) = self.accept(&text) else {
                continue;
            };
            if message_type(&message) == Some("session_reconnect") {
                let url = message["payload"]["session"]["reconnect_url"]
                    .as_str()
                    .filter(|url| twitch_reconnect_url(url))
                    .ok_or(Stop::Lost)?
                    .to_string();
                let (fresh, fresh_keepalive) = self.move_to(&socket, url).await?;
                self.close(&socket);
                socket = fresh;
                keepalive = fresh_keepalive;
            } else {
                self.deliver(&message)?;
            }
        }
    }

    /// Opens the reconnect URL and waits for its welcome while the old socket keeps being read.
    /// The new socket joins `live`; the caller closes the old one once this succeeds.
    async fn move_to(
        &mut self,
        old: &Arc<dyn Transport>,
        url: String,
    ) -> Result<(Arc<dyn Transport>, Duration), Stop> {
        let connecting = connect(self.connector.clone(), url);
        let fresh = self.during(old, connecting).await??;
        self.live.lock().unwrap().push(fresh.clone());
        let reading = fresh.clone();
        let welcomed = self
            .during(old, async move {
                timeout(WELCOME_TIMEOUT, reading.receive()).await
            })
            .await?;
        match welcomed {
            Ok(Ok(text)) => parse_welcome(&text)
                .map(|(_, keepalive)| (fresh, keepalive))
                .ok_or(Stop::Lost),
            _ => Err(Stop::Lost),
        }
    }

    /// Waits for `wait`, meanwhile delivering whatever the old socket sends. A failed read only
    /// stops reading it: the new socket decides whether the connection is lost.
    async fn during<T>(
        &mut self,
        old: &Arc<dyn Transport>,
        wait: impl Future<Output = T>,
    ) -> Result<T, Stop> {
        tokio::pin!(wait);
        let mut reading = true;
        loop {
            tokio::select! {
                output = &mut wait => return Ok(output),
                read = old.receive(), if reading => match read {
                    Ok(text) => {
                        if let Some(message) = self.accept(&text) {
                            self.deliver(&message)?;
                        }
                    }
                    Err(_) => reading = false,
                },
            }
        }
    }

    /// Parses a frame, or None when it is not JSON or Twitch has already sent its message id.
    fn accept(&mut self, text: &str) -> Option<Value> {
        let message: Value = serde_json::from_str(text).ok()?;
        if let Some(id) = message["metadata"]["message_id"].as_str() {
            if self.seen.iter().any(|seen| seen == id) {
                return None;
            }
            self.seen.push_back(id.to_string());
            if self.seen.len() > SEEN_IDS {
                self.seen.pop_front();
            }
        }
        Some(message)
    }

    fn deliver(&self, message: &Value) -> Result<(), Stop> {
        match message_type(message) {
            Some("notification") => match notice(message) {
                Some(notice) => self.emit(StreamEvent::Notice(notice)),
                None => Ok(()),
            },
            Some("revocation") => match message["payload"]["subscription"]["status"].as_str() {
                Some(status) => self.emit(StreamEvent::Revoked {
                    status: status.to_string(),
                }),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn close(&self, socket: &Arc<dyn Transport>) {
        socket.close();
        self.live
            .lock()
            .unwrap()
            .retain(|open| !Arc::ptr_eq(open, socket));
    }

    /// Fails with `Ended` when the listener has gone, which ends the task.
    fn emit(&self, event: StreamEvent) -> Result<(), Stop> {
        self.events.send(event).map_err(|_| Stop::Ended)
    }
}

fn close_all(live: &Live) {
    let sockets = std::mem::take(&mut *live.lock().unwrap());
    for socket in sockets {
        socket.close();
    }
}

/// Connects within `CONNECT_TIMEOUT`; a failed or hung connect is `Lost`.
/// A reconnect URL comes from the server, so follow it only to `wss` on twitch.tv.
fn twitch_reconnect_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "wss"
            && url
                .host_str()
                .is_some_and(|host| host == "twitch.tv" || host.ends_with(".twitch.tv"))
    })
}

async fn connect(connector: Arc<dyn Connector>, url: String) -> Result<Arc<dyn Transport>, Stop> {
    match timeout(CONNECT_TIMEOUT, connector.connect(url)).await {
        Ok(Ok(socket)) => Ok(socket),
        _ => Err(Stop::Lost),
    }
}

fn message_type(message: &Value) -> Option<&str> {
    message["metadata"]["message_type"].as_str()
}

/// The session id and keepalive window of a welcome frame, or None for any other frame.
fn parse_welcome(text: &str) -> Option<(String, Duration)> {
    let message: Value = serde_json::from_str(text).ok()?;
    if message_type(&message) != Some("session_welcome") {
        return None;
    }
    let session = &message["payload"]["session"];
    let id = session["id"].as_str()?.to_string();
    let seconds = session["keepalive_timeout_seconds"].as_u64()?;
    Some((id, Duration::from_secs(seconds)))
}

/// The welcome on a fresh socket, or None when none arrives within the timeout.
async fn welcome(socket: &Arc<dyn Transport>) -> Option<(String, Duration)> {
    let text = timeout(WELCOME_TIMEOUT, socket.receive())
        .await
        .ok()?
        .ok()?;
    parse_welcome(&text)
}

/// The notice a prediction notification stands for, or None for any other event.
fn notice(message: &Value) -> Option<TwitchNotice> {
    let event = &message["payload"]["event"];
    let id = event["id"].as_str()?.to_string();
    match message["metadata"]["subscription_type"].as_str()? {
        "channel.prediction.begin" => Some(TwitchNotice::PredictionBegan { id }),
        "channel.prediction.lock" => Some(TwitchNotice::PredictionLocked { id }),
        "channel.prediction.end" => Some(TwitchNotice::PredictionEnded {
            id,
            resolved: event["status"].as_str() == Some("resolved"),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        FakeConnector, FakeTransport, es_keepalive, es_notification, es_notification_with_id,
        es_reconnect, es_revocation, es_welcome,
    };
    use serde_json::json;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::{Instant, sleep};

    const URL: &str = "wss://eventsub.example/ws";

    /// (session id, subscription kind, when it was asked for), in order.
    type Calls = Arc<Mutex<Vec<(String, String, Instant)>>>;

    fn transport(frames: &[String], closes: bool) -> Arc<FakeTransport> {
        let refs: Vec<&str> = frames.iter().map(String::as_str).collect();
        FakeTransport::new(&refs, closes)
    }

    /// Records each subscribe; `verdict` gets the call's index (0-based) and answers it.
    fn recording(
        calls: Calls,
        verdict: impl Fn(usize) -> Result<(), ApiError> + Send + Sync + 'static,
    ) -> SubscribeFn {
        Arc::new(move |session: String, subscription: Subscription| {
            let index = {
                let mut calls = calls.lock().unwrap();
                calls.push((session, subscription.kind, Instant::now()));
                calls.len() - 1
            };
            let outcome = verdict(index);
            Box::pin(async move { outcome }) as BoxFuture<'static, Result<(), ApiError>>
        })
    }

    /// Hangs the connects that `hang` picks (by url and 0-based call index); the rest go to `inner`.
    struct HangingConnector {
        inner: Arc<FakeConnector>,
        hang: fn(&str, usize) -> bool,
        asked: Mutex<Vec<(String, Instant)>>,
    }

    impl HangingConnector {
        fn new(inner: Arc<FakeConnector>, hang: fn(&str, usize) -> bool) -> Arc<HangingConnector> {
            Arc::new(HangingConnector {
                inner,
                hang,
                asked: Mutex::default(),
            })
        }

        fn urls(&self) -> Vec<String> {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .map(|(url, _)| url.clone())
                .collect()
        }

        fn times(&self) -> Vec<Instant> {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .map(|(_, at)| *at)
                .collect()
        }
    }

    impl Connector for HangingConnector {
        fn connect(&self, url: String) -> BoxFuture<'static, std::io::Result<Arc<dyn Transport>>> {
            let index = {
                let mut asked = self.asked.lock().unwrap();
                asked.push((url.clone(), Instant::now()));
                asked.len() - 1
            };
            if (self.hang)(&url, index) {
                Box::pin(std::future::pending())
            } else {
                self.inner.connect(url)
            }
        }
    }

    fn start(
        connector: Arc<dyn Connector>,
        subscribe: SubscribeFn,
    ) -> (EventStream, UnboundedReceiver<StreamEvent>) {
        let (events, rx) = unbounded_channel();
        let stream = EventStream::start(
            connector,
            URL.to_string(),
            prediction_subscriptions("42"),
            subscribe,
            events,
        );
        (stream, rx)
    }

    async fn next(rx: &mut UnboundedReceiver<StreamEvent>) -> StreamEvent {
        timeout(Duration::from_secs(120), rx.recv())
            .await
            .expect("no event")
            .expect("stream ended")
    }

    #[tokio::test(start_paused = true)]
    async fn subscribes_all_three_on_welcome_then_reports_ready() {
        let socket = transport(&[es_welcome("sess-1", 10)], false);
        let connector = FakeConnector::new(vec![socket], &[]);
        let calls = Calls::default();
        let (stream, mut rx) = start(connector.clone(), recording(calls.clone(), |_| Ok(())));
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });

        let calls = calls.lock().unwrap().clone();
        let kinds: Vec<&str> = calls.iter().map(|(_, kind, _)| kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "channel.prediction.begin",
                "channel.prediction.lock",
                "channel.prediction.end"
            ]
        );
        assert!(calls.iter().all(|(session, _, _)| session == "sess-1"));
        let connected = connector.times()[0];
        assert!(
            calls
                .iter()
                .all(|(_, _, at)| *at - connected <= Duration::from_secs(10))
        );
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn maps_prediction_notifications_and_skips_unknown_and_duplicates() {
        let socket = transport(
            &[
                es_welcome("sess-1", 10),
                es_notification("channel.prediction.begin", json!({"id": "p1"})),
                es_notification("channel.prediction.lock", json!({"id": "p1"})),
                es_notification(
                    "channel.prediction.end",
                    json!({"id": "p1", "status": "resolved"}),
                ),
                es_notification(
                    "channel.prediction.end",
                    json!({"id": "p3", "status": "canceled"}),
                ),
                es_notification("channel.follow", json!({"id": "f1"})),
                es_notification_with_id("dup-1", "channel.prediction.begin", json!({"id": "p4"})),
                es_notification_with_id("dup-1", "channel.prediction.begin", json!({"id": "p4"})),
                es_notification("channel.prediction.lock", json!({"id": "p5"})),
            ],
            false,
        );
        let connector = FakeConnector::new(vec![socket], &[]);
        let (stream, mut rx) = start(connector, recording(Calls::default(), |_| Ok(())));

        let mut got = Vec::new();
        for _ in 0..7 {
            got.push(next(&mut rx).await);
        }
        let want = vec![
            StreamEvent::Ready { resync: false },
            StreamEvent::Notice(TwitchNotice::PredictionBegan { id: "p1".into() }),
            StreamEvent::Notice(TwitchNotice::PredictionLocked { id: "p1".into() }),
            StreamEvent::Notice(TwitchNotice::PredictionEnded {
                id: "p1".into(),
                resolved: true,
            }),
            StreamEvent::Notice(TwitchNotice::PredictionEnded {
                id: "p3".into(),
                resolved: false,
            }),
            StreamEvent::Notice(TwitchNotice::PredictionBegan { id: "p4".into() }),
            StreamEvent::Notice(TwitchNotice::PredictionLocked { id: "p5".into() }),
        ];
        assert_eq!(got, want);
        assert!(rx.try_recv().is_err());
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn keepalive_timeout_reconnects_and_resubscribes() {
        let first = transport(&[es_welcome("sess-1", 10)], false);
        let second = transport(&[es_welcome("sess-2", 10)], false);
        let connector = FakeConnector::new(vec![first.clone(), second], &[]);
        let calls = Calls::default();
        let (stream, mut rx) = start(connector.clone(), recording(calls.clone(), |_| Ok(())));

        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        assert_eq!(next(&mut rx).await, StreamEvent::Down);
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: true });

        assert!(first.is_closed());
        assert_eq!(connector.urls(), [URL.to_string(), URL.to_string()]);
        let times = connector.times();
        assert_eq!(times[1] - times[0], Duration::from_secs(11));
        let sessions: Vec<String> = calls
            .lock()
            .unwrap()
            .iter()
            .map(|(session, _, _)| session.clone())
            .collect();
        assert_eq!(
            sessions,
            ["sess-1", "sess-1", "sess-1", "sess-2", "sess-2", "sess-2"]
        );
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn keepalives_keep_the_stream_alive() {
        let socket = transport(&[es_welcome("sess-1", 10)], false);
        let connector = FakeConnector::new(vec![socket.clone()], &[]);
        let (stream, mut rx) = start(connector.clone(), recording(Calls::default(), |_| Ok(())));
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });

        for _ in 0..12 {
            sleep(Duration::from_secs(5)).await;
            socket.push(&es_keepalive());
        }
        assert!(rx.try_recv().is_err());
        assert_eq!(connector.urls().len(), 1);
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn seamless_reconnect_keeps_subscriptions_and_reads_the_new_socket() {
        let reconnect = "wss://eventsub.wss.twitch.tv/ws?id=1";
        let old = transport(&[es_welcome("sess-1", 10), es_reconnect(reconnect)], false);
        let fresh = transport(&[es_welcome("sess-2", 10)], false);
        let connector = FakeConnector::new(vec![old.clone(), fresh.clone()], &[]);
        let calls = Calls::default();
        let (stream, mut rx) = start(connector.clone(), recording(calls.clone(), |_| Ok(())));

        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        sleep(Duration::from_secs(1)).await;
        fresh.push(&es_notification(
            "channel.prediction.lock",
            json!({"id": "p1"}),
        ));
        // No Down or Ready in between: the next event is the notice from the new socket.
        assert_eq!(
            next(&mut rx).await,
            StreamEvent::Notice(TwitchNotice::PredictionLocked { id: "p1".into() })
        );

        assert_eq!(connector.urls(), [URL.to_string(), reconnect.to_string()]);
        assert_eq!(calls.lock().unwrap().len(), 3);
        assert!(old.is_closed());
        assert!(!fresh.is_closed());
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn a_reconnect_url_outside_twitch_is_never_opened() {
        for bad in [
            "ws://eventsub.wss.twitch.tv/ws",
            "wss://evil.example/ws",
            "wss://twitch.tv.evil.example/ws",
            "wss://twitch.tv@evil.example/ws",
            "not a url",
        ] {
            let old = transport(&[es_welcome("sess-1", 10), es_reconnect(bad)], false);
            let fresh = transport(&[es_welcome("sess-2", 10)], false);
            let connector = FakeConnector::new(vec![old.clone(), fresh], &[]);
            let calls = Calls::default();
            let (stream, mut rx) = start(connector.clone(), recording(calls.clone(), |_| Ok(())));

            assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
            assert_eq!(next(&mut rx).await, StreamEvent::Down);
            assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: true });

            assert!(old.is_closed(), "{bad}");
            // Treated as a lost connection: back to the fixed URL, never to `bad`.
            assert_eq!(
                connector.urls(),
                [URL.to_string(), URL.to_string()],
                "{bad}"
            );
            let sessions: Vec<String> = calls
                .lock()
                .unwrap()
                .iter()
                .map(|(session, _, _)| session.clone())
                .collect();
            assert_eq!(sessions[3..], ["sess-2", "sess-2", "sess-2"]);
            stream.stop();
        }
    }

    #[test]
    fn only_wss_urls_on_twitch_tv_are_followed() {
        assert!(twitch_reconnect_url("wss://eventsub.wss.twitch.tv/ws?id=1"));
        assert!(twitch_reconnect_url("wss://twitch.tv/ws"));
        assert!(twitch_reconnect_url("wss://EventSub.WSS.Twitch.TV/ws"));
        for bad in [
            "ws://eventsub.wss.twitch.tv/ws",
            "https://eventsub.wss.twitch.tv/ws",
            "wss://evil.example/ws",
            "wss://twitch.tv.evil.example/ws",
            "wss://eviltwitch.tv/ws",
            "wss://twitch.tv@evil.example/ws",
            "not a url",
            "",
        ] {
            assert!(!twitch_reconnect_url(bad), "{bad}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_connect_that_hangs_times_out_and_retries() {
        let socket = transport(&[es_welcome("sess-1", 10)], false);
        let connector =
            HangingConnector::new(FakeConnector::new(vec![socket], &[]), |_, index| index == 0);
        let (stream, mut rx) = start(connector.clone(), recording(Calls::default(), |_| Ok(())));

        // Nothing was Ready before, so the retry's Ready is not a resync and no Down is sent.
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        assert_eq!(connector.urls(), [URL.to_string(), URL.to_string()]);
        let times = connector.times();
        assert_eq!(times[1] - times[0], Duration::from_secs(11));
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn a_reconnect_url_that_hangs_falls_back_to_a_full_reconnect() {
        let reconnect = "wss://hang.twitch.tv/x";
        let old = transport(&[es_welcome("sess-1", 10), es_reconnect(reconnect)], false);
        let fresh = transport(&[es_welcome("sess-2", 10)], false);
        let connector = HangingConnector::new(
            FakeConnector::new(vec![old.clone(), fresh], &[]),
            |url, _| url.starts_with("wss://hang."),
        );
        let calls = Calls::default();
        let (stream, mut rx) = start(connector.clone(), recording(calls.clone(), |_| Ok(())));

        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        assert_eq!(next(&mut rx).await, StreamEvent::Down);
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: true });

        assert!(old.is_closed());
        assert_eq!(
            connector.urls(),
            [URL.to_string(), reconnect.to_string(), URL.to_string()]
        );
        let times = connector.times();
        assert_eq!(times[2] - times[1], Duration::from_secs(11));
        let sessions: Vec<String> = calls
            .lock()
            .unwrap()
            .iter()
            .map(|(session, _, _)| session.clone())
            .collect();
        assert_eq!(sessions[3..], ["sess-2", "sess-2", "sess-2"]);
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn revocation_is_reported() {
        let socket = transport(
            &[
                es_welcome("sess-1", 10),
                es_revocation("channel.prediction.end", "authorization_revoked"),
            ],
            false,
        );
        let connector = FakeConnector::new(vec![socket], &[]);
        let (stream, mut rx) = start(connector, recording(Calls::default(), |_| Ok(())));

        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        assert_eq!(
            next(&mut rx).await,
            StreamEvent::Revoked {
                status: "authorization_revoked".to_string()
            }
        );
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn signed_out_subscribe_ends_the_stream() {
        let socket = transport(&[es_welcome("sess-1", 10)], false);
        let connector = FakeConnector::new(vec![socket.clone()], &[]);
        let (stream, mut rx) = start(
            connector.clone(),
            recording(Calls::default(), |_| Err(ApiError::SignedOut)),
        );

        assert_eq!(next(&mut rx).await, StreamEvent::SignedOut);
        // The task has ended, so its sender is gone and the receiver is drained.
        assert!(
            timeout(Duration::from_secs(120), rx.recv())
                .await
                .unwrap()
                .is_none()
        );
        assert!(socket.is_closed());
        assert_eq!(connector.urls().len(), 1);
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn offline_subscribe_backs_off_one_second_then_reconnects() {
        let first = transport(&[es_welcome("sess-1", 10)], false);
        let second = transport(&[es_welcome("sess-2", 10)], false);
        let connector = FakeConnector::new(vec![first.clone(), second], &[]);
        let subscribe = recording(Calls::default(), |index| {
            if index == 0 {
                Err(ApiError::Offline)
            } else {
                Ok(())
            }
        });
        let (stream, mut rx) = start(connector.clone(), subscribe);

        // Nothing was Ready before the failure, so the first Ready is not a resync and no Down.
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });
        let times = connector.times();
        assert_eq!(times[1] - times[0], Duration::from_secs(1));
        assert!(first.is_closed());
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_failed_connects_back_off_one_two_four_seconds() {
        let connector = FakeConnector::new(vec![], &[]);
        let (stream, _rx) = start(connector.clone(), recording(Calls::default(), |_| Ok(())));

        // Connects at 0, 1, 3 and 7 s; the next is at 15 s.
        sleep(Duration::from_secs(8)).await;
        let times = connector.times();
        assert_eq!(times.len(), 4);
        let gaps: Vec<Duration> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert_eq!(
            gaps,
            [
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4)
            ]
        );
        stream.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn stop_closes_the_socket_and_no_more_events_arrive() {
        let socket = transport(&[es_welcome("sess-1", 10)], false);
        let connector = FakeConnector::new(vec![socket.clone()], &[]);
        let (stream, mut rx) = start(connector, recording(Calls::default(), |_| Ok(())));
        assert_eq!(next(&mut rx).await, StreamEvent::Ready { resync: false });

        stream.stop();
        assert!(socket.is_closed());
        socket.push(&es_notification(
            "channel.prediction.lock",
            json!({"id": "p1"}),
        ));
        // The task is gone, so the receiver is closed with nothing left in it.
        assert!(
            timeout(Duration::from_secs(120), rx.recv())
                .await
                .unwrap()
                .is_none()
        );
        stream.stop();
    }
}
