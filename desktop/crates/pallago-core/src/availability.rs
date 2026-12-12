//! The availability helper's life cycle: starts it for the session's game, sends it the items
//! received so far, and turns its answers into `Availability` (the former Swift `AvailabilityService`).
//!
//! It is driven by `session_changed`, which the app calls after every change to the session. The
//! helper's stdout is read on a spawned task, so `session_changed` and `stop` must be called
//! inside a tokio runtime.

use crate::api::ConnectionStatus;
use crate::helper::{
    Availability, AvailabilityNote, HelperEvent, HelperRequest, apply_helper_event,
    decode_helper_event, encode_helper_request,
};
use crate::packets::NetworkItem;
use crate::seams::{HelperChannel, HelperClosed, Launched, Lines, Notify};
use crate::session::Store;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How long the helper has to answer each items request.
pub const REPLY_DEADLINE: Duration = Duration::from_secs(30);

/// Starts the helper. `Ok(None)` means the helper isn't installed.
pub type HelperLaunch = Arc<dyn Fn() -> io::Result<Option<Launched>> + Send + Sync>;

/// What the helper was started for. A change to any field starts a new helper.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    game: String,
    slot: i64,
    team: i64,
    slot_name: String,
    slot_data: Value,
    all_locations: BTreeSet<i64>,
}

#[derive(Default)]
struct Inner {
    key: Option<Key>,
    channel: Option<Arc<dyn HelperChannel>>,
    /// Identifies the current channel. A reader or timer holding an older token is ignored.
    token: u64,
    items_sent: usize,
    /// Items requests sent without a reply yet.
    awaiting: usize,
    /// Events decoded on the current token.
    replies: usize,
}

pub struct AvailabilityService {
    store: Store,
    notify: Notify,
    launch: HelperLaunch,
    reply_deadline: Duration,
    inner: Mutex<Inner>,
}

impl AvailabilityService {
    pub fn new(
        store: Store,
        notify: Notify,
        launch: HelperLaunch,
        reply_deadline: Duration,
    ) -> Arc<AvailabilityService> {
        Arc::new(AvailabilityService {
            store,
            notify,
            launch,
            reply_deadline,
            inner: Mutex::new(Inner::default()),
        })
    }

    /// Starts, restarts or feeds the helper so it matches the session.
    pub fn session_changed(self: &Arc<Self>) {
        let changed = {
            let mut inner = lock(&self.inner);
            self.reconcile(&mut inner)
        };
        self.notify_if(changed);
    }

    /// Stops the helper and clears what it said. The next `session_changed` starts it again.
    pub fn stop(&self) {
        {
            let mut inner = lock(&self.inner);
            retire(&mut inner);
            inner.key = None;
            set_availability(&self.store, Availability::Off(String::new()));
        }
        (self.notify)();
    }

    fn reconcile(self: &Arc<Self>, inner: &mut Inner) -> bool {
        let Some((wanted, items)) = self.wanted() else {
            return false;
        };
        if inner.key.as_ref() == Some(&wanted) {
            if inner.channel.is_some() && items.len() != inner.items_sent {
                if self.send_items(inner, &items).is_err() {
                    self.fail(inner);
                }
                return true;
            }
            return false;
        }
        // The key is kept after a launch failure or a helper exit, so the helper isn't
        // relaunched on every change; only a new session state starts it again.
        retire(inner);
        inner.key = Some(wanted.clone());
        set_availability(&self.store, Availability::Working);
        let (channel, lines) = match (self.launch)() {
            Ok(Some(launched)) => launched,
            Ok(None) => {
                let note = AvailabilityNote::MISSING_HELPER;
                set_availability(&self.store, Availability::Off(note.into()));
                return true;
            }
            Err(_) => {
                set_availability(
                    &self.store,
                    Availability::Off(AvailabilityNote::FAILED.into()),
                );
                return true;
            }
        };
        inner.channel = Some(channel.clone());
        self.spawn_reader(lines, inner.token);
        let start = HelperRequest::Start {
            game: wanted.game.clone(),
            slot: wanted.slot,
            slot_name: wanted.slot_name.clone(),
            team: wanted.team,
            slot_data: wanted.slot_data.clone(),
            locations: wanted.all_locations.iter().copied().collect(),
        };
        let outcome = channel
            .send(&encode_helper_request(&start))
            .and_then(|()| self.send_items(inner, &items));
        if outcome.is_err() {
            self.fail(inner);
        }
        true
    }

