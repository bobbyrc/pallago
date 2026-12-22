//! The session state and its pure reducer `apply` (the former Swift `Session`). `SessionState` is
//! FROZEN; the unit implements everything else in this file.

use crate::api::ConnectionStatus;
use crate::api::{
    ActivityView, AvailabilityView, ChatMessageView, ChatPartKind, ChatPartView, CheckView,
    HintView, ItemGroupView, ItemKind, Moment, RegionView, SessionView, TrackerFilter,
};
use crate::helper::Availability;
use crate::packets::ServerPacket;
use crate::packets::{GameData, MessagePart, NetworkItem};
use crate::regions::{Region, build_regions};
use serde::Deserialize;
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
    // polish:
    pub item_kind: ItemKind,
}

/// One entry of the server's `_read_hints_<team>_<slot>` list, by id.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hint {
    pub receiving_player: i64,
    pub finding_player: i64,
    pub location: i64,
    pub item: i64,
    pub found: bool,
    #[serde(default)]
    pub entrance: String,
    // overlay:
    /// The item's flags (1 progression, 2 useful, 4 trap); None from servers that don't send them.
    #[serde(default)]
    pub item_flags: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    pub status: ConnectionStatus,
    /// The address the user connected to.
    pub room: String,
    /// The multiworld's own name, from RoomInfo: another game at the same address has another one.
    pub seed_name: String,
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
    /// The room's messages, oldest first, capped at `CHAT_CAP`. Names are resolved on arrival.
    pub chat: Vec<ChatMessageView>,
    pub(crate) next_chat_id: i64,
    /// This slot's hints, replaced whole by each `Retrieved` or `SetReply` of the hints key.
    pub hints: Vec<Hint>,
    // overlay:
    /// slot -> Archipelago's client status (30 is goal), from `_read_client_status_<team>_<slot>`.
    pub client_status: BTreeMap<i64, i64>,
    /// The stream overlay's statistics and item events for this session.
    pub overlay: crate::overlay::OverlayStats,
    // polish:
    /// Moments not yet sent; `App` drains them after each change.
    pub moments: Vec<crate::api::Moment>,
    // twitch:
    /// The prediction engine's feed, drained by `twitch_feed::take`.
    pub twitch_feed: Vec<crate::predictions::RoomEvent>,
    /// The packet before was a Connected that ended a drop, so a ReceivedItems now is a replay.
    pub(crate) twitch_replaying: bool,
}

impl Default for SessionState {
    fn default() -> Self {
        SessionState {
            status: ConnectionStatus::Idle,
            room: String::new(),
            seed_name: String::new(),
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
            chat: Vec::new(),
            next_chat_id: 0,
            hints: Vec::new(),
            client_status: BTreeMap::new(),
            overlay: crate::overlay::OverlayStats::default(),
            moments: Vec::new(),
            // twitch:
            twitch_feed: Vec::new(),
            twitch_replaying: false,
        }
    }
}

/// Keeps only the newest entries; activity is capped at this many.
const ACTIVITY_CAP: usize = 200;
/// The whole view is re-sent on every change, so chat stays as short as activity.
const CHAT_CAP: usize = 200;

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

    /// The data storage key holding this slot's hints.
    pub fn hints_key(&self) -> String {
        format!("_read_hints_{}_{}", self.team, self.slot)
    }

    /// Slot 0 is the server itself, as received items call it.
    pub(crate) fn player_name(&self, slot: i64) -> String {
        match self.players.get(&slot) {
            Some(name) => name.clone(),
            None if slot == 0 => "Server".to_string(),
            None => format!("Player {slot}"),
        }
    }
}

// twitch:
/// The reducer: applies one server packet to the session. Pure, so `now_ms` is passed in.
pub fn apply(packet: &ServerPacket, state: &mut SessionState, now_ms: i64) {
    // twitch: the prediction engine's own feed, from what this packet changed.
    let before = crate::twitch_feed::before(state);
    apply_packet(packet, state, now_ms);
    crate::twitch_feed::record(packet, &before, state);
}

