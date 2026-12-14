//! The Archipelago WebSocket client: connects, runs the handshake, feeds every packet to the
//! session reducer, and reconnects with back-off after a drop (the former Swift `APClient`).
//!
//! A WebSocket is a long-lived connection with message framing on top of TCP, so one "frame" here
//! is one text message holding a JSON array of packets. Each `connect` call starts a "generation";
//! `disconnect` or a newer `connect` bumps the number, and an older loop sees that and exits.

use crate::api::ConnectionStatus;
use crate::availability::AvailabilityService;
use crate::packets::{ClientPacket, ServerPacket, decode_packets, encode_packets};
use crate::room_link::normalize_address;
use crate::seams::{BoxFuture, Connector, Notify, Transport};
use crate::session::{SessionState, Store, apply};
use futures_util::{SinkExt, StreamExt, stream::SplitSink, stream::SplitStream};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// Waits between reconnect attempts; the last one repeats.
pub const RETRY_DELAYS: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
];

/// Shown when the room was never reached.
pub const UNREACHABLE: &str = "Couldn't reach that room. Check the address and try again.";

/// How long one attempt may take to open the socket (TCP, TLS and the WebSocket upgrade), and then
/// to get the room's first frame, before it fails like a refused connection. The OS limit alone can
/// leave a blackholed address at "connecting" for over a minute.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The largest message or frame accepted: a full DataPackage exceeds the 1 MiB default.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct Inner {
    /// Bumped by `connect` and `disconnect`; a loop whose number is stale exits silently.
    generation: u64,
    /// The socket the current generation is reading from.
    current: Option<Arc<dyn Transport>>,
}

/// How one live connection ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Refused,
    Dropped,
    Stopped,
}

/// Retry state that survives across connections within one `connect` call.
#[derive(Default)]
struct Attempts {
    ever_connected: bool,
    failures: usize,
}

pub struct ApClient {
    store: Store,
    notify: Notify,
    connector: Arc<dyn Connector>,
    availability: Option<Arc<AvailabilityService>>,
    client_uuid: String,
    inner: Mutex<Inner>,
    /// Wakes a back-off sleep when `connect` or `disconnect` supersedes it.
    wake: watch::Sender<()>,
}

impl ApClient {
    pub fn new(
        store: Store,
        notify: Notify,
        connector: Arc<dyn Connector>,
        availability: Option<Arc<AvailabilityService>>,
        client_uuid: String,
    ) -> Arc<ApClient> {
        Arc::new(ApClient {
            store,
            notify,
            connector,
            availability,
            client_uuid,
            inner: Mutex::new(Inner::default()),
            wake: watch::channel(()).0,
        })
    }

