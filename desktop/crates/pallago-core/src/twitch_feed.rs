//! twitch: the prediction engine's own feed from the session reducer. `session::apply` calls
//! `before` and `record` around every packet; the app drains the events with `take`. It does not
//! touch the overlay's outbox.

use crate::api::ConnectionStatus;
use crate::packets::ServerPacket;
use crate::predictions::RoomEvent;
use crate::session::{SessionState, item_kind};

/// Events nobody has taken yet are dropped past this many, oldest first.
pub(crate) const FEED_CAP: usize = 200;

/// What `record` compares against: the parts of the state before the packet.
pub(crate) struct Before {
    pub status: ConnectionStatus,
    pub checked: usize,
    pub items: usize,
    pub items_loaded: bool,
}

pub(crate) fn before(state: &SessionState) -> Before {
    Before {
        status: state.status.clone(),
        checked: state.checked.len(),
        items: state.items.len(),
        items_loaded: state.items_loaded,
    }
}

/// Appends the events this packet caused to `state.twitch_feed`.
pub(crate) fn record(packet: &ServerPacket, before: &Before, state: &mut SessionState) {
    let new_checks = state.checked.len().saturating_sub(before.checked);
    match packet {
        // Back after a drop: the replayed list follows, so keep the flag until it lands.
        ServerPacket::Connected { .. } if before.status == ConnectionStatus::Reconnecting => {
            if new_checks > 0 {
                state.twitch_feed.push(RoomEvent::Checked {
                    count: new_checks,
                    replayed: true,
                });
            }
            state.twitch_replaying = true;
            return;
        }
        ServerPacket::RoomUpdate { .. } => {
            if new_checks > 0 {
                state.twitch_feed.push(RoomEvent::Checked {
                    count: new_checks,
                    replayed: false,
                });
            }
        }
        ServerPacket::ReceivedItems { .. } => {
            // The first list after connecting is history, not news.
            if before.items_loaded {
                let replayed = state.twitch_replaying;
                for position in before.items..state.items.len() {
                    let item = state.items[position].network;
                    // Server console items (/send, !getitem) have location -1.
                    if item.location < 0 {
                        continue;
                    }
                    state.twitch_feed.push(RoomEvent::Received {
                        kind: item_kind(item.flags),
                        sender: item.player,
                        replayed,
                    });
                }
            }
        }
        ServerPacket::PrintJson {
            kind,
            receiving: Some(_),
            item: Some(item),
            ..
        } if kind.as_deref() == Some("ItemSend") && item.player == state.slot => {
            state.twitch_feed.push(RoomEvent::LocationItem {
                kind: item_kind(item.flags),
            });
        }
        ServerPacket::PrintJson {
            kind: Some(kind), ..
        } if matches!(kind.as_str(), "Release" | "Collect" | "Goal") => {
            state.twitch_feed.push(RoomEvent::Burst);
        }
        _ => {}
    }
    state.twitch_replaying = false;
    if state.twitch_feed.len() > FEED_CAP {
        let excess = state.twitch_feed.len() - FEED_CAP;
        state.twitch_feed.drain(..excess);
    }
}

