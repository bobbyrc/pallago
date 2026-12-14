//! twitch: the prediction engine's own feed from the session reducer. `session::apply` calls
//! `before` and `record` around every packet; the app drains the events with `take`. It does not
//! touch the overlay's outbox.

use crate::api::ConnectionStatus;
use crate::packets::ServerPacket;
use crate::predictions::RoomEvent;
use crate::session::SessionState;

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
    let _ = state;
    todo!("U3")
}

/// Appends the events this packet caused to `state.twitch_feed`.
pub(crate) fn record(packet: &ServerPacket, before: &Before, state: &mut SessionState) {
    let _ = (packet, before, state);
    todo!("U3")
}

/// The events since the last call, oldest first.
pub fn take(state: &mut SessionState) -> Vec<RoomEvent> {
    std::mem::take(&mut state.twitch_feed)
}