    /// Returns when the session ends: refused, unreachable on the first attempt, or
    /// `disconnect()` / a newer `connect()` called.
    pub async fn connect(self: &Arc<Self>, address: &str, slot_name: &str, password: Option<&str>) {
        let mine = self.supersede();
        if let Some(availability) = &self.availability {
            availability.stop();
        }
        self.edit(|state| {
            *state = SessionState::default();
            state.room = address.trim().to_string();
            state.status = ConnectionStatus::Connecting;
        });

        let urls = normalize_address(address);
        let mut working: Option<String> = None;
        let mut attempts = Attempts::default();
        while self.is_current(mine) {
            let mut first = None;
            let candidates = working
                .clone()
                .map_or_else(|| urls.clone(), |url| vec![url]);
            for url in candidates {
                let opened =
                    tokio::time::timeout(CONNECT_TIMEOUT, self.connector.connect(url.clone()))
                        .await
                        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
                if !self.is_current(mine) {
                    if let Ok(transport) = opened {
                        transport.close();
                    }
                    return;
                }
                let Ok(transport) = opened else { continue };
                if !self.set_current(mine, transport.clone()) {
                    transport.close();
                    return;
                }
                let text = tokio::time::timeout(CONNECT_TIMEOUT, transport.receive())
                    .await
                    .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
                if !self.is_current(mine) {
                    transport.close();
                    return;
                }
                match text {
                    Ok(text) => {
                        working = Some(url);
                        first = Some((transport, text));
                        break;
                    }
                    Err(_) => transport.close(),
                }
            }

            if let Some((transport, text)) = first {
                let end = self
                    .run(&transport, text, slot_name, password, mine, &mut attempts)
                    .await;
                transport.close();
                if !self.is_current(mine) {
                    return;
                }
                self.clear_current(mine);
                if end != End::Dropped {
                    return;
                }
            }

            if !attempts.ever_connected {
                self.edit(|state| {
                    state.status = ConnectionStatus::Refused {
                        message: UNREACHABLE.to_string(),
                    };
                });
                return;
            }
            self.edit(|state| state.status = ConnectionStatus::Reconnecting);
            let delay = RETRY_DELAYS[attempts.failures.min(RETRY_DELAYS.len() - 1)];
            attempts.failures += 1;
            let mut wake = self.wake.subscribe();
            if !self.is_current(mine) {
                return;
            }
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = wake.changed() => {}
            }
            if !self.is_current(mine) {
                return;
            }
        }
    }

    pub fn disconnect(&self) {
        // Idle first: a run loop past its check then finds nothing to start the helper for.
        self.supersede();
        self.edit(|state| state.status = ConnectionStatus::Idle);
        if let Some(availability) = &self.availability {
            availability.stop();
        }
    }

    /// chat: sends a chat line or server command on the live socket.
    pub async fn say(&self, text: String) -> Result<(), String> {
        const OFFLINE: &str = "You're not connected to the room.";
        if self.status() != ConnectionStatus::Connected {
            return Err(OFFLINE.to_string());
        }
        let transport = lock(&self.inner).current.clone().ok_or(OFFLINE)?;
        send(&transport, ClientPacket::Say { text })
            .await
            .map_err(|_| OFFLINE.to_string())
    }

    pub fn status(&self) -> ConnectionStatus {
        self.state().status.clone()
    }

    /// Reads and applies frames on one open socket until it ends.
    async fn run(
        &self,
        transport: &Arc<dyn Transport>,
        first: String,
        slot_name: &str,
        password: Option<&str>,
        mine: u64,
        attempts: &mut Attempts,
    ) -> End {
        let mut text = first;
        loop {
            // A frame that fails to decode is skipped; it must not drop the connection.
            for packet in decode_packets(&text).unwrap_or_default() {
                if !self.is_current(mine) {
                    return End::Stopped;
                }
                self.apply_packet(&packet);
                let sent = match &packet {
                    ServerPacket::RoomInfo { games, .. } => {
                        send(
                            transport,
                            ClientPacket::GetDataPackage {
                                games: games.clone(),
                            },
                        )
                        .await
                    }
                    ServerPacket::DataPackage { .. } => {
                        send(
                            transport,
                            ClientPacket::Connect {
                                name: slot_name.to_string(),
                                password: password.map(str::to_string),
                                uuid: self.client_uuid.clone(),
                            },
                        )
                        .await
                    }
                    ServerPacket::Connected { .. } => {
                        attempts.ever_connected = true;
                        attempts.failures = 0;
                        // chat: ask for this slot's hints, and to hear when they change.
                        // overlay: and every player's client status, for who has finished.
                        let keys: Vec<String> = {
                            let state = self.state();
                            let statuses = state
                                .players
                                .keys()
                                .map(|slot| crate::overlay::client_status_key(state.team, *slot));
                            std::iter::once(state.hints_key()).chain(statuses).collect()
                        };
                        let frame = encode_packets(&[
                            ClientPacket::Get { keys: keys.clone() },
                            ClientPacket::SetNotify { keys },
                        ]);
                        transport.send(frame).await
                    }
                    ServerPacket::ConnectionRefused { .. } => {
                        if let Some(availability) = &self.availability {
                            availability.stop();
                        }
                        return End::Refused;
                    }
                    _ => Ok(()),
                };
                if sent.is_err() {
                    return self.ended(mine);
                }
            }
            if !self.is_current(mine) {
                return End::Stopped;
            }
            if let Some(availability) = &self.availability {
                availability.session_changed();
            }
            if self.take_needs_sync() && send(transport, ClientPacket::Sync).await.is_err() {
                return self.ended(mine);
            }
            text = match transport.receive().await {
                Ok(text) => text,
                Err(_) => return self.ended(mine),
            };
            if !self.is_current(mine) {
                return End::Stopped;
            }
        }
    }

    /// Bumps the generation, closes the current socket and wakes any back-off sleep. Returns the
    /// new generation.
    fn supersede(&self) -> u64 {
        let (mine, old) = {
            let mut inner = lock(&self.inner);
            inner.generation += 1;
            (inner.generation, inner.current.take())
        };
        if let Some(transport) = old {
            transport.close();
        }
        self.wake.send_replace(());
        mine
    }

    fn is_current(&self, mine: u64) -> bool {
        lock(&self.inner).generation == mine
    }

    /// Records `transport` as the live socket unless this generation is stale.
    fn set_current(&self, mine: u64, transport: Arc<dyn Transport>) -> bool {
        let mut inner = lock(&self.inner);
        if inner.generation != mine {
            return false;
        }
        inner.current = Some(transport);
        true
    }

    fn clear_current(&self, mine: u64) {
        let mut inner = lock(&self.inner);
        if inner.generation == mine {
            inner.current = None;
        }
    }

    fn ended(&self, mine: u64) -> End {
        if self.is_current(mine) {
            End::Dropped
        } else {
            End::Stopped
        }
    }

    fn take_needs_sync(&self) -> bool {
        std::mem::take(&mut self.state().needs_sync)
    }

    fn apply_packet(&self, packet: &ServerPacket) {
        self.edit(|state| apply(packet, state, now_ms()));
    }

    fn state(&self) -> MutexGuard<'_, SessionState> {
        lock(&self.store)
    }

    /// Changes the session, then tells the app. The lock is released before `notify` runs.
    fn edit(&self, change: impl FnOnce(&mut SessionState)) {
        {
            let mut state = self.state();
            change(&mut state);
        }
        (self.notify)();
    }
}

