//! The session state and its pure reducer `apply` (the former Swift `Session`). `SessionState` is
//! FROZEN; the unit implements everything else in this file.

use crate::api::ConnectionStatus;
use crate::api::{
    ActivityView, AvailabilityView, CheckView, RegionView, SessionView, TrackerFilter,
};
use crate::helper::Availability;
use crate::packets::ServerPacket;
use crate::packets::{GameData, NetworkItem};
use crate::regions::{Region, build_regions};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// The one session, shared by `ApClient`, `AvailabilityService` and `App`. A std mutex: never
/// hold it across an `.await`.
pub type Store = Arc<Mutex<SessionState>>;

#[derive(Clone, Debug, PartialEq)]
pub struct ReceivedItem {
    /// Position in the received list.
    pub id: i64,
    pub name: String,
    pub from: String,
    pub network: NetworkItem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Received,
    Sent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: i64,
    pub kind: ActivityKind,
    pub item: String,
    pub other_player: String,
    /// Unix time in milliseconds.
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    pub status: ConnectionStatus,
    /// The address the user connected to.
    pub room: String,
    pub game: String,
    pub slot_name: String,
    pub slot: i64,
    pub team: i64,
    /// slot -> alias, for this team.
    pub players: BTreeMap<i64, String>,
    pub slot_games: BTreeMap<i64, String>,
    pub data: BTreeMap<String, GameData>,
    pub all_locations: BTreeSet<i64>,
    pub checked: BTreeSet<i64>,
    pub items: Vec<ReceivedItem>,
    /// Newest first, capped at 200.
    pub activity: Vec<Activity>,
    /// From Connected; the helper needs it to build its world. `Value::Null` until then.
    pub slot_data: Value,
    pub availability: Availability,
    /// Set when a ReceivedItems index leaves a gap.
    pub needs_sync: bool,
    /// True once a ReceivedItems list has arrived; later console items count as activity.
    pub(crate) items_loaded: bool,
    /// The server sends the item list right after Connected, and only if there are items.
    pub(crate) just_connected: bool,
    /// Keeps activity ids unique after the cap trims entries.
    pub(crate) next_activity_id: i64,
}

impl Default for SessionState {
    fn default() -> Self {
        SessionState {
            status: ConnectionStatus::Idle,
            room: String::new(),
            game: String::new(),
            slot_name: String::new(),
            slot: 0,
            team: 0,
            players: BTreeMap::new(),
            slot_games: BTreeMap::new(),
            data: BTreeMap::new(),
            all_locations: BTreeSet::new(),
            checked: BTreeSet::new(),
            items: Vec::new(),
            activity: Vec::new(),
            slot_data: Value::Null,
            availability: Availability::Off(String::new()),
            needs_sync: false,
            items_loaded: false,
            just_connected: false,
            next_activity_id: 0,
        }
    }
}

/// Keeps only the newest entries; activity is capped at this many.
const ACTIVITY_CAP: usize = 200;

impl SessionState {
    pub fn regions(&self) -> Vec<Region> {
        let mut id_to_name: BTreeMap<i64, String> = BTreeMap::new();
        if let Some(game) = self.data.get(&self.game) {
            for (name, id) in &game.location_name_to_id {
                id_to_name.entry(*id).or_insert_with(|| name.clone());
            }
        }
        let names: BTreeMap<i64, String> = self
            .all_locations
            .iter()
            .map(|id| {
                let name = id_to_name
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("Location {id}"));
                (*id, name)
            })
            .collect();
        build_regions(&names, &self.checked, &self.available())
    }

    pub fn available(&self) -> BTreeSet<i64> {
        match &self.availability {
            Availability::Ready(ids) => ids
                .iter()
                .filter(|id| self.all_locations.contains(id) && !self.checked.contains(id))
                .copied()
                .collect(),
            _ => BTreeSet::new(),
        }
    }

    pub fn done_count(&self) -> usize {
        self.all_locations.intersection(&self.checked).count()
    }

    pub fn total_count(&self) -> usize {
        self.all_locations.len()
    }

    pub fn finished(&self) -> bool {
        self.total_count() > 0 && self.done_count() == self.total_count()
    }
}