/// The reducer: applies one server packet to the session. Pure, so `now_ms` is passed in.
fn apply_packet(packet: &ServerPacket, state: &mut SessionState, now_ms: i64) {
    if state.just_connected {
        state.just_connected = false;
        // No list followed Connected: the slot has no items yet.
        if !matches!(packet, ServerPacket::ReceivedItems { .. }) {
            state.items_loaded = true;
        }
    }
    match packet {
        ServerPacket::RoomInfo { seed_name, .. } => state.seed_name = seed_name.clone(),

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
            // The player's real name: the alias of one who set one is "Alias (Name)".
            state.slot_name = players
                .iter()
                .find(|p| p.team == *team && p.slot == *slot)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            state.checked = checked.iter().copied().collect();
            state.all_locations = missing.iter().chain(checked.iter()).copied().collect();
            state.status = ConnectionStatus::Connected;
            state.just_connected = true;
            crate::overlay::on_connected(state);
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
                    let kind = item_kind(stored.network.flags);
                    record(state, ActivityKind::Received, name, from, kind, now_ms);
                }
            }
            state.items_loaded = true;
        }

        ServerPacket::Retrieved { keys } => {
            if let Some(value) = keys.get(&state.hints_key()) {
                set_hints(state, value);
            }
            crate::overlay::on_retrieved(state, keys);
        }

        ServerPacket::SetReply { key, value } => {
            if *key == state.hints_key() {
                set_hints(state, value);
            }
            crate::overlay::on_set_reply(state, key, value);
        }

        ServerPacket::PrintJson {
            kind,
            data,
            receiving,
            item,
            slot,
            team,
            message,
        } => {
            let speaker = match (kind.as_deref(), slot, message) {
                // Same team only: `players` holds this team's names, and slot numbers repeat across teams.
                (Some("Chat"), Some(slot), Some(message))
                    if team.is_none_or(|t| t == state.team) && state.players.contains_key(slot) =>
                {
                    Some((*slot, message.as_str()))
                }
                _ => None,
            };
            add_chat(state, kind.as_deref().unwrap_or(""), data, speaker, now_ms);
            if kind.as_deref() != Some("ItemSend") {
                return;
            }
            let (Some(receiving), Some(item)) = (*receiving, *item) else {
                return;
            };
            crate::overlay::on_item_send(state, receiving, &item);
            let name = item_name(
                item.item,
                state.slot_games.get(&receiving).map(String::as_str),
                &state.data,
            );
            let kind = item_kind(item.flags);
            if receiving == state.slot {
                let from = state
                    .players
                    .get(&item.player)
                    .cloned()
                    .unwrap_or_else(|| "Server".to_string());
                record(state, ActivityKind::Received, name, from, kind, now_ms);
            } else if item.player == state.slot {
                let to = state
                    .players
                    .get(&receiving)
                    .cloned()
                    .unwrap_or_else(|| "Server".to_string());
                record(state, ActivityKind::Sent, name, to, kind, now_ms);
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

/// A value that isn't a hint list (null before any hint) leaves no hints; an entry that doesn't
/// read as a hint is skipped, so one odd entry can't hide the rest.
fn set_hints(state: &mut SessionState, value: &Value) {
    state.hints = value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| Hint::deserialize(entry).ok())
                .collect()
        })
        .unwrap_or_default();
}

/// Renders a PrintJSON to parts, with ids turned into names from the data package.
/// `speaker` is a player's chat line, shown as their name then the message so the name gets
/// their colour; otherwise the parts are rendered as sent.
fn add_chat(
    state: &mut SessionState,
    kind: &str,
    data: &[MessagePart],
    speaker: Option<(i64, &str)>,
    now_ms: i64,
) {
    let game_of = |part: &MessagePart| part.player.and_then(|p| state.slot_games.get(&p));
    let parts: Vec<ChatPartView> = if let Some((slot, message)) = speaker {
        vec![
            ChatPartView {
                text: state.player_name(slot),
                kind: ChatPartKind::Player,
            },
            ChatPartView {
                text: format!(": {message}"),
                kind: ChatPartKind::Text,
            },
        ]
    } else {
        data.iter()
            .map(|part| {
                let id = part.text.parse::<i64>().ok();
                let (text, kind) = match (part.kind.as_deref(), id) {
                    (Some("player_id"), Some(slot)) => {
                        (state.player_name(slot), ChatPartKind::Player)
                    }
                    (Some("item_id"), Some(id)) => (
                        item_name(id, game_of(part).map(String::as_str), &state.data),
                        ChatPartKind::Item,
                    ),
                    (Some("location_id"), Some(id)) => (
                        location_name(id, game_of(part).map(String::as_str), &state.data),
                        ChatPartKind::Location,
                    ),
                    (Some("player_name"), _) => (part.text.clone(), ChatPartKind::Player),
                    (Some("item_name"), _) => (part.text.clone(), ChatPartKind::Item),
                    (Some("location_name" | "entrance_name"), _) => {
                        (part.text.clone(), ChatPartKind::Location)
                    }
                    _ => (part.text.clone(), ChatPartKind::Text),
                };
                ChatPartView { text, kind }
            })
            .collect()
    };
    if parts.iter().all(|p| p.text.trim().is_empty()) {
        return;
    }
    let id = state.next_chat_id;
    state.next_chat_id += 1;
    state.chat.push(ChatMessageView {
        id,
        kind: kind.to_string(),
        parts,
        at_ms: now_ms,
    });
    if state.chat.len() > CHAT_CAP {
        let extra = state.chat.len() - CHAT_CAP;
        state.chat.drain(..extra);
    }
}