async fn send(transport: &Arc<dyn Transport>, packet: ClientPacket) -> io::Result<()> {
    transport.send(encode_packets(&[packet])).await
}

/// Poisoning is ignored: the guarded state is plain values, always valid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn closed_error() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "the WebSocket closed")
}

// ---------- The real WebSocket ----------

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type WsSink = SplitSink<WsStream, Message>;
type WsSource = SplitStream<WsStream>;

/// Opens real WebSocket connections (tokio-tungstenite).
pub struct WsConnector;

impl Connector for WsConnector {
    fn connect(&self, url: String) -> BoxFuture<'static, io::Result<Arc<dyn Transport>>> {
        Box::pin(async move {
            let config = WebSocketConfig::default()
                .max_message_size(Some(MAX_MESSAGE))
                .max_frame_size(Some(MAX_MESSAGE));
            let (stream, _) =
                tokio_tungstenite::connect_async_with_config(url, Some(config), false)
                    .await
                    .map_err(io::Error::other)?;
            let (sink, source) = stream.split();
            let transport: Arc<dyn Transport> = Arc::new(WsTransport {
                sink: Arc::new(tokio::sync::Mutex::new(sink)),
                source: tokio::sync::Mutex::new(source),
                closed: watch::channel(false).0,
            });
            Ok(transport)
        })
    }
}

/// One open socket. Sending and receiving use separate halves, so a `close` never waits behind a
/// pending `receive`.
struct WsTransport {
    sink: Arc<tokio::sync::Mutex<WsSink>>,
    source: tokio::sync::Mutex<WsSource>,
    closed: watch::Sender<bool>,
}