/// The reducer: applies one server packet to the session. Pure, so `now_ms` is passed in.
pub fn apply(packet: &ServerPacket, state: &mut SessionState, now_ms: i64) {
    if state.just_connected {
        state.just_connected = false;
        // No list followed Connected: the slot has no items yet.
        if !matches!(packet, ServerPacket::ReceivedItems { .. }) {
            state.items_loaded = true;
        }
    }
    match packet {
        ServerPacket::RoomInfo { .. } => {}

        ServerPacket::DataPackage { games } => {
            for (name, data) in games {
                state.data.insert(name.clone(), data.clone());
            }
        }

        ServerPacket::Connected {
            team,
            slot,
            players,
            missing,
            checked,
            slot_games,
            slot_data,
        } => {
            state.team = *team;
            state.slot = *slot;
            state.players = BTreeMap::new();
            for player in players.iter().filter(|p| p.team == *team) {
                state
                    .players
                    .entry(player.slot)
                    .or_insert_with(|| player.alias.clone());
            }
            state.slot_games = slot_games.clone();
            state.slot_data = slot_data.clone();
            state.game = slot_games.get(slot).cloned().unwrap_or_default();
            state.slot_name = state.players.get(slot).cloned().unwrap_or_default();
            state.checked = checked.iter().copied().collect();
            state.all_locations = missing.iter().chain(checked.iter()).copied().collect();
            state.status = ConnectionStatus::Connected;
            state.just_connected = true;
        }

        ServerPacket::RoomUpdate { checked } => {
            if let Some(ids) = checked {
                state.checked.extend(ids.iter().copied());
            }
        }

        ServerPacket::ReceivedItems { index, items } => {
            let old = state.items.len() as i64;
            if *index == 0 {
                state.items = Vec::new();
            }
            if *index != state.items.len() as i64 {
                state.needs_sync = true;
                return;
            }
            for item in items {
                let id = state.items.len() as i64;
                let name = item_name(item.item, Some(state.game.as_str()), &state.data);
                let from = state
                    .players
                    .get(&item.player)
                    .cloned()
                    .unwrap_or_else(|| "Server".to_string());
                state.items.push(ReceivedItem {
                    id,
                    name,
                    from,
                    network: *item,
                });
            }
            // Items with location < 0 come from the server console (/send, !getitem) and have no
            // ItemSend line.
            if state.items_loaded {
                for (offset, item) in items.iter().enumerate() {
                    let position = *index + offset as i64;
                    if item.location >= 0 || position < old {
                        continue;
                    }
                    let Some(stored) = state.items.get(position as usize) else {
                        continue;
                    };
                    let (name, from) = (stored.name.clone(), stored.from.clone());
                    record(state, ActivityKind::Received, name, from, now_ms);
                }
            }
            state.items_loaded = true;
        }

        ServerPacket::PrintJson {
            kind,
            receiving,
            item,
            ..
        } => {
            if kind.as_deref() != Some("ItemSend") {
                return;
            }
            let (Some(receiving), Some(item)) = (*receiving, *item) else {
                return;
            };
            let name = item_name(
                item.item,
                state.slot_games.get(&receiving).map(String::as_str),
                &state.data,
            );
            if receiving == state.slot {
                let from = state
                    .players
                    .get(&item.player)
                    .cloned()
                    .unwrap_or_else(|| "Server".to_string());
                record(state, ActivityKind::Received, name, from, now_ms);
            } else if item.player == state.slot {
                let to = state
                    .players
                    .get(&receiving)
                    .cloned()
                    .unwrap_or_else(|| "Server".to_string());
                record(state, ActivityKind::Sent, name, to, now_ms);
            }
        }

        ServerPacket::ConnectionRefused { errors } => {
            state.status = ConnectionStatus::Refused {
                message: refusal_message(errors),
            };
        }

        ServerPacket::Unknown { .. } => {}
    }
}

/// Plain words for a refusal; the first error decides the sentence.
pub fn refusal_message(errors: &[String]) -> String {
    match errors.first().map_or("", String::as_str) {
        "InvalidSlot" => "No player with that name is in this room.".to_string(),
        "InvalidPassword" => "That password isn't right.".to_string(),
        "IncompatibleVersion" => "This room needs a different Archipelago version.".to_string(),
        "InvalidGame" => "That player is in a different game.".to_string(),
        _ => format!("The room refused the connection ({}).", errors.join(", ")),
    }
}

fn item_name(id: i64, game: Option<&str>, data: &BTreeMap<String, GameData>) -> String {
    game.and_then(|g| data.get(g))
        .and_then(|gd| gd.item_name_to_id.iter().find(|(_, value)| **value == id))
        .map(|(name, _)| name.clone())
        .unwrap_or_else(|| format!("Item {id}"))
}