pub(crate) fn location_name(
    id: i64,
    game: Option<&str>,
    data: &BTreeMap<String, GameData>,
) -> String {
    game.and_then(|g| data.get(g))
        .and_then(|gd| {
            gd.location_name_to_id
                .iter()
                .find(|(_, value)| **value == id)
        })
        .map(|(name, _)| name.clone())
        .unwrap_or_else(|| format!("Location {id}"))
}

pub(crate) fn item_kind(flags: i64) -> ItemKind {
    if flags & 1 != 0 {
        ItemKind::Progression
    } else if flags & 2 != 0 {
        ItemKind::Useful
    } else if flags & 4 != 0 {
        ItemKind::Trap
    } else {
        ItemKind::Other
    }
}

fn hint_views(state: &SessionState) -> Vec<HintView> {
    let game = |slot: i64| state.slot_games.get(&slot).map(String::as_str);
    let mut hints: Vec<HintView> = state
        .hints
        .iter()
        .map(|h| HintView {
            item: item_name(h.item, game(h.receiving_player), &state.data),
            location: location_name(h.location, game(h.finding_player), &state.data),
            receiver: state.player_name(h.receiving_player),
            // The screen compares this with the slot's name to say "your world".
            finder: if h.finding_player == state.slot {
                state.slot_name.clone()
            } else {
                state.player_name(h.finding_player)
            },
            entrance: h.entrance.clone(),
            found: h.found,
            mine: h.receiving_player == state.slot,
        })
        .collect();
    hints.sort_by_key(|h| h.found);
    hints
}

fn item_groups(state: &SessionState) -> Vec<ItemGroupView> {
    let mut groups: Vec<ItemGroupView> = Vec::new();
    for item in &state.items {
        let kind = item_kind(item.network.flags);
        match groups
            .iter_mut()
            .find(|g| g.name == item.name && g.kind == kind)
        {
            Some(group) => {
                group.count += 1;
                if !group.senders.contains(&item.from) {
                    group.senders.push(item.from.clone());
                }
            }
            None => groups.push(ItemGroupView {
                name: item.name.clone(),
                kind,
                count: 1,
                senders: vec![item.from.clone()],
            }),
        }
    }
    let order = |k: ItemKind| match k {
        ItemKind::Progression => 0,
        ItemKind::Useful => 1,
        ItemKind::Other => 2,
        ItemKind::Trap => 3,
    };
    groups.sort_by(|a, b| order(a.kind).cmp(&order(b.kind)).then(a.name.cmp(&b.name)));
    groups
}

pub(crate) fn item_name(id: i64, game: Option<&str>, data: &BTreeMap<String, GameData>) -> String {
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
    item_kind: ItemKind,
    now_ms: i64,
) {
    let id = state.next_activity_id;
    state.next_activity_id += 1;
    // polish: a key item we receive live is a moment for the screens.
    if kind == ActivityKind::Received && item_kind == ItemKind::Progression {
        state.moments.push(Moment::KeyItem {
            item: item.clone(),
            from: other_player.clone(),
            item_kind,
        });
    }
    state.activity.insert(
        0,
        Activity {
            id,
            kind,
            item,
            other_player,
            at_ms: now_ms,
            item_kind,
        },
    );
    state.activity.truncate(ACTIVITY_CAP);
}

