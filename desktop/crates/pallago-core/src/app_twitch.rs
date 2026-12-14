//! twitch: the app's side of Twitch: the session's feed into the predictions, and the view. A
//! child of `app`, so it shares `Inner`.

use super::{Inner, lock};
use crate::api::{ConnectionStatus, Event};
use crate::overlay;
use crate::predictions::RoomLink;
use crate::session::SessionState;
use crate::twitch_feed;

impl Inner {
    pub(super) fn emit_twitch(&self) {
        self.sink.emit(Event::Twitch(self.twitch.view()));
    }

    /// After every session change: the feed's events, the room link and the stuck meter.
    pub(super) fn twitch_room(&self) {
        let (events, link, stuck) = {
            let mut state = lock(&self.store);
            (
                twitch_feed::take(&mut state),
                room_link(&state),
                overlay::stuck_reading(&state),
            )
        };
        self.twitch.room(events, link, stuck);
    }
}

pub(super) fn room_link(state: &SessionState) -> RoomLink {
    match state.status {
        ConnectionStatus::Connected => RoomLink::Connected {
            room: format!("{}#{}#{}", state.room, state.team, state.slot),
            own_slot: state.slot,
            others: state
                .players
                .iter()
                .filter(|(slot, _)| **slot != state.slot)
                .map(|(slot, name)| (*slot, name.clone()))
                .collect(),
        },
        ConnectionStatus::Reconnecting => RoomLink::Reconnecting,
        _ => RoomLink::Gone,
    }
}
