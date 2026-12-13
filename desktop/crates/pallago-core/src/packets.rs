//! Archipelago's network packets (the former Swift `Packets`): the server packets Pallago reads and the
//! client packets it sends. Types FROZEN; the unit implements `decode_packets` and `encode_packets`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
        /// Type Chat: who spoke (slot and team) and what they said, without the "Name: " prefix.
        slot: Option<i64>,
        team: Option<i64>,
        message: Option<String>,
    },
    DataPackage {
        games: BTreeMap<String, GameData>,
    },
    /// The reply to `Get`: each asked key with its value (`Value::Null` when unset).
    Retrieved {
        keys: BTreeMap<String, Value>,
    },
    /// A key named in `SetNotify` changed.
    SetReply {
        key: String,
        value: Value,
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
    Get {
        keys: Vec<String>,
    },
    SetNotify {
        keys: Vec<String>,
    },
    Say {
        text: String,
    },
}

/// Decodes one frame: a JSON array of packet objects. Each object is read by its "cmd" first,
/// then only that command's fields are decoded. Unknown commands and extra fields are ignored.
pub fn decode_packets(text: &str) -> Result<Vec<ServerPacket>, serde_json::Error> {
    let frames: Vec<Value> = serde_json::from_str(text)?;
    frames.iter().map(decode_packet).collect()
}

#[derive(Deserialize)]
struct Head {
    cmd: String,
}

#[derive(Deserialize)]
struct RoomInfoWire {
    seed_name: String,
    password: bool,
    games: Vec<String>,
}

#[derive(Deserialize)]
struct ConnectedWire {
    team: i64,
    slot: i64,
    players: Vec<NetworkPlayer>,
    missing_locations: Vec<i64>,
    checked_locations: Vec<i64>,
    slot_info: BTreeMap<String, SlotInfoWire>,
    #[serde(default)]
    slot_data: Value,
}

#[derive(Deserialize)]
struct SlotInfoWire {
    game: String,
}