/// The tracker as the screens see it: `filter` is applied to the regions here.
pub fn session_view(state: &SessionState, filter: TrackerFilter) -> SessionView {
    // Unfound hinted checks in this world, labelled with whose item sits there.
    let game = |slot: i64| state.slot_games.get(&slot).map(String::as_str);
    let hinted: BTreeMap<i64, String> = state
        .hints
        .iter()
        .filter(|h| h.finding_player == state.slot && !h.found)
        .map(|h| {
            let item = item_name(h.item, game(h.receiving_player), &state.data);
            let owner = if h.receiving_player == state.slot {
                "your".to_string()
            } else {
                format!("{}'s", state.player_name(h.receiving_player))
            };
            (h.location, format!("{owner} {item}"))
        })
        .collect();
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
                    hint: hinted.get(&c.id).cloned(),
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
                item_kind: a.item_kind,
            })
            .collect(),
        chat: state.chat.clone(),
        hints: hint_views(state),
        items: item_groups(state),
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

    /// The slot's name is the player's own, never "Alias (Name)"; a hint in their world still
    /// names them by it, which is how the screen says "your world".
    #[test]
    fn an_alias_does_not_change_the_slot_name() {
        let mut state = make_base();
        apply(
            &ServerPacket::Connected {
                team: 0,
                slot: 1,
                players: vec![crate::packets::NetworkPlayer {
                    team: 0,
                    slot: 1,
                    alias: "Cool (Bridge)".to_string(),
                    name: "Bridge".to_string(),
                }],
                missing: vec![11, 12],
                checked: vec![10],
                slot_games: state.slot_games.clone(),
                slot_data: Value::Null,
            },
            &mut state,
            0,
        );
        assert_eq!(state.slot_name, "Bridge");
        assert_eq!(state.player_name(1), "Cool (Bridge)");
        state.hints = vec![Hint {
            receiving_player: 2,
            finding_player: 1,
            location: 11,
            item: 5,
            found: false,
            entrance: String::new(),
            item_flags: None,
        }];
        assert_eq!(
            session_view(&state, TrackerFilter::All).hints[0].finder,
            "Bridge"
        );
    }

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
            slot: None,
            team: None,
            message: None,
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

    #[test]
    fn live_progression_item_from_another_player_is_one_moment() {
        let mut state = make_base();
        apply(&item_send(1, item(5, 10, 2, 1)), &mut state, 0);
        assert_eq!(
            state.moments,
            [Moment::KeyItem {
                item: "Rare Candy".into(),
                from: "Mara".into(),
                item_kind: ItemKind::Progression,
            }]
        );

        // A useful item and an item we sent make no moment; every entry keeps its class.
        apply(&item_send(1, item(5, 10, 2, 2)), &mut state, 0);
        apply(&item_send(2, item(5, 11, 1, 1)), &mut state, 0);
        assert_eq!(state.moments.len(), 1);
        let kinds: Vec<ItemKind> = state.activity.iter().map(|a| a.item_kind).collect();
        assert_eq!(
            kinds,
            [
                ItemKind::Progression,
                ItemKind::Useful,
                ItemKind::Progression
            ]
        );
    }

    // The server re-sends the whole list after a reconnect; only new console items are news.
    #[test]
    fn re_sent_items_after_a_reconnect_make_no_moment() {
        let mut state = make_base();
        let key = item(5, -2, 0, 1);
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
                items: vec![key],
            },
            &mut state,
            0,
        );
        assert_eq!(state.moments.len(), 1);
        state.moments.clear();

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
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![found(), key],
            },
            &mut state,
            0,
        );
        assert!(state.moments.is_empty());

        apply(
            &ServerPacket::ReceivedItems {
                index: 2,
                items: vec![item(5, -2, 0, 1)],
            },
            &mut state,
            0,
        );
        assert_eq!(state.moments.len(), 1);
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
                slot: None,
                team: None,
                message: None,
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
                slot: None,
                team: None,
                message: None,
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

    // chat:

    fn part(kind: Option<&str>, text: &str, player: Option<i64>) -> MessagePart {
        MessagePart {
            kind: kind.map(str::to_string),
            text: text.to_string(),
            player,
            flags: None,
        }
    }

    fn texts(message: &ChatMessageView) -> Vec<(String, ChatPartKind)> {
        message
            .parts
            .iter()
            .map(|p| (p.text.clone(), p.kind))
            .collect()
    }

    fn hints_value(found: bool) -> Value {
        serde_json::json!([
            {"receiving_player": 1, "finding_player": 2, "location": 10, "item": 5,
             "found": found, "entrance": "", "item_flags": 1, "status": 0, "class": "Hint"},
            {"receiving_player": 2, "finding_player": 1, "location": 11, "item": 5,
             "found": false, "entrance": "Cave", "item_flags": 1, "status": 0, "class": "Hint"},
        ])
    }

    #[test]
    fn print_json_becomes_chat_with_names_resolved() {
        let mut state = make_base();
        let packet = ServerPacket::PrintJson {
            kind: Some("ItemSend".into()),
            data: vec![
                part(Some("player_id"), "2", None),
                part(None, " sent ", None),
                part(Some("item_id"), "5", Some(1)),
                part(Some("text"), " to ", None),
                part(Some("player_id"), "1", None),
                part(None, " (", None),
                part(Some("location_id"), "10", Some(2)),
                part(None, ")", None),
            ],
            receiving: Some(1),
            item: Some(item(5, 10, 2, 1)),
            slot: None,
            team: None,
            message: None,
        };
        apply(&packet, &mut state, 42);
        let message = &session_view(&state, TrackerFilter::All).chat[0];
        assert_eq!(message.kind, "ItemSend");
        assert_eq!(message.at_ms, 42);
        assert_eq!(
            texts(message),
            vec![
                ("Mara".into(), ChatPartKind::Player),
                (" sent ".into(), ChatPartKind::Text),
                ("Rare Candy".into(), ChatPartKind::Item),
                (" to ".into(), ChatPartKind::Text),
                ("Bridge".into(), ChatPartKind::Player),
                (" (".into(), ChatPartKind::Text),
                ("Chest".into(), ChatPartKind::Location),
                (")".into(), ChatPartKind::Text),
            ]
        );
        // The ItemSend still feeds Activity.
        assert_eq!(state.activity.len(), 1);
    }

    #[test]
    fn chat_lines_keep_their_text_and_empty_ones_are_dropped() {
        let mut state = make_base();
        let chat = |text: &str| ServerPacket::PrintJson {
            kind: Some("Chat".into()),
            data: vec![part(None, text, None)],
            receiving: None,
            item: None,
            slot: None,
            team: None,
            message: None,
        };
        apply(&chat("Mara: hello"), &mut state, 0);
        apply(&chat("  "), &mut state, 0);
        assert_eq!(state.chat.len(), 1);
        assert_eq!(
            texts(&state.chat[0]),
            vec![("Mara: hello".into(), ChatPartKind::Text)]
        );
        assert!(state.activity.is_empty());
    }

    #[test]
    fn a_players_chat_line_names_them_as_a_player_part() {
        let mut state = make_base();
        let said = |slot: Option<i64>, team: Option<i64>| ServerPacket::PrintJson {
            kind: Some("Chat".into()),
            data: vec![part(None, "Mara: anyone seen my Hookshot?", None)],
            receiving: None,
            item: None,
            slot,
            team,
            message: Some("anyone seen my Hookshot?".into()),
        };
        apply(&said(Some(2), Some(0)), &mut state, 0);
        // No slot, or a player on another team: the line as sent.
        apply(&said(None, None), &mut state, 0);
        apply(&said(Some(2), Some(1)), &mut state, 0);
        assert_eq!(
            texts(&state.chat[0]),
            vec![
                ("Mara".into(), ChatPartKind::Player),
                (": anyone seen my Hookshot?".into(), ChatPartKind::Text),
            ]
        );
        for line in &state.chat[1..] {
            assert_eq!(
                texts(line),
                vec![("Mara: anyone seen my Hookshot?".into(), ChatPartKind::Text)]
            );
        }
    }

    #[test]
    fn chat_keeps_the_newest_two_hundred_with_unique_ids() {
        let mut state = make_base();
        for n in 0..205 {
            apply(
                &ServerPacket::PrintJson {
                    kind: None,
                    data: vec![part(None, &format!("line {n}"), None)],
                    receiving: None,
                    item: None,
                    slot: None,
                    team: None,
                    message: None,
                },
                &mut state,
                0,
            );
        }
        assert_eq!(state.chat.len(), CHAT_CAP);
        assert_eq!(state.chat[0].parts[0].text, "line 5");
        assert_eq!(state.chat.last().unwrap().id, 204);
    }

    #[test]
    fn retrieved_hints_fill_both_groups_and_the_tracker_pill() {
        let mut state = make_base();
        let key = state.hints_key();
        assert_eq!(key, "_read_hints_0_1");
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([(key, hints_value(false))]),
            },
            &mut state,
            0,
        );
        let view = session_view(&state, TrackerFilter::All);
        assert_eq!(
            view.hints,
            vec![
                HintView {
                    item: "Rare Candy".into(),
                    location: "Chest".into(),
                    receiver: "Bridge".into(),
                    finder: "Mara".into(),
                    entrance: "".into(),
                    found: false,
                    mine: true,
                },
                HintView {
                    item: "Hookshot".into(),
                    location: "Route 102 - Hidden Item".into(),
                    receiver: "Mara".into(),
                    finder: "Bridge".into(),
                    entrance: "Cave".into(),
                    found: false,
                    mine: false,
                },
            ]
        );
        let pills: Vec<(String, Option<String>)> = view
            .regions
            .iter()
            .flat_map(|r| r.checks.iter())
            .map(|c| (c.name.clone(), c.hint.clone()))
            .filter(|(_, h)| h.is_some())
            .collect();
        assert_eq!(
            pills,
            vec![(
                "Hidden Item".to_string(),
                Some("Mara's Hookshot".to_string())
            )]
        );
    }

    #[test]
    fn set_reply_replaces_hints_and_found_ones_sort_last() {
        let mut state = make_base();
        let key = state.hints_key();
        apply(
            &ServerPacket::SetReply {
                key: key.clone(),
                value: hints_value(false),
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::SetReply {
                key,
                value: hints_value(true),
            },
            &mut state,
            0,
        );
        let hints = session_view(&state, TrackerFilter::All).hints;
        assert_eq!(hints.len(), 2);
        assert_eq!(
            (hints[0].item.as_str(), hints[0].found),
            ("Hookshot", false)
        );
        assert_eq!(
            (hints[1].item.as_str(), hints[1].found),
            ("Rare Candy", true)
        );
    }

    #[test]
    fn a_bad_hint_entry_is_skipped_and_slot_zero_is_the_server() {
        let mut state = make_base();
        let mut value = hints_value(false);
        value
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"found": "maybe"}));
        value[0]["finding_player"] = serde_json::json!(0);
        apply(
            &ServerPacket::SetReply {
                key: state.hints_key(),
                value,
            },
            &mut state,
            0,
        );
        let hints = session_view(&state, TrackerFilter::All).hints;
        assert_eq!(hints.len(), 2);
        assert_eq!(hints[0].finder, "Server");
    }

    #[test]
    fn other_keys_and_null_values_do_not_add_hints() {
        let mut state = make_base();
        apply(
            &ServerPacket::SetReply {
                key: "_read_hints_0_2".into(),
                value: hints_value(false),
            },
            &mut state,
            0,
        );
        assert!(state.hints.is_empty());
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([(state.hints_key(), Value::Null)]),
            },
            &mut state,
            0,
        );
        assert!(state.hints.is_empty());
    }

    #[test]
    fn items_group_by_name_and_kind_with_senders() {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![
                    item(5, 10, 2, 0),
                    item(5, 11, 1, 0),
                    item(5, 12, 2, 0),
                    item(9, 13, 2, 1),
                ],
            },
            &mut state,
            0,
        );
        let items = session_view(&state, TrackerFilter::All).items;
        assert_eq!(
            items,
            vec![
                ItemGroupView {
                    name: "Item 9".into(),
                    kind: ItemKind::Progression,
                    count: 1,
                    senders: vec!["Mara".into()],
                },
                ItemGroupView {
                    name: "Rare Candy".into(),
                    kind: ItemKind::Other,
                    count: 3,
                    senders: vec!["Mara".into(), "Bridge".into()],
                },
            ]
        );
    }

    #[test]
    fn reconnect_resending_the_items_does_not_double_the_counts() {
        let mut state = make_base();
        let list = vec![item(5, 10, 2, 0), item(5, 11, 2, 0)];
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: list.clone(),
            },
            &mut state,
            0,
        );
        // A reconnect: Connected again, then the whole list from index 0, then the hints again.
        let players = state
            .players
            .iter()
            .map(|(slot, alias)| crate::packets::NetworkPlayer {
                team: 0,
                slot: *slot,
                alias: alias.clone(),
                name: alias.clone(),
            })
            .collect();
        apply(
            &ServerPacket::Connected {
                team: 0,
                slot: 1,
                players,
                missing: vec![11, 12],
                checked: vec![10],
                slot_games: state.slot_games.clone(),
                slot_data: Value::Null,
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: list,
            },
            &mut state,
            0,
        );
        apply(
            &ServerPacket::Retrieved {
                keys: BTreeMap::from([(state.hints_key(), hints_value(false))]),
            },
            &mut state,
            0,
        );
        let view = session_view(&state, TrackerFilter::All);
        assert_eq!(view.items.len(), 1);
        assert_eq!(view.items[0].count, 2);
        assert_eq!(view.items[0].senders, vec!["Mara".to_string()]);
        assert_eq!(view.hints.len(), 2);
    }
}
