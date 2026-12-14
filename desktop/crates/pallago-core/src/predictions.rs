//! twitch: the prediction engine. A pure state machine like `session::apply`: inputs from the
//! room, from Twitch, from the streamer and the clock go in; commands for Twitch come out. No
//! sockets and no clock of its own: `now_ms` is passed in (the app's monotonic clock, which tests
//! drive with tokio's paused clock). The rules are in
//! `docs/superpowers/specs/2026-12-13-twitch-predictions-design.md`.

use crate::api::{
    ItemKind, OpenPredictionView, PredictionSettings, RecentPredictionView, TwitchQuestion,
    TwitchQuestionView,
};
use std::collections::BTreeSet;

/// One thing that happened in the room to the streamer's slot, from `twitch_feed`, in server order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomEvent {
    /// `count` of my locations became checked in one server message. `replayed`: learned when the
    /// room came back after a drop, so these happened during the gap, in an unknown order.
    Checked { count: usize, replayed: bool },
    /// The item at a location I checked (the `ItemSend` line), whoever receives it. Never replayed.
    LocationItem { kind: ItemKind },
    /// An item I received; `sender` is the finding player's slot, my own slot for my own world.
    /// Items from the server console are never reported. `replayed`: arrived during a drop.
    Received {
        kind: ItemKind,
        sender: i64,
        replayed: bool,
    },
    /// A release, collect or goal happened in the room.
    Burst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearReason {
    /// Something became reachable while connected with availability known: a real clear.
    Reachable,
    /// The meter reads "not stuck" for another reason: connection lost, availability failed or
    /// restarting, the slot finished.
    NotReal,
}

/// The overlay's stuck meter, from `overlay::stuck_reading`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StuckReading {
    Full,
    Clear(ClearReason),
}

/// The room connection as the engine needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomLink {
    /// In a room. `room` identifies room and slot (a change means another room); `others` are the
    /// other players of my team, by slot, in slot order.
    Connected {
        room: String,
        own_slot: i64,
        others: Vec<(i64, String)>,
    },
    /// Dropped; pallago is reconnecting by itself.
    Reconnecting,
    /// Not in a room: disconnected or joining another room on purpose, refused, never joined.
    Gone,
}

/// A prediction's status as Twitch's API reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionStatus {
    Active,
    Locked,
    Resolved,
    Canceled,
}

/// What Twitch said, through the event stream or a reply to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwitchInput {
    /// The account is connected, may run predictions, and the event stream is subscribed (true),
    /// or not any more (false).
    Ready(bool),
    /// The event stream: a prediction began, locked or ended, at Twitch, by anyone.
    Began { id: String },
    Locked { id: String },
    Ended { id: String, resolved: bool },
    /// The channel's most recent prediction after the event stream came back from a drop
    /// (Get Predictions), or None when it has none.
    Current(Option<(String, PredictionStatus)>),
    /// The reply to `Command::Create`: the prediction's id and its outcome ids, in order.
    Created { id: String, outcome_ids: Vec<String> },
    /// `Command::Create` was refused. `busy`: another prediction is already running.
    CreateFailed { busy: bool, message: String },
    /// A `Resolve` or `Cancel` for `id` was accepted.
    EndDone { id: String },
    /// A `Resolve` or `Cancel` for `id` failed. `signed_out`: no token to try with any more.
    EndFailed { id: String, signed_out: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Room(RoomEvent),
    Link(RoomLink),
    Stuck(StuckReading),
    Twitch(TwitchInput),
    /// The streamer: start this question now.
    Start(TwitchQuestion),
    /// The streamer: cancel pallago's open prediction.
    Cancel,
    /// Out-of-range values are clamped.
    Settings(PredictionSettings),
    Auto(TwitchQuestion, bool),
    Pause(bool),
    /// The app's quit: cancel the open prediction.
    Quit,
    /// The clock moved; the app sends one every second.
    Tick,
}

/// What to ask Twitch. Only for predictions pallago created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Create {
        question: TwitchQuestion,
        title: String,
        outcomes: Vec<String>,
        window_seconds: u32,
    },
    Resolve { id: String, outcome_id: String },
    Cancel { id: String },
}

/// The engine's whole state. Fields are private: drive it with `step`, read it with the views.
#[derive(Clone, Debug)]
pub struct Engine {
    // U2 adds its private fields here.
    _todo: (),
}

impl Engine {
    pub fn new(settings: PredictionSettings, auto: BTreeSet<TwitchQuestion>, paused: bool) -> Engine {
        let _ = (settings, auto, paused);
        todo!("U2")
    }

    /// Applies one input at `now_ms` and returns the commands to send, in order.
    pub fn step(&mut self, input: Input, now_ms: i64) -> Vec<Command> {
        let _ = (input, now_ms);
        todo!("U2")
    }

    /// The id at Twitch of pallago's open prediction, once created and until it has ended.
    pub fn open_id(&self) -> Option<String> {
        todo!("U2")
    }

    pub fn settings(&self) -> PredictionSettings {
        todo!("U2")
    }

    pub fn auto(&self) -> BTreeSet<TwitchQuestion> {
        todo!("U2")
    }

    pub fn paused(&self) -> bool {
        todo!("U2")
    }

    /// The five questions, in `ALL` order. `blocked`: why nothing can start for account reasons
    /// (not connected, not an Affiliate), which then becomes every question's `why_not`.
    pub fn questions(&self, blocked: Option<&str>, now_ms: i64) -> Vec<TwitchQuestionView> {
        let _ = (blocked, now_ms);
        todo!("U2")
    }

    pub fn now_view(&self, now_ms: i64) -> Option<OpenPredictionView> {
        let _ = now_ms;
        todo!("U2")
    }

    /// The last ten, newest first.
    pub fn recent(&self) -> Vec<RecentPredictionView> {
        todo!("U2")
    }

    pub fn notice(&self) -> Option<String> {
        todo!("U2")
    }
}

/// Every question, in rotation and screen order.
pub const ALL: [TwitchQuestion; 5] = [
    TwitchQuestion::KeyItemSoon,
    TwitchQuestion::NextCheck,
    TwitchQuestion::WhoSends,
    TwitchQuestion::Pace,
    TwitchQuestion::Unstuck,
];

/// Twitch's limits.
pub const TITLE_MAX: usize = 45;
pub const OUTCOME_MAX: usize = 25;
pub const OUTCOMES_MIN: usize = 2;
pub const OUTCOMES_MAX: usize = 10;

/// "Who sends my next key item?": one outcome per name (cut to 25 characters with "…", and names
/// that would become identical told apart with a number), then "My own game".
pub fn who_sends_outcomes(names: &[String]) -> Vec<String> {
    let _ = names;
    todo!("U2")
}

/// "Checks in the next 15 minutes?": four ranges `(low, high inclusive or None for "and up",
/// title)` built around `recent`, the checks in the last 15 minutes, or the default ranges when
/// there is no history (None).
pub fn pace_ranges(recent: Option<usize>) -> Vec<(usize, Option<usize>, String)> {
    let _ = recent;
    todo!("U2")
}