#[derive(Deserialize)]
struct ConnectionRefusedWire {
    errors: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ReceivedItemsWire {
    index: i64,
    items: Vec<NetworkItem>,
}

#[derive(Deserialize)]
struct RoomUpdateWire {
    checked_locations: Option<Vec<i64>>,
}

#[derive(Deserialize)]
struct PrintJsonWire {
    #[serde(rename = "type")]
    kind: Option<String>,
    data: Vec<MessagePart>,
    receiving: Option<i64>,
    item: Option<NetworkItem>,
    slot: Option<i64>,
    team: Option<i64>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct DataPackageWire {
    data: DataPayloadWire,
}

#[derive(Deserialize)]
struct DataPayloadWire {
    games: BTreeMap<String, GameData>,
}

#[derive(Deserialize)]
struct RetrievedWire {
    keys: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct SetReplyWire {
    key: String,
    #[serde(default)]
    value: Value,
}

fn decode_packet(frame: &Value) -> Result<ServerPacket, serde_json::Error> {
    let Head { cmd } = Head::deserialize(frame)?;
    let packet = match cmd.as_str() {
        "RoomInfo" => {
            let m = RoomInfoWire::deserialize(frame)?;
            ServerPacket::RoomInfo {
                seed_name: m.seed_name,
                password_required: m.password,
                games: m.games,
            }
        }
        "Connected" => {
            let m = ConnectedWire::deserialize(frame)?;
            // Keys that are not slot numbers are skipped; a repeated number keeps its first game.
            let mut slot_games = BTreeMap::new();
            for (key, info) in m.slot_info {
                if let Ok(slot) = key.parse::<i64>() {
                    slot_games.entry(slot).or_insert(info.game);
                }
            }
            ServerPacket::Connected {
                team: m.team,
                slot: m.slot,
                players: m.players,
                missing: m.missing_locations,
                checked: m.checked_locations,
                slot_games,
                slot_data: m.slot_data,
            }
        }
        "ConnectionRefused" => ServerPacket::ConnectionRefused {
            errors: ConnectionRefusedWire::deserialize(frame)?
                .errors
                .unwrap_or_default(),
        },
        "ReceivedItems" => {
            let m = ReceivedItemsWire::deserialize(frame)?;
            ServerPacket::ReceivedItems {
                index: m.index,
                items: m.items,
            }
        }
        "RoomUpdate" => ServerPacket::RoomUpdate {
            checked: RoomUpdateWire::deserialize(frame)?.checked_locations,
        },
        "PrintJSON" => {
            let m = PrintJsonWire::deserialize(frame)?;
            ServerPacket::PrintJson {
                kind: m.kind,
                data: m.data,
                receiving: m.receiving,
                item: m.item,
                slot: m.slot,
                team: m.team,
                message: m.message,
            }
        }
        "DataPackage" => ServerPacket::DataPackage {
            games: DataPackageWire::deserialize(frame)?.data.games,
        },
        "Retrieved" => ServerPacket::Retrieved {
            keys: RetrievedWire::deserialize(frame)?.keys,
        },
        "SetReply" => {
            let m = SetReplyWire::deserialize(frame)?;
            ServerPacket::SetReply {
                key: m.key,
                value: m.value,
            }
        }
        _ => ServerPacket::Unknown { cmd: cmd.clone() },
    };
    Ok(packet)
}

/// A compact JSON array. Connect always carries the fixed Tracker values.
pub fn encode_packets(packets: &[ClientPacket]) -> String {
    let objects: Vec<Value> = packets
        .iter()
        .map(|packet| match packet {
            ClientPacket::GetDataPackage { games } => {
                json!({"cmd": "GetDataPackage", "games": games})
            }
            ClientPacket::Connect {
                name,
                password,
                uuid,
            } => json!({
                "cmd": "Connect",
                "game": "",
                "name": name,
                "password": password,
                "uuid": uuid,
                "tags": ["Tracker"],
                "items_handling": 7,
                "slot_data": true,
                "version": {"major": 0, "minor": 6, "build": 9, "class": "Version"},
            }),
            ClientPacket::Sync => json!({"cmd": "Sync"}),
            ClientPacket::Get { keys } => json!({"cmd": "Get", "keys": keys}),
            ClientPacket::SetNotify { keys } => json!({"cmd": "SetNotify", "keys": keys}),
            ClientPacket::Say { text } => json!({"cmd": "Say", "text": text}),
        })
        .collect();
    Value::Array(objects).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_connected() {
        let json = r#"[{"cmd":"Connected","team":0,"slot":1,"players":[{"team":0,"slot":1,"alias":"Bridge","name":"Bridge"}],"missing_locations":[11,12],"checked_locations":[10],"slot_data":{"x":1},"slot_info":{"1":{"name":"Bridge","game":"Pokemon Emerald","type":1,"group_members":[]}},"hint_points":0}]"#;
        assert_eq!(
            decode_packets(json).unwrap(),
            vec![ServerPacket::Connected {
                team: 0,
                slot: 1,
                players: vec![NetworkPlayer {
                    team: 0,
                    slot: 1,
                    alias: "Bridge".into(),
                    name: "Bridge".into(),
                }],
                missing: vec![11, 12],
                checked: vec![10],
                slot_games: BTreeMap::from([(1, "Pokemon Emerald".to_string())]),
                slot_data: json!({"x": 1}),
            }]
        );
    }

    #[test]
    fn decodes_several_packets_in_one_frame() {
        let json = r#"[{"cmd":"ReceivedItems","index":0,"items":[{"item":5,"location":10,"player":1,"flags":1,"class":"NetworkItem"}]},{"cmd":"RoomUpdate","checked_locations":[11]}]"#;
        assert_eq!(
            decode_packets(json).unwrap(),
            vec![
                ServerPacket::ReceivedItems {
                    index: 0,
                    items: vec![NetworkItem {
                        item: 5,
                        location: 10,
                        player: 1,
                        flags: 1
                    }],
                },
                ServerPacket::RoomUpdate {
                    checked: Some(vec![11])
                },
            ]
        );
    }

    #[test]
    fn unknown_command_and_extra_fields_do_not_throw() {
        assert_eq!(
            decode_packets(r#"[{"cmd":"FromTheFuture","x":[1,{"y":2}]},{"cmd":"RoomUpdate","players":[],"brand_new":true}]"#).unwrap(),
            vec![
                ServerPacket::Unknown { cmd: "FromTheFuture".into() },
                ServerPacket::RoomUpdate { checked: None },
            ]
        );
    }

    #[test]
    fn decodes_item_send_print_json() {
        let json = r#"[{"cmd":"PrintJSON","type":"ItemSend","receiving":1,"item":{"item":5,"location":10,"player":2,"flags":1},"data":[{"type":"player_id","text":"2"},{"text":" sent "}]}]"#;
        assert_eq!(
            decode_packets(json).unwrap(),
            vec![ServerPacket::PrintJson {
                kind: Some("ItemSend".into()),
                data: vec![
                    MessagePart {
                        kind: Some("player_id".into()),
                        text: "2".into(),
                        player: None,
                        flags: None
                    },
                    MessagePart {
                        kind: None,
                        text: " sent ".into(),
                        player: None,
                        flags: None
                    },
                ],
                receiving: Some(1),
                item: Some(NetworkItem {
                    item: 5,
                    location: 10,
                    player: 2,
                    flags: 1
                }),
                slot: None,
                team: None,
                message: None,
            }]
        );
    }

    #[test]
    fn decodes_chat_speaker_fields() {
        let json = r#"[{"cmd":"PrintJSON","type":"Chat","team":0,"slot":2,"message":"hi","data":[{"text":"Mara: hi"}]}]"#;
        let ServerPacket::PrintJson {
            slot,
            team,
            message,
            ..
        } = &decode_packets(json).unwrap()[0]
        else {
            panic!("not PrintJSON");
        };
        assert_eq!(
            (*slot, *team, message.as_deref()),
            (Some(2), Some(0), Some("hi"))
        );
    }

    #[test]
    fn encodes_connect_with_fixed_tracker_values() {
        let text = encode_packets(&[ClientPacket::Connect {
            name: "Bridge".into(),
            password: None,
            uuid: "u".into(),
        }]);
        let obj: Value = serde_json::from_str(&text).unwrap();
        let first = &obj[0];
        assert_eq!(first["cmd"], "Connect");
        assert_eq!(first["game"], "");
        assert_eq!(first["tags"], json!(["Tracker"]));
        assert_eq!(first["items_handling"], 7);
        assert_eq!(first["slot_data"], true);
        assert_eq!(first["version"]["class"], "Version");
        assert!(first["password"].is_null());
    }

    #[test]
    fn json_value_keeps_integers_and_nesting() {
        let v: Value =
            serde_json::from_str(r#"{"a":3,"b":1.5,"c":[true,null,"s"],"d":{"HM02 Fly":0}}"#)
                .unwrap();
        assert_eq!(
            v,
            json!({"a": 3, "b": 1.5, "c": [true, null, "s"], "d": {"HM02 Fly": 0}})
        );
        assert_eq!(Value::from(3).to_string(), "3");
    }

    #[test]
    fn decodes_retrieved_and_set_reply() {
        let json = r#"[{"cmd":"Retrieved","keys":{"_read_hints_0_1":[{"found":false}]}},{"cmd":"SetReply","key":"_read_hints_0_1","value":[],"original_value":[{"found":false}],"slot":1}]"#;
        assert_eq!(
            decode_packets(json).unwrap(),
            vec![
                ServerPacket::Retrieved {
                    keys: BTreeMap::from([(
                        "_read_hints_0_1".to_string(),
                        json!([{"found": false}])
                    )]),
                },
                ServerPacket::SetReply {
                    key: "_read_hints_0_1".into(),
                    value: json!([]),
                },
            ]
        );
    }

    #[test]
    fn encodes_get_set_notify_and_say() {
        let text = encode_packets(&[
            ClientPacket::Get {
                keys: vec!["k".into()],
            },
            ClientPacket::SetNotify {
                keys: vec!["k".into()],
            },
            ClientPacket::Say {
                text: "!hint".into(),
            },
        ]);
        let obj: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            obj,
            json!([
                {"cmd": "Get", "keys": ["k"]},
                {"cmd": "SetNotify", "keys": ["k"]},
                {"cmd": "Say", "text": "!hint"},
            ])
        );
    }
}
