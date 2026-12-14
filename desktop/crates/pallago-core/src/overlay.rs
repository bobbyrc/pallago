//! The stream overlay's state: what the four widgets need, folded from the session. The session
//! reducer calls the `on_*` hooks as packets arrive; `observe` follows the clock-dependent stuck
//! state after every change; `snapshot` and `changes` turn the state into the feed's events
//! (documented in `docs/overlay-feed.md`). Everything here is pure: time is passed in.

use crate::api::{ConnectionStatus, ItemKind, Moment};
use crate::helper::Availability;
use crate::packets::NetworkItem;
use crate::session::{SessionState, item_kind, item_name, location_name};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// The `v` field of every feed payload.
pub const FEED_VERSION: u32 = 1;
/// Archipelago's `ClientStatus.CLIENT_GOAL`.
pub const CLIENT_GOAL: i64 = 30;
/// "Waiting on" names at most this many items.
const WAITING_ON_MAX: usize = 2;
/// Item events nobody has taken yet are dropped past this many, oldest first.
const OUTBOX_CAP: usize = 100;

/// The data storage key holding a player's client status.
pub fn client_status_key(team: i64, slot: i64) -> String {
    format!("_read_client_status_{team}_{slot}")
}

// ---------- Feed types ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FeedItemKind {
    Progression,
    Useful,
    Filler,
    Trap,
}

impl From<ItemKind> for FeedItemKind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Progression => FeedItemKind::Progression,
            ItemKind::Useful => FeedItemKind::Useful,
            ItemKind::Other => FeedItemKind::Filler,
            ItemKind::Trap => FeedItemKind::Trap,
        }
    }
}

/// The streamer's part in an item event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Sender,
    Receiver,
    /// The streamer found their own item.
    Both,
    Neither,
}