fn record(
    state: &mut SessionState,
    kind: ActivityKind,
    item: String,
    other_player: String,
    now_ms: i64,
) {
    let id = state.next_activity_id;
    state.next_activity_id += 1;
    state.activity.insert(
        0,
        Activity {
            id,
            kind,
            item,
            other_player,
            at_ms: now_ms,
        },
    );
    state.activity.truncate(ACTIVITY_CAP);
}

/// The tracker as the screens see it: `filter` is applied to the regions here.
pub fn session_view(state: &SessionState, filter: TrackerFilter) -> SessionView {
    let regions = crate::regions::filter(&state.regions(), filter)
        .into_iter()
        .map(|region| RegionView {
            done: region.done(),
            available: region.available(),
            total: region.total(),
            name: region.name,
            checks: region
                .checks
                .into_iter()
                .map(|c| CheckView {
                    id: c.id,
                    name: c.name,
                    done: c.done,
                    available: c.available,
                })
                .collect(),
        })
        .collect();
    let availability = match &state.availability {
        Availability::Off(note) => AvailabilityView::Off { note: note.clone() },
        Availability::Working => AvailabilityView::Working,
        Availability::Ready(_) => AvailabilityView::Ready,
    };
    SessionView {
        status: state.status.clone(),
        room: state.room.clone(),
        game: state.game.clone(),
        slot_name: state.slot_name.clone(),
        done_count: state.done_count(),
        total_count: state.total_count(),
        finished: state.finished(),
        availability,
        filter,
        regions,
        activity: state
            .activity
            .iter()
            .map(|a| ActivityView {
                id: a.id,
                kind: match a.kind {
                    ActivityKind::Received => crate::api::ActivityKind::Received,
                    ActivityKind::Sent => crate::api::ActivityKind::Sent,
                },
                item: a.item.clone(),
                other_player: a.other_player.clone(),
                at_ms: a.at_ms,
            })
            .collect(),
    }
}