    /// The session as the helper needs it, or `None` while the session isn't connected to a game.
    fn wanted(&self) -> Option<(Key, Vec<NetworkItem>)> {
        let state = lock(&self.store);
        if !matches!(state.status, ConnectionStatus::Connected) || state.game.is_empty() {
            return None;
        }
        let key = Key {
            game: state.game.clone(),
            slot: state.slot,
            team: state.team,
            slot_name: state.slot_name.clone(),
            slot_data: state.slot_data.clone(),
            all_locations: state.all_locations.clone(),
        };
        let items = state.items.iter().map(|item| item.network).collect();
        Some((key, items))
    }

    fn send_items(
        self: &Arc<Self>,
        inner: &mut Inner,
        items: &[NetworkItem],
    ) -> Result<(), HelperClosed> {
        if let Some(channel) = &inner.channel {
            channel.send(&encode_helper_request(&HelperRequest::Items(
                items.to_vec(),
            )))?;
        }
        inner.items_sent = items.len();
        inner.awaiting += 1;
        self.arm_deadline(inner);
        Ok(())
    }

    /// Each items request gets its own timer. When it fires, the helper is failed only if it is
    /// still the same channel, still owes a reply, and has said nothing since the timer was armed.
    fn arm_deadline(self: &Arc<Self>, inner: &Inner) {
        let (token, replies) = (inner.token, inner.replies);
        let service = Arc::downgrade(self);
        let deadline = self.reply_deadline;
        tokio::spawn(async move {
            tokio::time::sleep(deadline).await;
            if let Some(service) = service.upgrade() {
                service.deadline_passed(token, replies);
            }
        });
    }

    fn deadline_passed(&self, token: u64, replies_at_arm: usize) {
        let failed = {
            let mut inner = lock(&self.inner);
            let due = inner.token == token && inner.awaiting > 0 && inner.replies == replies_at_arm;
            if due {
                self.fail(&mut inner);
            }
            due
        };
        self.notify_if(failed);
    }

    fn fail(&self, inner: &mut Inner) {
        retire(inner);
        set_availability(
            &self.store,
            Availability::Off(AvailabilityNote::FAILED.into()),
        );
    }

    /// Reads the helper's stdout until it ends. Holds only a weak reference, so a dropped service
    /// ends the reader quietly.
    fn spawn_reader(self: &Arc<Self>, mut lines: Lines, token: u64) {
        let service = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                let Some(service) = service.upgrade() else {
                    return;
                };
                service.handle(&line, token);
            }
            if let Some(service) = service.upgrade() {
                service.ended(token);
            }
        });
    }

    fn handle(self: &Arc<Self>, line: &str, token: u64) {
        {
            let mut inner = lock(&self.inner);
            if inner.token != token {
                return;
            }
            let Some(event) = decode_helper_event(line) else {
                return;
            };
            inner.replies += 1;
            match &event {
                HelperEvent::Available(_) => {
                    inner.awaiting = inner.awaiting.saturating_sub(1);
                    // The next outstanding request still needs its own deadline.
                    if inner.awaiting > 0 {
                        self.arm_deadline(&inner);
                    }
                }
                HelperEvent::Unavailable { .. } => inner.awaiting = 0,
            }
            apply_helper_event(&event, &mut lock(&self.store));
            // The helper ignores every later request after "unavailable", so stop it. The key
            // stays: it isn't relaunched until the session changes.
            if matches!(event, HelperEvent::Unavailable { .. }) {
                retire(&mut inner);
            }
        }
        (self.notify)();
    }

    /// The helper's output ended. Only the current channel counts; a retired one was stopped on purpose.
    fn ended(&self, token: u64) {
        let failed = {
            let mut inner = lock(&self.inner);
            let current = inner.token == token;
            if current {
                self.fail(&mut inner);
            }
            current
        };
        self.notify_if(failed);
    }

    fn notify_if(&self, changed: bool) {
        if changed {
            (self.notify)();
        }
    }
}

/// Invalidates the token before stopping the channel, so its output ending is not mistaken for
/// a crash. The key is kept.
fn retire(inner: &mut Inner) {
    inner.token += 1;
    let old = inner.channel.take();
    inner.items_sent = 0;
    inner.awaiting = 0;
    inner.replies = 0;
    if let Some(old) = old {
        old.stop();
    }
}

fn set_availability(store: &Store, value: Availability) {
    lock(store).availability = value;
}

