//! Archipelago's network packets (Swift `Packets.swift`): the server packets Pallago reads and the
//! client packets it sends. Types FROZEN; the unit implements `decode_packets` and `encode_packets`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkItem {
    pub item: i64,
    pub location: i64,
    pub player: i64,
    pub flags: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPlayer {
    pub team: i64,
    pub slot: i64,
    pub alias: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePart {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: String,
    pub player: Option<i64>,
    pub flags: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameData {
    pub item_name_to_id: BTreeMap<String, i64>,
    pub location_name_to_id: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerPacket {
    RoomInfo {
        seed_name: String,
        password_required: bool,
        games: Vec<String>,
    },
    Connected {
        team: i64,
        slot: i64,
        players: Vec<NetworkPlayer>,
        missing: Vec<i64>,
        checked: Vec<i64>,
        /// slot_info[n].game, keyed by slot number.
        slot_games: BTreeMap<i64, String>,
        /// `Value::Null` when absent.
        slot_data: Value,
    },
    ConnectionRefused {
        errors: Vec<String>,
    },
    ReceivedItems {
        index: i64,
        items: Vec<NetworkItem>,
    },
    RoomUpdate {
        checked: Option<Vec<i64>>,
    },
    PrintJson {
        kind: Option<String>,
        data: Vec<MessagePart>,
        receiving: Option<i64>,
        item: Option<NetworkItem>,
    },
    DataPackage {
        games: BTreeMap<String, GameData>,
    },
    Unknown {
        cmd: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientPacket {
    GetDataPackage {
        games: Vec<String>,
    },
    /// Fills the fixed Tracker values (see `encode_packets`).
    Connect {
        name: String,
        password: Option<String>,
        uuid: String,
    },
    Sync,
}