/// The base state most session and tracker tests start from (the former Swift `makeBase()`).
#[cfg(test)]
pub(crate) fn make_base() -> SessionState {
    let mut state = SessionState::default();
    apply(
        &ServerPacket::DataPackage {
            games: BTreeMap::from([
                (
                    "Pokemon Emerald".to_string(),
                    GameData {
                        item_name_to_id: BTreeMap::from([("Rare Candy".to_string(), 5)]),
                        location_name_to_id: BTreeMap::from([
                            ("Route 102 - Item".to_string(), 10),
                            ("Route 102 - Hidden Item".to_string(), 11),
                            ("Petalburg City - Gym Leader".to_string(), 12),
                        ]),
                    },
                ),
                (
                    "Other".to_string(),
                    GameData {
                        item_name_to_id: BTreeMap::from([("Hookshot".to_string(), 5)]),
                        location_name_to_id: BTreeMap::from([("Chest".to_string(), 10)]),
                    },
                ),
            ]),
        },
        &mut state,
        0,
    );
    apply(
        &ServerPacket::Connected {
            team: 0,
            slot: 1,
            players: vec![
                crate::packets::NetworkPlayer {
                    team: 0,
                    slot: 1,
                    alias: "Bridge".to_string(),
                    name: "Bridge".to_string(),
                },
                crate::packets::NetworkPlayer {
                    team: 0,
                    slot: 2,
                    alias: "Mara".to_string(),
                    name: "Mara".to_string(),
                },
            ],
            missing: vec![11, 12],
            checked: vec![10],
            slot_games: BTreeMap::from([
                (1, "Pokemon Emerald".to_string()),
                (2, "Other".to_string()),
            ]),
            slot_data: Value::Null,
        },
        &mut state,
        0,
    );
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::NetworkItem;

    fn item(item: i64, location: i64, player: i64, flags: i64) -> NetworkItem {
        NetworkItem {
            item,
            location,
            player,
            flags,
        }
    }

    fn item_send(receiving: i64, network: NetworkItem) -> ServerPacket {
        ServerPacket::PrintJson {
            kind: Some("ItemSend".to_string()),
            data: vec![],
            receiving: Some(receiving),
            item: Some(network),
        }
    }

    #[test]
    fn connected_fills_counts_and_game() {
        let state = make_base();
        assert_eq!(state.game, "Pokemon Emerald");
        assert_eq!(state.slot_name, "Bridge");
        assert_eq!(state.status, ConnectionStatus::Connected);
        assert_eq!(state.total_count(), 3);
        assert_eq!(state.done_count(), 1);
        let names: Vec<String> = state.regions().into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["Petalburg City", "Route 102"]);
    }

    #[test]
    fn room_update_marks_checks_done() {
        let mut state = make_base();
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![11]),
            },
            &mut state,
            0,
        );
        assert_eq!(state.done_count(), 2);
    }

    #[test]
    fn items_replace_on_index_zero_and_append_otherwise() {
        let mut state = make_base();
        let a = item(5, 10, 1, 0);
        let b = item(5, 11, 2, 1);
        let c = item(5, 12, 1, 0);
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![a, b],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 2,
                items: vec![c],
            },
            &mut state,
            0,
        );
        assert_eq!(state.items.len(), 3);
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![a, b, c],
            },
            &mut state,
            0,
        );
        assert_eq!(state.items.len(), 3);
        let ids: Vec<i64> = state.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, [0, 1, 2]);
        assert!(!state.needs_sync);
    }

    #[test]
    fn item_index_gap_requests_sync_and_keeps_items() {
        let mut state = make_base();
        let a = item(5, 10, 1, 0);
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![a, a],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 5,
                items: vec![a],
            },
            &mut state,
            0,
        );
        assert_eq!(state.items.len(), 2);
        assert!(state.needs_sync);
    }

    #[test]
    fn received_item_name_uses_own_game() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, 10, 2, 1)],
            },
            &mut state,
            0,
        );
        assert_eq!(state.items[0].name, "Rare Candy");
        assert_eq!(state.items[0].from, "Mara");
    }

    #[test]
    fn item_send_becomes_received_or_sent_activity() {
        let mut state = make_base();
        // Received: sent to slot 1 by Mara; the name comes from slot 1's game.
        apply(&item_send(1, item(5, 10, 2, 0)), &mut state, 0);
        assert_eq!(state.activity.len(), 1);
        assert_eq!(state.activity[0].kind, ActivityKind::Received);
        assert_eq!(state.activity[0].other_player, "Mara");
        assert_eq!(state.activity[0].item, "Rare Candy");

        // Sent: slot 1 sends to Mara; the name comes from Mara's game.
        apply(&item_send(2, item(5, 11, 1, 0)), &mut state, 0);
        assert_eq!(state.activity.len(), 2);
        assert_eq!(state.activity[0].kind, ActivityKind::Sent);
        assert_eq!(state.activity[0].other_player, "Mara");
        assert_eq!(state.activity[0].item, "Hookshot");

        // Neither sender nor receiver is slot 1: no entry.
        apply(&item_send(2, item(5, 11, 2, 0)), &mut state, 0);
        assert_eq!(state.activity.len(), 2);

        // Own-world item: one received entry, from yourself.
        apply(&item_send(1, item(5, 10, 1, 0)), &mut state, 0);
        assert_eq!(state.activity.len(), 3);
        assert_eq!(state.activity[0].kind, ActivityKind::Received);
        assert_eq!(state.activity[0].other_player, "Bridge");
    }

    fn console() -> NetworkItem {
        item(5, -1, 0, 0)
    }

    fn found() -> NetworkItem {
        item(5, 10, 2, 0)
    }

    #[test]
    fn first_item_list_is_not_activity() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found(), console()],
            },
            &mut state,
            0,
        );
        assert!(state.activity.is_empty());
    }

    // A slot with no items gets no list after Connected, so the first /send is activity too.
    #[test]
    fn first_console_item_on_empty_slot_is_activity() {
        let mut state = make_base();
        apply(
            &ServerPacket::PrintJson {
                kind: Some("Join".to_string()),
                data: vec![],
                receiving: None,
                item: None,
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![console()],
            },
            &mut state,
            0,
        );
        let kinds: Vec<ActivityKind> = state.activity.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [ActivityKind::Received]);
    }

    #[test]
    fn console_item_after_load_is_received_from_server() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found()],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 1,
                items: vec![console()],
            },
            &mut state,
            0,
        );
        let kinds: Vec<ActivityKind> = state.activity.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [ActivityKind::Received]);
        assert_eq!(
            (
                state.activity[0].item.as_str(),
                state.activity[0].other_player.as_str()
            ),
            ("Rare Candy", "Server")
        );
    }

    #[test]
    fn reconnect_resend_adds_only_new_console_items() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found()],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 1,
                items: vec![console()],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found(), console(), console()],
            },
            &mut state,
            0,
        );
        assert_eq!(state.activity.len(), 2);
        assert_eq!(state.items.len(), 3);
    }

    #[test]
    fn found_items_come_only_from_item_send() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![],
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found()],
            },
            &mut state,
            0,
        );
        assert!(state.activity.is_empty());
    }

    #[test]
    fn item_cheat_printjson_is_ignored() {
        let mut state = make_base();
        apply(
            &ServerPacket::PrintJson {
                kind: Some("ItemCheat".to_string()),
                data: vec![],
                receiving: Some(1),
                item: Some(console()),
            },
            &mut state,
            0,
        );
        assert!(state.activity.is_empty());
    }

    #[test]
    fn room_info_does_not_rename_the_room() {
        let mut state = SessionState {
            room: "localhost:38281".to_string(),
            ..SessionState::default()
        };
        apply(
            &ServerPacket::RoomInfo {
                seed_name: "12345".to_string(),
                password_required: false,
                games: vec![],
            },
            &mut state,
            0,
        );
        assert_eq!(state.room, "localhost:38281");
    }

    #[test]
    fn activity_is_capped_at_two_hundred_with_unique_ids() {
        let mut state = make_base();
        for _ in 0..201 {
            apply(&item_send(1, item(5, 10, 2, 0)), &mut state, 0);
        }
        assert_eq!(state.activity.len(), 200);
        let mut ids: Vec<i64> = state.activity.iter().map(|a| a.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 200);
        assert_eq!(state.activity[0].id, 200);
    }

    #[test]
    fn refusal_is_plain_words() {
        let msg = |e: &str| refusal_message(&[e.to_string()]);
        assert_eq!(
            msg("InvalidSlot"),
            "No player with that name is in this room."
        );
        assert_eq!(msg("InvalidPassword"), "That password isn't right.");
        assert_eq!(
            msg("IncompatibleVersion"),
            "This room needs a different Archipelago version."
        );
        assert_eq!(msg("InvalidGame"), "That player is in a different game.");
        assert_eq!(msg("Mystery"), "The room refused the connection (Mystery).");

        let mut state = make_base();
        apply(
            &ServerPacket::ConnectionRefused {
                errors: vec!["InvalidSlot".to_string()],
            },
            &mut state,
            0,
        );
        assert_eq!(
            state.status,
            ConnectionStatus::Refused {
                message: "No player with that name is in this room.".to_string()
            }
        );
    }

    #[test]
    fn finished_when_everything_checked() {
        let mut state = make_base();
        assert!(!state.finished());
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![11, 12]),
            },
            &mut state,
            0,
        );
        assert_eq!(state.done_count(), 3);
        assert!(state.finished());
        assert!(!SessionState::default().finished());
    }

    #[test]
    fn session_view_maps_regions_filter_and_activity() {
        let mut state = make_base();
        apply(&item_send(1, item(5, 10, 2, 0)), &mut state, 42);

        let view = session_view(&state, TrackerFilter::All);
        assert_eq!(view.status, ConnectionStatus::Connected);
        assert_eq!(
            (view.game.as_str(), view.slot_name.as_str()),
            ("Pokemon Emerald", "Bridge")
        );
        assert_eq!(
            (view.done_count, view.total_count, view.finished),
            (1, 3, false)
        );
        assert_eq!(
            view.availability,
            AvailabilityView::Off {
                note: String::new()
            }
        );
        let names: Vec<&str> = view.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Petalburg City", "Route 102"]);
        assert_eq!(view.activity.len(), 1);
        assert_eq!(view.activity[0].kind, crate::api::ActivityKind::Received);
        assert_eq!(view.activity[0].item, "Rare Candy");
        assert_eq!(view.activity[0].other_player, "Mara");
        assert_eq!(view.activity[0].at_ms, 42);

        // Done only: the Route 102 region keeps its one done check, with its counts recomputed.
        let done = session_view(&state, TrackerFilter::Done);
        assert_eq!(done.filter, TrackerFilter::Done);
        assert_eq!(done.regions.len(), 1);
        assert_eq!(done.regions[0].name, "Route 102");
        assert_eq!((done.regions[0].done, done.regions[0].total), (1, 1));
        assert_eq!(done.regions[0].checks[0].id, 10);
    }
}