/// Poisoning is ignored: the guarded state is plain values, always valid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::NetworkItem;
    use crate::seams::no_notify;
    use crate::session::{ReceivedItem, make_base};
    use crate::testing::FakeChannel;
    use serde_json::json;
    use std::collections::VecDeque;

    /// Hands out the given channels in order and counts launches (the former Swift `Launcher`). Once they run
    /// out it answers `None`: the helper isn't installed.
    #[derive(Default)]
    struct Launcher {
        channels: Mutex<VecDeque<Launched>>,
        launches: Mutex<usize>,
    }

    impl Launcher {
        fn new(channels: Vec<(Arc<FakeChannel>, Lines)>) -> Arc<Launcher> {
            let queue = channels
                .into_iter()
                .map(|(channel, lines)| (channel as Arc<dyn HelperChannel>, lines))
                .collect();
            Arc::new(Launcher {
                channels: Mutex::new(queue),
                launches: Mutex::new(0),
            })
        }

        fn launch(&self) -> io::Result<Option<Launched>> {
            *self.launches.lock().unwrap() += 1;
            Ok(self.channels.lock().unwrap().pop_front())
        }

        fn launches(&self) -> usize {
            *self.launches.lock().unwrap()
        }
    }

    fn connected_store() -> Store {
        Arc::new(Mutex::new(make_base()))
    }

    fn new_service(store: &Store, launcher: &Arc<Launcher>) -> Arc<AvailabilityService> {
        let launcher = launcher.clone();
        let launch: HelperLaunch = Arc::new(move || launcher.launch());
        AvailabilityService::new(store.clone(), no_notify(), launch, REPLY_DEADLINE)
    }

    fn add_rare_candy(store: &Store) {
        store.lock().unwrap().items.push(ReceivedItem {
            id: 0,
            name: "Rare Candy".into(),
            from: "Mara".into(),
            network: NetworkItem {
                item: 5,
                location: 10,
                player: 2,
                flags: 0,
            },
        });
    }

    fn off(note: &str) -> Availability {
        Availability::Off(note.to_string())
    }

    fn ready(ids: &[i64]) -> Availability {
        Availability::Ready(ids.iter().copied().collect())
    }

    fn availability(store: &Store) -> Availability {
        store.lock().unwrap().availability.clone()
    }

    /// Lets spawned tasks run until `done` holds (the former Swift `eventually`), at most 200 turns.
    async fn eventually(done: impl Fn() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    /// Lets spawned tasks run until each waits on a timer or input. Used for "nothing happens".
    async fn settle() {
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn starts_helper_with_start_then_items() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        assert_eq!(fake.commands(), ["start", "items"]);
        assert!(fake.sent()[0].contains("\"game\":\"Pokemon Emerald\""));
        assert_eq!(availability(&store), Availability::Working);
    }

    #[tokio::test(start_paused = true)]
    async fn available_reply_becomes_ready() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        fake.push(r#"{"event":"available","locations":[11]}"#);
        eventually(|| availability(&store) == ready(&[11])).await;
        assert_eq!(availability(&store), ready(&[11]));
    }

    #[tokio::test(start_paused = true)]
    async fn new_items_send_full_list_once() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        add_rare_candy(&store);
        service.session_changed();
        service.session_changed();
        assert_eq!(fake.commands(), ["start", "items", "items"]);
        assert!(fake.sent()[2].contains("[[5,10,2,0]]"));
    }

    #[tokio::test(start_paused = true)]
    async fn missing_helper_shows_note() {
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![]));
        service.session_changed();
        service.session_changed();
        assert_eq!(availability(&store), off(AvailabilityNote::MISSING_HELPER));
    }

    #[tokio::test(start_paused = true)]
    async fn send_failure_turns_availability_off_and_stops_channel() {
        let (fake, lines) = FakeChannel::new();
        fake.set_fail_sends(true);
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        assert_eq!(availability(&store), off(AvailabilityNote::FAILED));
        assert!(fake.is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn launch_failure_shows_failed_note() {
        let store = connected_store();
        let launch: HelperLaunch = Arc::new(|| Err(io::Error::other("boom")));
        let service = AvailabilityService::new(store.clone(), no_notify(), launch, REPLY_DEADLINE);
        service.session_changed();
        assert_eq!(availability(&store), off(AvailabilityNote::FAILED));
    }

    #[tokio::test(start_paused = true)]
    async fn helper_exit_turns_availability_off() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        fake.push(r#"{"event":"available","locations":[11]}"#);
        eventually(|| availability(&store) == ready(&[11])).await;
        fake.finish();
        eventually(|| availability(&store) == off(AvailabilityNote::FAILED)).await;
        assert_eq!(availability(&store), off(AvailabilityNote::FAILED));
    }

    #[tokio::test(start_paused = true)]
    async fn late_reply_from_old_session_is_ignored() {
        let (first, first_lines) = FakeChannel::new();
        let (second, second_lines) = FakeChannel::new();
        let store = connected_store();
        let launcher = Launcher::new(vec![
            (first.clone(), first_lines),
            (second.clone(), second_lines),
        ]);
        let service = new_service(&store, &launcher);
        service.session_changed();
        store.lock().unwrap().slot_data = json!({"x": 1});
        service.session_changed();
        assert_eq!(launcher.launches(), 2);
        assert!(first.is_stopped());
        first.push(r#"{"event":"available","locations":[11]}"#);
        first.finish();
        settle().await;
        assert_eq!(availability(&store), Availability::Working);
        second.push(r#"{"event":"available","locations":[12]}"#);
        eventually(|| availability(&store) == ready(&[12])).await;
        assert_eq!(availability(&store), ready(&[12]));
    }

    #[tokio::test(start_paused = true)]
    async fn reconnect_to_same_room_keeps_helper() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let launcher = Launcher::new(vec![(fake.clone(), lines)]);
        let service = new_service(&store, &launcher);
        service.session_changed();
        store.lock().unwrap().status = ConnectionStatus::Reconnecting;
        service.session_changed();
        store.lock().unwrap().status = ConnectionStatus::Connected;
        service.session_changed();
        assert_eq!(launcher.launches(), 1);
        assert!(!fake.is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn stop_ends_helper_quietly() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        service.stop();
        fake.finish();
        settle().await;
        assert!(fake.is_stopped());
        assert_eq!(availability(&store), off(""));
    }

    #[tokio::test(start_paused = true)]
    async fn no_reply_before_deadline_turns_availability_off() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        settle().await;
        tokio::time::advance(REPLY_DEADLINE).await;
        eventually(|| availability(&store) == off(AvailabilityNote::FAILED)).await;
        assert_eq!(availability(&store), off(AvailabilityNote::FAILED));
        assert!(fake.is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn reply_before_deadline_keeps_helper() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        fake.push(r#"{"event":"available","locations":[11]}"#);
        eventually(|| availability(&store) == ready(&[11])).await;
        settle().await;
        tokio::time::advance(REPLY_DEADLINE).await;
        settle().await;
        assert_eq!(availability(&store), ready(&[11]));
        assert!(!fake.is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn unavailable_reply_disarms_deadline() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        fake.push(r#"{"event":"unavailable","reason":"no_adapter"}"#);
        eventually(|| availability(&store) == off(AvailabilityNote::NO_ADAPTER)).await;
        settle().await;
        tokio::time::advance(REPLY_DEADLINE).await;
        settle().await;
        assert_eq!(availability(&store), off(AvailabilityNote::NO_ADAPTER));
    }

    #[tokio::test(start_paused = true)]
    async fn items_after_unavailable_are_not_sent_and_note_survives() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        fake.push(r#"{"event":"unavailable","reason":"no_adapter"}"#);
        eventually(|| availability(&store) == off(AvailabilityNote::NO_ADAPTER)).await;
        add_rare_candy(&store);
        service.session_changed();
        tokio::time::advance(REPLY_DEADLINE).await;
        settle().await;
        assert_eq!(availability(&store), off(AvailabilityNote::NO_ADAPTER));
        assert_eq!(fake.commands(), ["start", "items"]);
    }

    #[tokio::test(start_paused = true)]
    async fn old_channel_deadline_ignored_after_reconnect() {
        let (first, first_lines) = FakeChannel::new();
        let (second, second_lines) = FakeChannel::new();
        let store = connected_store();
        let launcher = Launcher::new(vec![
            (first.clone(), first_lines),
            (second.clone(), second_lines),
        ]);
        let service = new_service(&store, &launcher);
        service.session_changed();
        settle().await;
        // The first channel's deadline is at 30 s. The second one's is at 40 s, so the stale
        // timer fires alone at 30 s.
        tokio::time::advance(Duration::from_secs(10)).await;
        store.lock().unwrap().slot_data = json!({"x": 1});
        service.session_changed();
        settle().await;
        tokio::time::advance(Duration::from_secs(20)).await;
        settle().await;
        assert!(!second.is_stopped());
        assert_eq!(availability(&store), Availability::Working);
    }

    #[tokio::test(start_paused = true)]
    async fn second_outstanding_request_still_has_deadline() {
        let (fake, lines) = FakeChannel::new();
        let store = connected_store();
        let service = new_service(&store, &Launcher::new(vec![(fake.clone(), lines)]));
        service.session_changed();
        add_rare_candy(&store);
        service.session_changed();
        assert_eq!(fake.commands(), ["start", "items", "items"]);
        fake.push(r#"{"event":"available","locations":[11]}"#);
        eventually(|| availability(&store) == ready(&[11])).await;
        settle().await;
        // The first two timers see a reply since they were armed, so only the third fails.
        tokio::time::advance(REPLY_DEADLINE).await;
        eventually(|| availability(&store) == off(AvailabilityNote::FAILED)).await;
        assert_eq!(availability(&store), off(AvailabilityNote::FAILED));
        assert!(fake.is_stopped());
    }
}
