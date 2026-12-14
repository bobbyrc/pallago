//! twitch: the live event stream (EventSub over WebSocket), on the `Connector` and `Transport`
//! seams. A list of subscriptions goes in; typed events come out. The next project adds a
//! subscription and a `TwitchNotice` variant, nothing more.

use crate::seams::{BoxFuture, Connector};
use crate::twitch_api::ApiError;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

pub const EVENTSUB_URL: &str = "wss://eventsub.wss.twitch.tv/ws";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    /// e.g. "channel.prediction.begin".
    pub kind: String,
    pub version: String,
    /// The subscription's `condition` object.
    pub condition: serde_json::Value,
}

/// Begin, lock and end of predictions on this channel, version 1.
pub fn prediction_subscriptions(broadcaster_id: &str) -> Vec<Subscription> {
    let _ = broadcaster_id;
    todo!("U5")
}

/// A notification pallago understands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwitchNotice {
    PredictionBegan { id: String },
    PredictionLocked { id: String },
    /// `resolved`: false when it was canceled.
    PredictionEnded { id: String, resolved: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    /// Subscribed on a new session. `resync`: this follows a drop (not the first connection, and
    /// not a seamless `session_reconnect`), so events may have been missed: re-read the current
    /// prediction.
    Ready { resync: bool },
    /// The connection is lost; reconnecting.
    Down,
    Notice(TwitchNotice),
    /// Twitch revoked a subscription; `status` is its reason, e.g. "authorization_revoked".
    Revoked { status: String },
    /// Subscribing failed because the login is no longer accepted. The stream has stopped.
    SignedOut,
}

/// Subscribes `Subscription` on the session id; the app passes `Helix::subscribe`.
pub type SubscribeFn =
    Arc<dyn Fn(String, Subscription) -> BoxFuture<'static, Result<(), ApiError>> + Send + Sync>;

pub struct EventStream {
    // U5 adds its private fields here.
    _todo: (),
}

impl EventStream {
    /// Spawns the stream's task on the current tokio runtime; it connects to `url`.
    pub fn start(
        connector: Arc<dyn Connector>,
        url: String,
        subscriptions: Vec<Subscription>,
        subscribe: SubscribeFn,
        events: UnboundedSender<StreamEvent>,
    ) -> EventStream {
        let _ = (connector, url, subscriptions, subscribe, events);
        todo!("U5")
    }

    /// Closes the socket and ends the task. Safe to call more than once.
    pub fn stop(&self) {
        todo!("U5")
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.stop();
    }
}
