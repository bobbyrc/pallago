//! The session state and its pure reducer `apply` (Swift `Session.swift`). `SessionState` is
//! FROZEN; the unit implements everything else in this file.

use crate::api::ConnectionStatus;
use crate::helper::Availability;
use crate::packets::{GameData, NetworkItem};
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