/// One item sent in the room, from a live `ItemSend`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemEvent {
    pub sender: i64,
    pub sender_name: String,
    pub receiver: i64,
    pub receiver_name: String,
    /// Named in the receiver's game.
    pub item: String,
    pub kind: FeedItemKind,
    /// Named in the sender's game: where the item was found.
    pub location: String,
    pub role: Role,
    pub preview: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayPlayer {
    pub slot: i64,
    pub name: String,
    pub game: String,
    /// Reached their goal.
    pub finished: bool,
    /// The streamer's own slot.
    pub own: bool,
    /// Items they sent this session.
    pub sent: usize,
    /// Rises with each item event they took part in; 0 for none this session.
    pub active: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingOn {
    pub item: String,
    /// The player whose world holds it.
    pub holder: String,
    pub location: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StuckView {
    /// Not in a room, or the tracker can't tell what is reachable: checks only.
    Unknown { done: usize, total: usize },
    /// Checks are reachable.
    Moving { in_logic: usize },
    /// No unchecked location is reachable since `since_ms` (Unix ms).
    Stuck {
        since_ms: i64,
        waiting_on: Vec<WaitingOn>,
    },
    /// The slot reached its goal.
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gift {
    pub item: String,
    pub from: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopSender {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsView {
    /// None until the session has connected.
    pub checks_at_start: Option<usize>,
    pub checks_now: usize,
    pub total: usize,
    /// The most recent progression item received from another player.
    pub best_gift: Option<Gift>,
    /// The longest finished stuck stretch; None while availability has never been known.
    pub longest_stuck_ms: Option<i64>,
    /// Who sent the streamer the most items.
    pub top_sender: Option<TopSender>,
    /// Items the streamer sent to others.
    pub sent_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub connected: bool,
    pub own_slot: i64,
    pub players: Vec<OverlayPlayer>,
    pub stuck: StuckView,
    pub stats: StatsView,
    pub recap: bool,
    pub preview: bool,
}

/// One feed event, named as on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedEvent {
    Snapshot(Snapshot),
    Item { id: u64, item: ItemEvent },
    Players(Vec<OverlayPlayer>),
    Stuck(StuckView),
    Stats(StatsView),
    Recap(bool),
}

impl FeedEvent {
    pub fn name(&self) -> &'static str {
        match self {
            FeedEvent::Snapshot(_) => "snapshot",
            FeedEvent::Item { .. } => "item",
            FeedEvent::Players(_) => "players",
            FeedEvent::Stuck(_) => "stuck",
            FeedEvent::Stats(_) => "stats",
            FeedEvent::Recap(_) => "recap",
        }
    }

    /// The JSON payload, with `v`.
    pub fn payload(&self) -> Value {
        let mut value = match self {
            FeedEvent::Snapshot(s) => json!(s),
            FeedEvent::Item { id, item } => {
                let mut v = json!(item);
                v["id"] = json!(id);
                v
            }
            FeedEvent::Players(players) => json!({ "players": players }),
            FeedEvent::Stuck(stuck) => json!(stuck),
            FeedEvent::Stats(stats) => json!(stats),
            FeedEvent::Recap(visible) => json!({ "visible": visible }),
        };
        value["v"] = json!(FEED_VERSION);
        value
    }

    /// The event as one server-sent-events frame.
    pub fn sse(&self) -> String {
        format!("event: {}\ndata: {}\n\n", self.name(), self.payload())
    }
}

// ---------- Session state ----------

/// The overlay's part of the session: statistics from connecting (or Reset session) on, the item
/// events not yet broadcast, and the stuck clock. Kept in memory only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayStats {
    pub checks_at_start: Option<usize>,
    pub best_gift: Option<Gift>,
    /// slot -> (items received from them, `seq` of the latest).
    pub received_from: BTreeMap<i64, (usize, u64)>,
    pub sent_out: usize,
    /// slot -> items they sent.
    pub sent_by: BTreeMap<i64, usize>,
    /// slot -> `seq` of their latest item event.
    pub active: BTreeMap<i64, u64>,
    pub seq: u64,
    /// Item events for the feed, oldest first; `take_items` empties it.
    pub outbox: Vec<ItemEvent>,
    pub availability_known: bool,
    pub stuck_since: Option<i64>,
    pub longest_stuck_ms: i64,
    /// Whether the slot had reached its goal at the last look; None until its status is known,
    /// so connecting to a finished slot doesn't count as reaching the goal.
    pub goal_seen: Option<bool>,
    pub recap: bool,
}

pub(crate) fn on_connected(state: &mut SessionState) {
    let done = state.done_count();
    state.overlay.checks_at_start.get_or_insert(done);
}

pub(crate) fn on_retrieved(state: &mut SessionState, keys: &BTreeMap<String, Value>) {
    for (key, value) in keys {
        set_status(state, key, value);
    }
    // The first answer about the slot's own status: from here on, reaching the goal shows the recap.
    if state.overlay.goal_seen.is_none() && keys.contains_key(&own_key(state)) {
        state.overlay.goal_seen = Some(own_goal(state));
    }
}

pub(crate) fn on_set_reply(state: &mut SessionState, key: &str, value: &Value) {
    set_status(state, key, value);
}

fn own_key(state: &SessionState) -> String {
    client_status_key(state.team, state.slot)
}

fn set_status(state: &mut SessionState, key: &str, value: &Value) {
    let prefix = format!("_read_client_status_{}_", state.team);
    let Some(slot) = key
        .strip_prefix(&prefix)
        .and_then(|s| s.parse::<i64>().ok())
    else {
        return;
    };
    match value.as_i64() {
        Some(status) => state.client_status.insert(slot, status),
        None => state.client_status.remove(&slot),
    };
}

pub(crate) fn on_item_send(state: &mut SessionState, receiving: i64, item: &NetworkItem) {
    let own = state.slot;
    let sender = item.player;
    let kind = FeedItemKind::from(item_kind(item.flags));
    let role = match (sender == own, receiving == own) {
        (true, true) => Role::Both,
        (true, false) => Role::Sender,
        (false, true) => Role::Receiver,
        (false, false) => Role::Neither,
    };
    let game = |slot: i64| state.slot_games.get(&slot).map(String::as_str);
    let event = ItemEvent {
        sender,
        sender_name: state.player_name(sender),
        receiver: receiving,
        receiver_name: state.player_name(receiving),
        item: item_name(item.item, game(receiving), &state.data),
        kind,
        location: location_name(item.location, game(sender), &state.data),
        role,
        preview: false,
    };
    let stats = &mut state.overlay;
    stats.seq += 1;
    let seq = stats.seq;
    stats.active.insert(sender, seq);
    stats.active.insert(receiving, seq);
    *stats.sent_by.entry(sender).or_default() += 1;
    if role == Role::Receiver {
        let entry = stats.received_from.entry(sender).or_default();
        *entry = (entry.0 + 1, seq);
        if kind == FeedItemKind::Progression {
            stats.best_gift = Some(Gift {
                item: event.item.clone(),
                from: event.sender_name.clone(),
            });
        }
    }
    if role == Role::Sender {
        stats.sent_out += 1;
    }
    stats.outbox.push(event);
    if stats.outbox.len() > OUTBOX_CAP {
        let extra = stats.outbox.len() - OUTBOX_CAP;
        stats.outbox.drain(..extra);
    }
}

/// The item events since the last call, oldest first.
pub fn take_items(state: &mut SessionState) -> Vec<ItemEvent> {
    std::mem::take(&mut state.overlay.outbox)
}

fn connected(state: &SessionState) -> bool {
    matches!(
        state.status,
        ConnectionStatus::Connected | ConnectionStatus::Reconnecting
    )
}

/// The slot reached its goal, as the server reports it. Every check done is not the goal.
fn own_goal(state: &SessionState) -> bool {
    state.client_status.get(&state.slot) == Some(&CLIENT_GOAL)
}

fn stuck_now(state: &SessionState) -> bool {
    connected(state)
        && !own_goal(state)
        && !state.finished()
        && matches!(state.availability, Availability::Ready(_))
        && state.available().is_empty()
}

/// Follows the stuck clock and the goal after any change to the session. Call after every change.
pub fn observe(state: &mut SessionState, now_ms: i64) {
    let stuck = stuck_now(state);
    let goal = own_goal(state);
    let ready = connected(state) && matches!(state.availability, Availability::Ready(_));
    let stats = &mut state.overlay;
    stats.availability_known |= ready;
    match (stats.stuck_since, stuck) {
        (None, true) => stats.stuck_since = Some(now_ms),
        (Some(since), false) => {
            stats.longest_stuck_ms = stats.longest_stuck_ms.max(now_ms - since);
            stats.stuck_since = None;
        }
        _ => {}
    }
    // polish: the goal moment is news only when it is reached live, not when a finished room opens.
    let reached = matches!(stats.goal_seen, Some(false)) && goal;
    if let Some(seen) = stats.goal_seen {
        if goal && !seen {
            stats.recap = true;
        }
        stats.goal_seen = Some(goal);
    }
    if reached {
        state.moments.push(Moment::Goal {
            game: state.game.clone(),
            slot_name: state.slot_name.clone(),
            checks: state.done_count(),
            total: state.total_count(),
            items_sent: state.overlay.sent_out,
        });
    }
}

/// Reset session: statistics start over; the recap hides.
pub fn reset(state: &mut SessionState) {
    let fresh = OverlayStats {
        checks_at_start: connected(state).then(|| state.done_count()),
        availability_known: state.overlay.availability_known,
        // The meter is live state, not a statistic: a stretch in progress keeps counting.
        stuck_since: state.overlay.stuck_since,
        goal_seen: state.overlay.goal_seen,
        outbox: std::mem::take(&mut state.overlay.outbox),
        ..OverlayStats::default()
    };
    state.overlay = fresh;
}

pub fn set_recap(state: &mut SessionState, visible: bool) {
    state.overlay.recap = visible;
}

/// The feed's whole state.
pub fn snapshot(state: &SessionState) -> Snapshot {
    let stats = &state.overlay;
    let in_room = connected(state);
    let goal = own_goal(state);
    let players = if in_room {
        state
            .players
            .iter()
            .map(|(slot, name)| OverlayPlayer {
                slot: *slot,
                name: name.clone(),
                game: state.slot_games.get(slot).cloned().unwrap_or_default(),
                finished: if *slot == state.slot {
                    goal
                } else {
                    state.client_status.get(slot) == Some(&CLIENT_GOAL)
                },
                own: *slot == state.slot,
                sent: stats.sent_by.get(slot).copied().unwrap_or(0),
                active: stats.active.get(slot).copied().unwrap_or(0),
            })
            .collect()
    } else {
        Vec::new()
    };
    let (done, total) = (state.done_count(), state.total_count());
    let stuck = if !in_room {
        StuckView::Unknown { done, total }
    } else if goal {
        StuckView::Finished
    } else if !matches!(state.availability, Availability::Ready(_)) || state.finished() {
        StuckView::Unknown { done, total }
    } else if let Some(since_ms) = stats.stuck_since.filter(|_| stuck_now(state)) {
        StuckView::Stuck {
            since_ms,
            waiting_on: waiting_on(state),
        }
    } else {
        StuckView::Moving {
            in_logic: state.available().len(),
        }
    };
    let top_sender = stats
        .received_from
        .iter()
        .max_by_key(|(_, (count, seq))| (*count, *seq))
        .map(|(slot, (count, _))| TopSender {
            name: state.player_name(*slot),
            count: *count,
        });
    Snapshot {
        connected: in_room,
        own_slot: state.slot,
        players,
        stuck,
        stats: StatsView {
            checks_at_start: stats.checks_at_start,
            checks_now: done,
            total,
            best_gift: stats.best_gift.clone(),
            longest_stuck_ms: stats.availability_known.then_some(stats.longest_stuck_ms),
            top_sender,
            sent_out: stats.sent_out,
        },
        recap: stats.recap,
        preview: false,
    }
}

/// The streamer's unfound progression items that a hint has revealed, with who holds them.
fn waiting_on(state: &SessionState) -> Vec<WaitingOn> {
    let game = |slot: i64| state.slot_games.get(&slot).map(String::as_str);
    state
        .hints
        .iter()
        .filter(|h| h.receiving_player == state.slot && !h.found)
        // A hint without flags (an older server) counts as progression.
        .filter(|h| h.item_flags.is_none_or(|f| f & 1 != 0))
        .take(WAITING_ON_MAX)
        .map(|h| WaitingOn {
            item: item_name(h.item, game(h.receiving_player), &state.data),
            holder: state.player_name(h.finding_player),
            location: location_name(h.location, game(h.finding_player), &state.data),
        })
        .collect()
}

/// The events that take a page from `prev` to `next`.
pub fn changes(prev: &Snapshot, next: &Snapshot) -> Vec<FeedEvent> {
    if prev.connected != next.connected
        || prev.own_slot != next.own_slot
        || prev.preview != next.preview
    {
        return vec![FeedEvent::Snapshot(next.clone())];
    }
    let mut events = Vec::new();
    if prev.players != next.players {
        events.push(FeedEvent::Players(next.players.clone()));
    }
    if prev.stuck != next.stuck {
        events.push(FeedEvent::Stuck(next.stuck.clone()));
    }
    if prev.stats != next.stats {
        events.push(FeedEvent::Stats(next.stats.clone()));
    }
    if prev.recap != next.recap {
        events.push(FeedEvent::Recap(next.recap));
    }
    events
}

// ---------- Preview ----------

/// Preview's fake room, then its scripted events, each after the wait before it. The caller ends
/// with the real snapshot.
pub fn preview_script(now_ms: i64) -> (Snapshot, Vec<(Duration, FeedEvent)>) {
    let names = ["You", "Mara", "Alex", "Sam", "Jun"];
    let games = [
        "Ocarina of Time",
        "A Link to the Past",
        "Pokemon Emerald",
        "Super Metroid",
        "Hollow Knight",
    ];
    let players = (1..=5)
        .map(|slot| OverlayPlayer {
            slot,
            name: names[slot as usize - 1].to_string(),
            game: games[slot as usize - 1].to_string(),
            finished: slot == 5,
            own: slot == 1,
            sent: [12, 9, 15, 4, 20][slot as usize - 1],
            active: 0,
        })
        .collect();
    let room = Snapshot {
        connected: true,
        own_slot: 1,
        players,
        stuck: StuckView::Stuck {
            since_ms: now_ms - 252_000,
            waiting_on: vec![
                WaitingOn {
                    item: "Hookshot".into(),
                    holder: "Mara".into(),
                    location: "Kakariko Well".into(),
                },
                WaitingOn {
                    item: "Bow".into(),
                    holder: "Alex".into(),
                    location: "Route 104".into(),
                },
            ],
        },
        stats: StatsView {
            checks_at_start: Some(48),
            checks_now: 112,
            total: 273,
            best_gift: Some(Gift {
                item: "Hookshot".into(),
                from: "Mara".into(),
            }),
            longest_stuck_ms: Some(1_380_000),
            top_sender: Some(TopSender {
                name: "Mara".into(),
                count: 14,
            }),
            sent_out: 12,
        },
        recap: false,
        preview: true,
    };
    let item = |sender: i64, receiver: i64, name: &str, kind: FeedItemKind, location: &str| {
        let role = match (sender == 1, receiver == 1) {
            (true, true) => Role::Both,
            (true, false) => Role::Sender,
            (false, true) => Role::Receiver,
            (false, false) => Role::Neither,
        };
        FeedEvent::Item {
            id: 0,
            item: ItemEvent {
                sender,
                sender_name: names[sender as usize - 1].into(),
                receiver,
                receiver_name: names[receiver as usize - 1].into(),
                item: name.into(),
                kind,
                location: location.into(),
                role,
                preview: true,
            },
        }
    };
    use FeedItemKind::{Filler, Progression, Trap, Useful};
    let s = Duration::from_millis;
    let script = vec![
        (s(800), item(2, 1, "Hookshot", Progression, "Kakariko Well")),
        (
            s(1500),
            item(1, 3, "Bomb Bag", Useful, "Deku Tree - Slingshot Chest"),
        ),
        (
            s(1500),
            item(4, 1, "Rupees (5)", Filler, "Brinstar - Missile"),
        ),
        (
            s(1500),
            item(3, 1, "Ice Trap", Trap, "Petalburg Woods - Item"),
        ),
        (
            s(1500),
            item(5, 4, "Morph Ball", Progression, "King's Pass"),
        ),
        (
            s(1500),
            item(1, 1, "Small Key", Useful, "Forest Temple - Map Chest"),
        ),
        (s(2500), FeedEvent::Recap(true)),
        (s(6000), FeedEvent::Recap(false)),
    ];
    (room, script)
}

// twitch:
/// The stuck meter as the prediction engine reads it. A clear is real only when something became
/// reachable while connected with availability known; every other "not stuck" is not.
pub fn stuck_reading(state: &SessionState) -> crate::predictions::StuckReading {
    use crate::predictions::{ClearReason, StuckReading};
    if stuck_now(state) {
        StuckReading::Full
    } else if state.status == ConnectionStatus::Connected
        && !own_goal(state)
        && !state.finished()
        && matches!(state.availability, Availability::Ready(_))
        && !state.available().is_empty()
    {
        StuckReading::Clear(ClearReason::Reachable)
    } else {
        StuckReading::Clear(ClearReason::NotReal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::ServerPacket;
    use crate::session::{apply, make_base};
    use std::collections::BTreeSet;

    fn item_send(receiving: i64, sender: i64, flags: i64) -> ServerPacket {
        ServerPacket::PrintJson {
            kind: Some("ItemSend".into()),
            data: vec![],
            receiving: Some(receiving),
            item: Some(NetworkItem {
                item: 5,
                location: 10,
                player: sender,
                flags,
            }),
            slot: None,
            team: None,
            message: None,
        }
    }

    fn ready(state: &mut SessionState, ids: &[i64]) {
        state.availability = Availability::Ready(ids.iter().copied().collect::<BTreeSet<_>>());
    }

    #[test]
    fn item_sends_become_events_with_names_kinds_and_roles() {
        let mut state = make_base();
        apply(&item_send(1, 2, 1), &mut state, 0);
        apply(&item_send(2, 1, 4), &mut state, 0);
        apply(&item_send(1, 1, 0), &mut state, 0);
        let events = take_items(&mut state);
        assert_eq!(
            events[0],
            ItemEvent {
                sender: 2,
                sender_name: "Mara".into(),
                receiver: 1,
                receiver_name: "Bridge".into(),
                item: "Rare Candy".into(),
                kind: FeedItemKind::Progression,
                location: "Chest".into(),
                role: Role::Receiver,
                preview: false,
            }
        );
        assert_eq!(
            (events[1].item.as_str(), events[1].kind, events[1].role),
            ("Hookshot", FeedItemKind::Trap, Role::Sender)
        );
        assert_eq!(events[1].location, "Route 102 - Item");
        assert_eq!(
            (events[2].kind, events[2].role),
            (FeedItemKind::Filler, Role::Both)
        );
        assert!(take_items(&mut state).is_empty());
    }

    #[test]
    fn replayed_received_items_make_no_events() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![NetworkItem {
                    item: 5,
                    location: 10,
                    player: 2,
                    flags: 1,
                }],
            },
            &mut state,
            0,
        );
        assert!(take_items(&mut state).is_empty());
        assert_eq!(snapshot(&state).stats.best_gift, None);
    }

    #[test]
    fn statistics_count_gifts_senders_and_items_sent_out() {
        let mut state = make_base();
        apply(&item_send(1, 2, 1), &mut state, 0);
        apply(&item_send(1, 2, 0), &mut state, 0);
        apply(&item_send(2, 1, 2), &mut state, 0);
        apply(&item_send(1, 1, 1), &mut state, 0);
        let stats = snapshot(&state).stats;
        assert_eq!(stats.checks_at_start, Some(1));
        assert_eq!((stats.checks_now, stats.total), (1, 3));
        assert_eq!(
            stats.best_gift,
            Some(Gift {
                item: "Rare Candy".into(),
                from: "Mara".into()
            })
        );
        assert_eq!(
            stats.top_sender,
            Some(TopSender {
                name: "Mara".into(),
                count: 2
            })
        );
        assert_eq!(stats.sent_out, 1);
        assert_eq!(stats.longest_stuck_ms, None);
        let players = snapshot(&state).players;
        assert_eq!((players[0].sent, players[1].sent), (2, 2));
        assert!(players[0].active > 0 && players[0].own);
    }

    #[test]
    fn checks_at_start_survive_a_reconnect() {
        let mut state = make_base();
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![11]),
            },
            &mut state,
            0,
        );
        let mut again = make_base();
        again.overlay = state.overlay.clone();
        again.checked.insert(11);
        on_connected(&mut again);
        assert_eq!(snapshot(&again).stats.checks_at_start, Some(1));
    }

    #[test]
    fn stuck_starts_and_ends_with_reachable_checks_and_keeps_the_longest_stretch() {
        let mut state = make_base();
        observe(&mut state, 1_000);
        assert_eq!(
            snapshot(&state).stuck,
            StuckView::Unknown { done: 1, total: 3 }
        );
        ready(&mut state, &[11]);
        observe(&mut state, 2_000);
        assert_eq!(snapshot(&state).stuck, StuckView::Moving { in_logic: 1 });
        assert_eq!(snapshot(&state).stats.longest_stuck_ms, Some(0));
        ready(&mut state, &[]);
        observe(&mut state, 5_000);
        observe(&mut state, 9_000);
        assert_eq!(
            snapshot(&state).stuck,
            StuckView::Stuck {
                since_ms: 5_000,
                waiting_on: vec![]
            }
        );
        ready(&mut state, &[12]);
        observe(&mut state, 65_000);
        assert_eq!(snapshot(&state).stats.longest_stuck_ms, Some(60_000));
        ready(&mut state, &[]);
        observe(&mut state, 70_000);
        ready(&mut state, &[12]);
        observe(&mut state, 71_000);
        assert_eq!(snapshot(&state).stats.longest_stuck_ms, Some(60_000));
    }

    #[test]
    fn disconnecting_ends_a_stuck_stretch() {
        let mut state = make_base();
        ready(&mut state, &[]);
        observe(&mut state, 0);
        state.status = ConnectionStatus::Idle;
        observe(&mut state, 30_000);
        let snap = snapshot(&state);
        assert_eq!(snap.stuck, StuckView::Unknown { done: 1, total: 3 });
        assert_eq!(snap.stats.longest_stuck_ms, Some(30_000));
        assert!(!snap.connected && snap.players.is_empty());
    }

    #[test]
    fn waiting_on_names_up_to_two_hinted_progression_items() {
        let mut state = make_base();
        let hint = |item_flags: Value, found: bool| {
            json!({"receiving_player": 1, "finding_player": 2, "location": 10, "item": 5,
                   "found": found, "item_flags": item_flags})
        };
        apply(
            &ServerPacket::SetReply {
                key: state.hints_key(),
                value: json!([
                    hint(json!(2), false),
                    hint(json!(1), true),
                    hint(json!(1), false),
                    {"receiving_player": 1, "finding_player": 2, "location": 10, "item": 5, "found": false},
                    hint(json!(1), false),
                ]),
            },
            &mut state,
            0,
        );
        ready(&mut state, &[]);
        observe(&mut state, 0);
        let StuckView::Stuck { waiting_on, .. } = snapshot(&state).stuck else {
            panic!("not stuck");
        };
        assert_eq!(
            waiting_on,
            vec![
                WaitingOn {
                    item: "Rare Candy".into(),
                    holder: "Mara".into(),
                    location: "Chest".into()
                };
                2
            ]
        );
        assert_eq!(state.hints[0].item_flags, Some(2));
        assert_eq!(state.hints[3].item_flags, None);
    }

    #[test]
    fn client_status_marks_players_finished_and_reaching_the_goal_shows_the_recap() {
        let mut state = make_base();
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([
                    (client_status_key(0, 1), json!(20)),
                    (client_status_key(0, 2), json!(30)),
                    (client_status_key(1, 2), json!(30)),
                ]),
            },
            &mut state,
            0,
        );
        observe(&mut state, 0);
        let snap = snapshot(&state);
        assert_eq!(
            snap.players.iter().map(|p| p.finished).collect::<Vec<_>>(),
            [false, true]
        );
        assert!(!snap.recap);
        apply(
            &ServerPacket::SetReply {
                key: client_status_key(0, 1),
                value: json!(30),
            },
            &mut state,
            0,
        );
        observe(&mut state, 0);
        let snap = snapshot(&state);
        assert!(snap.recap && snap.players[0].finished);
        assert_eq!(snap.stuck, StuckView::Finished);
    }

    #[test]
    fn connecting_to_a_finished_slot_does_not_show_the_recap() {
        let mut state = make_base();
        observe(&mut state, 0);
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([(client_status_key(0, 1), json!(30))]),
            },
            &mut state,
            0,
        );
        observe(&mut state, 0);
        assert!(!snapshot(&state).recap);
    }

    #[test]
    fn opening_a_finished_room_or_reconnecting_to_it_is_no_goal_moment() {
        let mut state = make_base();
        let finished = ServerPacket::Retrieved {
            keys: BTreeMap::from([(client_status_key(0, 1), json!(30))]),
        };
        apply(&finished, &mut state, 0);
        observe(&mut state, 0);
        assert!(state.moments.is_empty());

        apply(&finished, &mut state, 0);
        observe(&mut state, 0);
        assert!(state.moments.is_empty());
    }

    #[test]
    fn reaching_the_goal_live_is_one_goal_moment() {
        let mut state = make_base();
        apply(&item_send(2, 1, 0), &mut state, 0);
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([(client_status_key(0, 1), json!(20))]),
            },
            &mut state,
            0,
        );
        observe(&mut state, 0);
        assert!(state.moments.is_empty());

        apply(
            &ServerPacket::SetReply {
                key: client_status_key(0, 1),
                value: json!(30),
            },
            &mut state,
            0,
        );
        observe(&mut state, 0);
        observe(&mut state, 0);
        assert_eq!(
            state.moments,
            [Moment::Goal {
                game: "Pokemon Emerald".into(),
                slot_name: "Bridge".into(),
                checks: state.done_count(),
                total: state.total_count(),
                items_sent: 1,
            }]
        );
    }

    #[test]
    fn reset_starts_the_statistics_over_and_hides_the_recap() {
        let mut state = make_base();
        apply(&item_send(1, 2, 1), &mut state, 0);
        ready(&mut state, &[]);
        observe(&mut state, 0);
        set_recap(&mut state, true);
        state.checked.insert(11);
        reset(&mut state);
        let snap = snapshot(&state);
        assert_eq!(snap.stats.checks_at_start, Some(2));
        assert_eq!((snap.stats.best_gift, snap.stats.top_sender), (None, None));
        assert_eq!(snap.stats.longest_stuck_ms, Some(0));
        assert!(!snap.recap);
        assert!(
            matches!(snap.stuck, StuckView::Stuck { since_ms: 0, .. }),
            "the live meter keeps counting; only the statistics start over"
        );
        assert_eq!(take_items(&mut state).len(), 1, "unsent items are kept");
    }

    #[test]
    fn every_check_done_without_the_goal_is_neither_stuck_nor_finished() {
        let mut state = make_base();
        state.checked.extend(state.all_locations.clone());
        ready(&mut state, &[]);
        observe(&mut state, 0);
        observe(&mut state, 60_000);
        let snap = snapshot(&state);
        let total = state.total_count();
        assert_eq!(snap.stuck, StuckView::Unknown { done: total, total });
        assert!(!snap.players[0].finished && !snap.recap);
    }

    #[test]
    fn changes_name_only_the_parts_that_moved() {
        let mut state = make_base();
        let before = snapshot(&state);
        assert!(changes(&before, &before).is_empty());
        apply(&item_send(1, 2, 1), &mut state, 0);
        let names: Vec<_> = changes(&before, &snapshot(&state))
            .iter()
            .map(FeedEvent::name)
            .collect();
        assert_eq!(names, ["players", "stats"]);
        let mut gone = state.clone();
        gone.status = ConnectionStatus::Idle;
        let events = changes(&snapshot(&state), &snapshot(&gone));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name(), "snapshot");
    }

    #[test]
    fn payloads_carry_the_version_and_sse_frames_name_the_event() {
        let event = FeedEvent::Stuck(StuckView::Moving { in_logic: 3 });
        assert_eq!(
            event.payload(),
            json!({"v": 1, "kind": "moving", "inLogic": 3})
        );
        assert_eq!(
            FeedEvent::Recap(true).sse(),
            "event: recap\ndata: {\"v\":1,\"visible\":true}\n\n"
        );
        let (room, script) = preview_script(1_000_000);
        assert!(room.preview);
        assert!(script.iter().all(|(_, e)| match e {
            FeedEvent::Item { item, .. } => item.preview,
            _ => true,
        }));
        let item = &script[0].1;
        assert_eq!(item.payload()["role"], "receiver");
        assert_eq!(item.payload()["senderName"], "Mara");
    }

    // twitch:
    #[test]
    fn stuck_reading_is_full_only_when_stuck_and_a_clear_is_real_otherwise() {
        use crate::predictions::{ClearReason, StuckReading};
        let mut state = make_base();
        ready(&mut state, &[]);
        assert_eq!(stuck_reading(&state), StuckReading::Full);

        ready(&mut state, &[11]);
        assert_eq!(
            stuck_reading(&state),
            StuckReading::Clear(ClearReason::Reachable)
        );

        state.status = ConnectionStatus::Reconnecting;
        assert_eq!(
            stuck_reading(&state),
            StuckReading::Clear(ClearReason::NotReal)
        );

        let mut unknown = make_base();
        unknown.availability = Availability::Working;
        assert_eq!(
            stuck_reading(&unknown),
            StuckReading::Clear(ClearReason::NotReal)
        );

        let mut finished = make_base();
        ready(&mut finished, &[11]);
        finished.checked.extend([11, 12]);
        assert_eq!(
            stuck_reading(&finished),
            StuckReading::Clear(ClearReason::NotReal)
        );
    }
}