/// The events since the last call, oldest first.
pub fn take(state: &mut SessionState) -> Vec<RoomEvent> {
    std::mem::take(&mut state.twitch_feed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ItemKind;
    use crate::packets::{NetworkItem, NetworkPlayer};
    use crate::session::{apply, make_base};
    use std::collections::BTreeMap;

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

    fn print(kind: &str) -> ServerPacket {
        ServerPacket::PrintJson {
            kind: Some(kind.to_string()),
            data: vec![],
            receiving: None,
            item: None,
            slot: None,
            team: None,
            message: None,
        }
    }

    /// A reconnect: the same slot and players as `make_base`, with these checks.
    fn reconnect(checked: Vec<i64>) -> ServerPacket {
        ServerPacket::Connected {
            team: 0,
            slot: 1,
            players: vec![
                NetworkPlayer {
                    team: 0,
                    slot: 1,
                    alias: "Bridge".to_string(),
                    name: "Bridge".to_string(),
                },
                NetworkPlayer {
                    team: 0,
                    slot: 2,
                    alias: "Mara".to_string(),
                    name: "Mara".to_string(),
                },
            ],
            missing: vec![],
            checked,
            slot_games: BTreeMap::from([
                (1, "Pokemon Emerald".to_string()),
                (2, "Other".to_string()),
            ]),
            slot_data: serde_json::Value::Null,
        }
    }

    /// `make_base` plus the server's history list, so later lists count as news.
    fn loaded() -> SessionState {
        let mut state = make_base();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![],
            },
            &mut state,
            0,
        );
        take(&mut state);
        state
    }

    #[test]
    fn live_room_update_counts_only_new_checks() {
        let mut state = loaded();
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![11, 12]),
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [RoomEvent::Checked {
                count: 2,
                replayed: false
            }]
        );
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![10]),
            },
            &mut state,
            0,
        );
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn first_connect_and_its_item_list_push_nothing() {
        let mut state = make_base();
        assert!(take(&mut state).is_empty());
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, 10, 2, 1), item(5, 11, 1, 0)],
            },
            &mut state,
            0,
        );
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn live_items_report_kind_and_sender() {
        let mut state = loaded();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![
                    item(5, 10, 2, 1),
                    item(5, 11, 1, 2),
                    item(5, 12, 3, 4),
                    item(5, 10, 2, 0),
                    item(5, 11, 2, 5),
                ],
            },
            &mut state,
            0,
        );
        let received = |kind, sender| RoomEvent::Received {
            kind,
            sender,
            replayed: false,
        };
        assert_eq!(
            take(&mut state),
            [
                received(ItemKind::Progression, 2),
                received(ItemKind::Useful, 1),
                received(ItemKind::Trap, 3),
                received(ItemKind::Other, 2),
                received(ItemKind::Progression, 2),
            ]
        );
    }

    #[test]
    fn console_items_push_nothing() {
        let mut state = loaded();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, -1, 0, 1)],
            },
            &mut state,
            0,
        );
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn drop_replays_checks_and_items_then_live_items_are_not_replayed() {
        let mut state = loaded();
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, 10, 2, 0)],
            },
            &mut state,
            0,
        );
        take(&mut state);
        state.status = ConnectionStatus::Reconnecting;
        apply(&reconnect(vec![10, 11, 12]), &mut state, 0);
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, 10, 2, 0), item(5, 11, 3, 1)],
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [
                RoomEvent::Checked {
                    count: 2,
                    replayed: true
                },
                RoomEvent::Received {
                    kind: ItemKind::Progression,
                    sender: 3,
                    replayed: true
                },
            ]
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 2,
                items: vec![item(5, 12, 2, 2)],
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [RoomEvent::Received {
                kind: ItemKind::Useful,
                sender: 2,
                replayed: false
            }]
        );
    }

    #[test]
    fn replay_flag_resets_after_a_packet_that_is_not_an_item_list() {
        let mut state = loaded();
        state.status = ConnectionStatus::Reconnecting;
        apply(&reconnect(vec![10]), &mut state, 0);
        apply(
            &ServerPacket::RoomUpdate {
                checked: Some(vec![11]),
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [RoomEvent::Checked {
                count: 1,
                replayed: false
            }]
        );
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item(5, 10, 2, 0)],
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [RoomEvent::Received {
                kind: ItemKind::Other,
                sender: 2,
                replayed: false
            }]
        );
    }

    #[test]
    fn item_send_for_another_receiver_is_a_location_item_only_when_i_found_it() {
        let mut state = loaded();
        apply(&item_send(2, item(5, 10, 1, 1)), &mut state, 0);
        apply(&item_send(1, item(5, 10, 2, 4)), &mut state, 0);
        assert_eq!(
            take(&mut state),
            [RoomEvent::LocationItem {
                kind: ItemKind::Progression
            }]
        );
    }

    #[test]
    fn release_collect_and_goal_are_bursts_and_chat_is_nothing() {
        let mut state = loaded();
        apply(&print("Release"), &mut state, 0);
        apply(&print("Collect"), &mut state, 0);
        apply(&print("Goal"), &mut state, 0);
        apply(
            &ServerPacket::PrintJson {
                kind: Some("Chat".to_string()),
                data: vec![],
                receiving: None,
                item: None,
                slot: Some(2),
                team: Some(0),
                message: Some("hi".to_string()),
            },
            &mut state,
            0,
        );
        assert_eq!(
            take(&mut state),
            [RoomEvent::Burst, RoomEvent::Burst, RoomEvent::Burst]
        );
    }

    #[test]
    fn take_drains_and_the_feed_keeps_only_the_newest() {
        let mut state = loaded();
        for position in 0..(FEED_CAP as i64 + 5) {
            apply(
                &ServerPacket::ReceivedItems {
                    index: position,
                    items: vec![item(5, 10, position, 0)],
                },
                &mut state,
                0,
            );
        }
        let events = take(&mut state);
        assert_eq!(events.len(), FEED_CAP);
        assert_eq!(
            events[0],
            RoomEvent::Received {
                kind: ItemKind::Other,
                sender: 5,
                replayed: false
            }
        );
        assert_eq!(
            events.last(),
            Some(&RoomEvent::Received {
                kind: ItemKind::Other,
                sender: FEED_CAP as i64 + 4,
                replayed: false
            })
        );
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn the_overlay_still_gets_its_item_events() {
        let mut state = loaded();
        apply(&item_send(2, item(5, 10, 1, 1)), &mut state, 0);
        assert_eq!(take(&mut state).len(), 1);
        let items = crate::overlay::take_items(&mut state);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].receiver, 2);
    }
}