impl Transport for WsTransport {
    fn send(&self, text: String) -> BoxFuture<'_, io::Result<()>> {
        Box::pin(async move {
            let mut sink = self.sink.lock().await;
            sink.send(Message::Text(text.into()))
                .await
                .map_err(io::Error::other)
        })
    }

    fn receive(&self) -> BoxFuture<'_, io::Result<String>> {
        Box::pin(async move {
            let mut closed = self.closed.subscribe();
            let mut source = self.source.lock().await;
            loop {
                let next = tokio::select! {
                    biased;
                    _ = closed.wait_for(|closed| *closed) => return Err(closed_error()),
                    next = source.next() => next,
                };
                match next {
                    Some(Ok(Message::Text(text))) => return Ok(text.as_str().to_owned()),
                    Some(Ok(Message::Binary(bytes))) => {
                        return Ok(String::from_utf8_lossy(&bytes).into_owned());
                    }
                    Some(Ok(Message::Close(_))) | None => return Err(closed_error()),
                    Some(Err(error)) => return Err(io::Error::other(error)),
                    // Ping, Pong and raw frames carry no packets.
                    Some(Ok(_)) => {}
                }
            }
        })
    }

    fn close(&self) {
        self.closed.send_replace(true);
        // Best effort, and only when a runtime is running here; the socket is dropped anyway.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let sink = self.sink.clone();
            runtime.spawn(async move {
                let _ = sink.lock().await.send(Message::Close(None)).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::availability::{HelperLaunch, REPLY_DEADLINE};
    use crate::seams::{HelperChannel, Launched, Lines, no_notify};
    use crate::testing::{FakeChannel, FakeConnector, FakeTransport};
    use std::collections::VecDeque;
    use tokio::task::JoinHandle;

    const UUID: &str = "test-client";
    const ROOM_INFO: &str =
        r#"[{"cmd":"RoomInfo","seed_name":"S","password":false,"games":["Pokemon Emerald"]}]"#;
    const DATA_PACKAGE: &str = r#"[{"cmd":"DataPackage","data":{"games":{"Pokemon Emerald":{"item_name_to_id":{"Rare Candy":5},"location_name_to_id":{"A":10,"B":11,"C":12}}}}}]"#;
    const CONNECTED: &str = r#"[{"cmd":"Connected","team":0,"slot":1,"players":[{"team":0,"slot":1,"alias":"Bridge","name":"Bridge"}],"missing_locations":[11,12],"checked_locations":[10],"slot_info":{"1":{"game":"Pokemon Emerald"}}}]"#;
    const REFUSED: &str = r#"[{"cmd":"ConnectionRefused","errors":["InvalidSlot"]}]"#;
    const ITEM_GAP: &str = r#"[{"cmd":"ReceivedItems","index":5,"items":[{"item":5,"location":10,"player":1,"flags":0}]}]"#;
    const ITEM_SEND: &str = r#"[{"cmd":"PrintJSON","type":"ItemSend","data":[],"receiving":1,"item":{"item":5,"location":10,"player":1,"flags":0}}]"#;
    const HANDSHAKE: [&str; 3] = [ROOM_INFO, DATA_PACKAGE, CONNECTED];

    fn new_store() -> Store {
        Arc::new(Mutex::new(SessionState::default()))
    }

    fn status(store: &Store) -> ConnectionStatus {
        store.lock().unwrap().status.clone()
    }

    fn make_client(
        store: &Store,
        notify: Notify,
        transports: Vec<Arc<FakeTransport>>,
        failing: &[&str],
    ) -> (Arc<ApClient>, Arc<FakeConnector>) {
        let connector = FakeConnector::new(transports, failing);
        let client = ApClient::new(
            store.clone(),
            notify,
            connector.clone(),
            None,
            UUID.to_string(),
        );
        (client, connector)
    }

    fn spawn_connect(client: &Arc<ApClient>, address: &'static str) -> JoinHandle<()> {
        let client = client.clone();
        tokio::spawn(async move { client.connect(address, "Bridge", None).await })
    }

    /// Lets spawned tasks run until `cond` holds (the former Swift `waitUntil`). Each round sleeps on the
    /// paused clock, which lets the back-off timers fire; a bare `yield_now` never would.
    async fn wait_until(cond: impl Fn() -> bool) {
        for _ in 0..20_000 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Hands out the given helper channels in order and counts launches (the former Swift `Launcher`).
    /// Once they run out it answers `None`: the helper isn't installed.
    fn helper_launch(
        channels: Vec<(Arc<FakeChannel>, Lines)>,
    ) -> (HelperLaunch, Arc<Mutex<usize>>) {
        let queue: Mutex<VecDeque<Launched>> = Mutex::new(
            channels
                .into_iter()
                .map(|(channel, lines)| (channel as Arc<dyn HelperChannel>, lines))
                .collect(),
        );
        let launches = Arc::new(Mutex::new(0));
        let counter = launches.clone();
        let launch: HelperLaunch = Arc::new(move || {
            *counter.lock().unwrap() += 1;
            Ok(queue.lock().unwrap().pop_front())
        });
        (launch, launches)
    }

    #[tokio::test(start_paused = true)]
    async fn handshake_sends_packets_in_order_and_fills_state() {
        let fake = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (client, _) = make_client(&store, no_notify(), vec![fake.clone()], &[]);
        let task = spawn_connect(&client, " localhost:38281 ");
        wait_until(|| status(&store) == ConnectionStatus::Connected).await;
        client.disconnect();
        task.await.unwrap();
        let state = store.lock().unwrap();
        assert_eq!(state.room, "localhost:38281");
        assert_eq!(
            fake.sent_commands(),
            vec!["GetDataPackage", "Connect", "Get"]
        );
        // overlay: the hints, then each player's client status.
        let keys = [state.hints_key(), "_read_client_status_0_1".to_string()];
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&fake.sent()[2]).unwrap(),
            serde_json::json!([{"cmd": "Get", "keys": keys}, {"cmd": "SetNotify", "keys": keys}])
        );
        assert_eq!(state.total_count(), 3);
        assert_eq!(state.status, ConnectionStatus::Idle);
    }

    #[tokio::test(start_paused = true)]
    async fn say_sends_on_the_live_socket_and_refuses_when_offline() {
        let fake = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (client, _) = make_client(&store, no_notify(), vec![fake.clone()], &[]);
        assert_eq!(
            client.say("hi".into()).await,
            Err("You're not connected to the room.".to_string())
        );
        let task = spawn_connect(&client, "ws://x:1");
        wait_until(|| status(&store) == ConnectionStatus::Connected).await;
        client.say("!hint Hookshot".into()).await.unwrap();
        assert_eq!(
            fake.sent().last().unwrap(),
            r#"[{"cmd":"Say","text":"!hint Hookshot"}]"#
        );
        client.disconnect();
        task.await.unwrap();
        assert!(client.say("hi".into()).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn refusal_sets_message_and_does_not_retry() {
        let fake = FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, REFUSED], false);
        let store = new_store();
        let (client, connector) = make_client(&store, no_notify(), vec![fake], &[]);
        client.connect("ws://x:1", "Nope", None).await;
        assert_eq!(
            status(&store),
            ConnectionStatus::Refused {
                message: "No player with that name is in this room.".to_string()
            }
        );
        assert_eq!(connector.urls().len(), 1);
        assert_eq!(connector.times().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn drop_after_connected_keeps_state_and_reconnects() {
        let first = FakeTransport::new(&HANDSHAKE, true);
        let second = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        // Every notification's status and checked count, so the state at the back-off is visible.
        let seen: Arc<Mutex<Vec<(ConnectionStatus, usize)>>> = Arc::default();
        let notify: Notify = {
            let (store, seen) = (store.clone(), seen.clone());
            Arc::new(move || {
                let state = store.lock().unwrap();
                seen.lock()
                    .unwrap()
                    .push((state.status.clone(), state.done_count()));
            })
        };
        let (client, connector) = make_client(&store, notify, vec![first, second.clone()], &[]);
        let task = spawn_connect(&client, "ws://x:1");
        wait_until(|| {
            connector.handed_out().len() == 2
                && second.sent_commands() == vec!["GetDataPackage", "Connect"]
        })
        .await;
        client.disconnect();
        task.await.unwrap();
        let seen = seen.lock().unwrap().clone();
        let reconnecting: Vec<usize> = seen
            .iter()
            .filter(|(status, _)| *status == ConnectionStatus::Reconnecting)
            .map(|(_, done)| *done)
            .collect();
        assert!(!reconnecting.is_empty());
        assert!(reconnecting.iter().all(|done| *done == 1));
        let times = connector.times();
        assert_eq!(times[1] - times[0], Duration::from_secs(1));
        assert_eq!(connector.handed_out().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn item_gap_sends_sync() {
        let fake = FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, CONNECTED, ITEM_GAP], false);
        let store = new_store();
        let (client, _) = make_client(&store, no_notify(), vec![fake.clone()], &[]);
        let task = spawn_connect(&client, "ws://x:1");
        wait_until(|| fake.sent_commands().contains(&"Sync".to_string())).await;
        client.disconnect();
        task.await.unwrap();
        assert_eq!(
            fake.sent_commands(),
            vec!["GetDataPackage", "Connect", "Get", "Sync"]
        );
        assert!(!store.lock().unwrap().needs_sync);
    }

    #[tokio::test(start_paused = true)]
    async fn falls_back_to_second_url_when_first_fails_to_open() {
        let fake = FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, REFUSED], false);
        let store = new_store();
        let (client, connector) = make_client(&store, no_notify(), vec![fake], &["wss"]);
        client.connect("archipelago.gg:38281", "Bridge", None).await;
        assert_eq!(
            connector.urls(),
            vec!["wss://archipelago.gg:38281", "ws://archipelago.gg:38281"]
        );
        assert_eq!(connector.handed_out().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_then_connect_leaves_one_live_session() {
        let a = FakeTransport::new(&HANDSHAKE, false);
        let b = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (client, connector) = make_client(&store, no_notify(), vec![a.clone(), b.clone()], &[]);
        let t1 = spawn_connect(&client, "ws://x:1");
        wait_until(|| status(&store) == ConnectionStatus::Connected).await;
        client.disconnect();
        let t2 = spawn_connect(&client, "ws://x:1");
        wait_until(|| {
            b.sent_commands() == vec!["GetDataPackage", "Connect"]
                && status(&store) == ConnectionStatus::Connected
        })
        .await;
        t1.await.unwrap();
        assert!(a.is_closed());
        assert_eq!(connector.handed_out().len(), 2);
        assert_eq!(connector.times().len(), 2);
        assert_eq!(status(&store), ConnectionStatus::Connected);
        client.disconnect();
        t2.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn second_connect_replaces_first() {
        let a = FakeTransport::new(&HANDSHAKE, false);
        let b = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (client, connector) = make_client(&store, no_notify(), vec![a.clone(), b.clone()], &[]);
        let t1 = spawn_connect(&client, "ws://x:1");
        wait_until(|| status(&store) == ConnectionStatus::Connected).await;
        let t2 = spawn_connect(&client, "ws://x:1");
        t1.await.unwrap();
        wait_until(|| {
            b.sent_commands() == vec!["GetDataPackage", "Connect"]
                && status(&store) == ConnectionStatus::Connected
        })
        .await;
        assert!(a.is_closed());
        assert_eq!(connector.handed_out().len(), 2);
        assert_eq!(connector.times().len(), 2);
        assert_eq!(status(&store), ConnectionStatus::Connected);
        client.disconnect();
        t2.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_follows_one_two_four_eight_fifteen_and_resets() {
        let last = FakeTransport::new(&HANDSHAKE, false);
        let mut transports = vec![FakeTransport::new(&HANDSHAKE, true)];
        transports.extend((0..5).map(|_| FakeTransport::new(&[], true)));
        transports.push(FakeTransport::new(&HANDSHAKE, true));
        transports.push(last.clone());
        let store = new_store();
        let (client, connector) = make_client(&store, no_notify(), transports, &[]);
        let task = spawn_connect(&client, "ws://x:1");
        wait_until(|| {
            connector.handed_out().len() == 8
                && last.sent_commands() == vec!["GetDataPackage", "Connect"]
        })
        .await;
        client.disconnect();
        task.await.unwrap();
        let times = connector.times();
        let delays: Vec<Duration> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let expected: Vec<Duration> = [1, 2, 4, 8, 15, 15, 1]
            .into_iter()
            .map(Duration::from_secs)
            .collect();
        assert_eq!(delays, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn new_connect_clears_previous_room_state() {
        let a = FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, CONNECTED, ITEM_SEND], false);
        let b = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (client, _) = make_client(&store, no_notify(), vec![a, b.clone()], &[]);
        let t1 = spawn_connect(&client, "ws://x:1");
        wait_until(|| store.lock().unwrap().activity.len() == 1).await;
        assert_eq!(store.lock().unwrap().activity.len(), 1);
        client.disconnect();
        t1.await.unwrap();
        let t2 = spawn_connect(&client, "ws://y:1");
        wait_until(|| {
            b.sent_commands() == vec!["GetDataPackage", "Connect"]
                && status(&store) == ConnectionStatus::Connected
        })
        .await;
        {
            let state = store.lock().unwrap();
            assert!(state.activity.is_empty());
            assert_eq!(state.status, ConnectionStatus::Connected);
            assert_eq!(state.total_count(), 3);
        }
        client.disconnect();
        t2.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn service_sees_connected_session() {
        let fake = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (channel, lines) = FakeChannel::new();
        let (launch, launches) = helper_launch(vec![(channel.clone(), lines)]);
        let service = AvailabilityService::new(store.clone(), no_notify(), launch, REPLY_DEADLINE);
        let connector = FakeConnector::new(vec![fake.clone()], &[]);
        let client = ApClient::new(
            store.clone(),
            no_notify(),
            connector,
            Some(service),
            UUID.to_string(),
        );
        let task = spawn_connect(&client, "ws://x:1");
        wait_until(|| channel.commands() == vec!["start", "items"]).await;
        client.disconnect();
        task.await.unwrap();
        assert_eq!(*launches.lock().unwrap(), 1);
        assert!(channel.sent()[0].contains("\"game\":\"Pokemon Emerald\""));
        assert!(channel.is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn connect_again_restarts_helper() {
        let a = FakeTransport::new(&HANDSHAKE, false);
        let b = FakeTransport::new(&HANDSHAKE, false);
        let store = new_store();
        let (first, first_lines) = FakeChannel::new();
        let (second, second_lines) = FakeChannel::new();
        let (launch, launches) = helper_launch(vec![
            (first.clone(), first_lines),
            (second.clone(), second_lines),
        ]);
        let service = AvailabilityService::new(store.clone(), no_notify(), launch, REPLY_DEADLINE);
        let connector = FakeConnector::new(vec![a, b], &[]);
        let client = ApClient::new(
            store.clone(),
            no_notify(),
            connector,
            Some(service),
            UUID.to_string(),
        );
        let t1 = spawn_connect(&client, "ws://x:1");
        wait_until(|| first.commands() == vec!["start", "items"]).await;
        let t2 = spawn_connect(&client, "ws://x:1");
        wait_until(|| second.commands() == vec!["start", "items"]).await;
        assert!(first.is_stopped());
        assert_eq!(*launches.lock().unwrap(), 2);
        client.disconnect();
        t1.await.unwrap();
        t2.await.unwrap();
    }

    /// Hands out the given transports, then never completes a connect: a room that blackholes packets.
    struct HangingConnector {
        pending: Mutex<VecDeque<Arc<FakeTransport>>>,
        asked: Mutex<Vec<tokio::time::Instant>>,
    }

    impl HangingConnector {
        fn new(transports: Vec<Arc<FakeTransport>>) -> Arc<HangingConnector> {
            Arc::new(HangingConnector {
                pending: Mutex::new(transports.into()),
                asked: Mutex::default(),
            })
        }

        fn times(&self) -> Vec<tokio::time::Instant> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl Connector for HangingConnector {
        fn connect(&self, _url: String) -> BoxFuture<'static, io::Result<Arc<dyn Transport>>> {
            self.asked.lock().unwrap().push(tokio::time::Instant::now());
            match self.pending.lock().unwrap().pop_front() {
                Some(t) => Box::pin(async move { Ok(t as Arc<dyn Transport>) }),
                None => Box::pin(std::future::pending()),
            }
        }
    }

    fn hanging_client(store: &Store, connector: &Arc<HangingConnector>) -> Arc<ApClient> {
        ApClient::new(
            store.clone(),
            no_notify(),
            connector.clone(),
            None,
            UUID.to_string(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn connect_that_never_completes_times_out_as_unreachable() {
        let store = new_store();
        let connector = HangingConnector::new(vec![]);
        let client = hanging_client(&store, &connector);
        let start = tokio::time::Instant::now();
        client.connect("ws://x:1", "Bridge", None).await;
        assert_eq!(start.elapsed(), CONNECT_TIMEOUT);
        assert_eq!(
            status(&store),
            ConnectionStatus::Refused {
                message: UNREACHABLE.to_string()
            }
        );
        assert_eq!(connector.times().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn room_that_never_sends_its_first_frame_times_out_as_unreachable() {
        let silent = FakeTransport::new(&[], false);
        let store = new_store();
        let (client, _) = make_client(&store, no_notify(), vec![silent.clone()], &[]);
        let start = tokio::time::Instant::now();
        client.connect("ws://x:1", "Bridge", None).await;
        assert_eq!(start.elapsed(), CONNECT_TIMEOUT);
        assert_eq!(
            status(&store),
            ConnectionStatus::Refused {
                message: UNREACHABLE.to_string()
            }
        );
        assert!(silent.sent().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_during_a_hung_connect_stays_idle() {
        let store = new_store();
        let connector = HangingConnector::new(vec![]);
        let client = hanging_client(&store, &connector);
        let task = {
            let client = client.clone();
            tokio::spawn(async move { client.connect("ws://x:1", "Bridge", None).await })
        };
        tokio::time::sleep(Duration::from_secs(3)).await;
        client.disconnect();
        task.await.unwrap();
        assert_eq!(status(&store), ConnectionStatus::Idle);
        assert_eq!(connector.times().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn reconnect_that_never_completes_times_out_and_backs_off() {
        let store = new_store();
        let connector = HangingConnector::new(vec![FakeTransport::new(&HANDSHAKE, true)]);
        let client = hanging_client(&store, &connector);
        let task = {
            let client = client.clone();
            tokio::spawn(async move { client.connect("ws://x:1", "Bridge", None).await })
        };
        wait_until(|| connector.times().len() >= 3).await;
        client.disconnect();
        task.await.unwrap();
        let times = connector.times();
        // Drop, 1 s back-off, a hung attempt cut at the timeout, then the 2 s back-off.
        assert_eq!(
            times[2] - times[1],
            CONNECT_TIMEOUT + Duration::from_secs(2)
        );
    }

    #[tokio::test]
    async fn ws_connector_round_trips_text_and_closes() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            // Echo one text frame, then wait until the client goes away.
            if let Some(Ok(message)) = ws.next().await {
                ws.send(message).await.unwrap();
            }
            while ws.next().await.is_some() {}
        });

        let transport = WsConnector
            .connect(format!("ws://127.0.0.1:{port}"))
            .await
            .unwrap();
        transport.send("hi".to_string()).await.unwrap();
        assert_eq!(transport.receive().await.unwrap(), "hi");
        transport.close();
        let next = tokio::time::timeout(Duration::from_secs(2), transport.receive()).await;
        assert!(matches!(next, Ok(Err(_))));
    }
}
