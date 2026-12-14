//! twitch: the prediction engine. A pure state machine like `session::apply`: inputs from the
//! room, from Twitch, from the streamer and the clock go in; commands for Twitch come out. No
//! sockets and no clock of its own: `now_ms` is passed in (the app's monotonic clock, which tests
//! drive with tokio's paused clock). The rules are in
//! `docs/superpowers/specs/2026-12-13-twitch-predictions-design.md`.

use crate::api::{
    ItemKind, OpenPredictionView, PredictionPhase, PredictionSettings, RecentPredictionView,
    TwitchQuestion, TwitchQuestionView,
};
use std::collections::{BTreeSet, HashSet, VecDeque};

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
    Began {
        id: String,
    },
    Locked {
        id: String,
    },
    Ended {
        id: String,
        resolved: bool,
    },
    /// A prediction's status re-read after the event stream came back: the channel's most recent
    /// (Get Predictions), and pallago's own by its id. None when the channel has none. Only a read
    /// of pallago's own id can finish pallago's prediction.
    Current(Option<(String, PredictionStatus)>),
    /// The reply to `Command::Create`: the prediction's id and its outcome ids, in order.
    Created {
        id: String,
        outcome_ids: Vec<String>,
    },
    /// `Command::Create` was refused. `busy`: another prediction is already running.
    CreateFailed {
        busy: bool,
        message: String,
    },
    /// A `Resolve` or `Cancel` for `id` was accepted.
    EndDone {
        id: String,
    },
    /// A `Resolve` or `Cancel` for `id` failed. `signed_out`: no token to try with any more.
    EndFailed {
        id: String,
        signed_out: bool,
    },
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
    Resolve {
        id: String,
        outcome_id: String,
    },
    Cancel {
        id: String,
    },
}

/// The engine's whole state. Fields are private: drive it with `step`, read it with the views.
#[derive(Clone, Debug)]
pub struct Engine {
    settings: PredictionSettings,
    auto: BTreeSet<TwitchQuestion>,
    paused: bool,
    ready: bool,
    link: Link,
    stuck: StuckReading,
    /// When the link last went from Gone to Connected.
    connected_since: Option<i64>,
    /// One entry per checked location, the time it was received. Pruned to the last 15 minutes.
    check_times: VecDeque<i64>,
    open: Option<Open>,
    /// Id of a running prediction pallago did not create.
    foreign: Option<String>,
    /// A `Began` that arrived while `Create` was still waiting for its reply.
    began_while_starting: Option<String>,
    gap_from: Option<i64>,
    /// Index into `ALL` where auto-start looks first.
    rotation: usize,
    recent: VecDeque<RecentPredictionView>,
    notice: Option<String>,
}

#[derive(Clone, Debug)]
enum Link {
    Gone,
    Connected {
        room: String,
        own_slot: i64,
        others: Vec<(i64, String)>,
    },
    /// Own slot and others are not kept: a reconnect to the same room sets them again.
    Reconnecting {
        since_ms: i64,
        room: String,
    },
}

/// pallago's own prediction.
#[derive(Clone, Debug)]
struct Open {
    question: TwitchQuestion,
    title: String,
    outcomes: Vec<String>,
    id: Option<String>,
    outcome_ids: Vec<String>,
    phase: Phase,
    plan: Plan,
}

/// What the outcomes mean, fixed when the prediction is created.
#[derive(Clone, Debug, Default)]
struct Plan {
    /// KeyItemSoon: the check count at creation.
    target: usize,
    /// WhoSends: the slot behind each outcome, own slot last.
    slots: Vec<i64>,
    /// Pace: the (low, high) of each outcome, high None for "and up".
    ranges: Vec<(usize, Option<usize>)>,
}

#[derive(Clone, Debug)]
enum Phase {
    /// Create sent, no reply yet. `abandon`: a cancel reason that arrived meanwhile.
    Starting {
        abandon: Option<String>,
    },
    Betting {
        since_ms: i64,
    },
    Counting {
        locked_ms: i64,
        progress: Progress,
    },
    /// Resolve or Cancel sent; `command` is what to resend.
    Ending {
        result: String,
        resolving: bool,
        last_try_ms: i64,
        command: Command,
    },
}

#[derive(Clone, Debug)]
enum Progress {
    KeyItemSoon {
        checks: usize,
        target: usize,
    },
    NextCheck,
    WhoSends {
        slots: Vec<i64>,
    },
    Pace {
        ranges: Vec<(usize, Option<usize>)>,
        count: usize,
    },
    Unstuck,
}

/// What a room event or a stuck reading does to the counting prediction.
enum Next {
    Nothing,
    Settle(usize),
    Cancel(&'static str),
}

const MINUTE_MS: i64 = 60_000;
const FIFTEEN_MIN_MS: i64 = 15 * MINUTE_MS;
const TWO_MIN_MS: i64 = 2 * MINUTE_MS;
const THIRTY_MIN_MS: i64 = 30 * MINUTE_MS;
const THIRTY_SEC_MS: i64 = 30_000;
const RECENT_MAX: usize = 10;

impl Engine {
    pub fn new(
        settings: PredictionSettings,
        auto: BTreeSet<TwitchQuestion>,
        paused: bool,
    ) -> Engine {
        Engine {
            settings: clamp_settings(settings),
            auto,
            paused,
            ready: false,
            link: Link::Gone,
            stuck: StuckReading::Clear(ClearReason::NotReal),
            connected_since: None,
            check_times: VecDeque::new(),
            open: None,
            foreign: None,
            began_while_starting: None,
            gap_from: None,
            rotation: 0,
            recent: VecDeque::new(),
            notice: None,
        }
    }

    /// Applies one input at `now_ms` and returns the commands to send, in order.
    pub fn step(&mut self, input: Input, now_ms: i64) -> Vec<Command> {
        let now = now_ms;
        let mut out = Vec::new();
        self.prune(now);
        match input {
            Input::Room(ev) => self.room(ev, now, &mut out),
            Input::Link(link) => self.link_input(link, now, &mut out),
            Input::Stuck(reading) => self.stuck_input(reading, now, &mut out),
            Input::Twitch(t) => self.twitch(t, now, &mut out),
            Input::Start(q) => match self.why_not(q) {
                Some(why) => self.notice = Some(why),
                None => out.push(self.create(q, now)),
            },
            Input::Cancel => self.cancel("cancelled by the streamer", now, &mut out),
            Input::Quit => self.cancel("pallago quit", now, &mut out),
            Input::Settings(s) => self.settings = clamp_settings(s),
            Input::Auto(q, on) => {
                if on {
                    self.auto.insert(q);
                } else {
                    self.auto.remove(&q);
                }
            }
            Input::Pause(b) => self.paused = b,
            Input::Tick => self.tick(now, &mut out),
        }
        out
    }

    /// The id at Twitch of pallago's open prediction, once created and until it has ended.
    pub fn open_id(&self) -> Option<String> {
        match &self.open {
            Some(o) if !matches!(o.phase, Phase::Starting { .. }) => o.id.clone(),
            _ => None,
        }
    }

    pub fn settings(&self) -> PredictionSettings {
        self.settings
    }

    pub fn auto(&self) -> BTreeSet<TwitchQuestion> {
        self.auto.clone()
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The five questions, in `ALL` order. `blocked`: why nothing can start for account reasons
    /// (not connected, not an Affiliate), which then becomes every question's `why_not`.
    pub fn questions(&self, blocked: Option<&str>, now_ms: i64) -> Vec<TwitchQuestionView> {
        let _ = now_ms;
        ALL.iter()
            .map(|&q| {
                let why_not = match blocked {
                    Some(b) => Some(b.to_string()),
                    None => self.why_not(q),
                };
                TwitchQuestionView {
                    question: q,
                    title: question_title(q, self.settings.check_count),
                    description: question_description(q, self.settings.check_count),
                    can_start: why_not.is_none(),
                    why_not,
                    auto: self.auto.contains(&q),
                }
            })
            .collect()
    }

    pub fn now_view(&self, now_ms: i64) -> Option<OpenPredictionView> {
        let o = self.open.as_ref()?;
        let window_ms = i64::from(self.settings.window_seconds) * 1000;
        let (phase, progress) = match &o.phase {
            Phase::Starting { .. } => (PredictionPhase::Starting, "Opening at Twitch…".to_string()),
            Phase::Betting { since_ms } => {
                let left = ceil_units(since_ms + window_ms - now_ms, 1000);
                (PredictionPhase::Betting, format!("Betting, {left} s left"))
            }
            Phase::Counting {
                locked_ms,
                progress,
            } => {
                let text = match progress {
                    Progress::KeyItemSoon { checks, target } => {
                        format!("{checks} of {target} checks, no key item yet")
                    }
                    Progress::NextCheck => "Waiting for your next check".to_string(),
                    Progress::WhoSends { .. } => "Waiting for your next key item".to_string(),
                    Progress::Pace { count, .. } => {
                        let left = ceil_units(locked_ms + FIFTEEN_MIN_MS - now_ms, MINUTE_MS);
                        format!("{count} checks, {left} min left")
                    }
                    Progress::Unstuck => {
                        let stuck = (now_ms - locked_ms).max(0) / MINUTE_MS;
                        format!("Stuck for {stuck} min")
                    }
                };
                (PredictionPhase::Counting, text)
            }
            Phase::Ending { result, .. } => {
                (PredictionPhase::Ending, format!("Settling: {result}"))
            }
        };
        Some(OpenPredictionView {
            question: o.question,
            title: o.title.clone(),
            outcomes: o.outcomes.clone(),
            phase,
            progress,
        })
    }

    /// The last ten, newest first.
    pub fn recent(&self) -> Vec<RecentPredictionView> {
        self.recent.iter().cloned().collect()
    }

    pub fn notice(&self) -> Option<String> {
        self.notice.clone()
    }
}

impl Engine {
    fn prune(&mut self, now: i64) {
        while self
            .check_times
            .front()
            .is_some_and(|&t| t < now - FIFTEEN_MIN_MS)
        {
            self.check_times.pop_front();
        }
    }

    fn starting(&self) -> bool {
        matches!(
            self.open,
            Some(Open {
                phase: Phase::Starting { .. },
                ..
            })
        )
    }

    fn open_has(&self, id: &str) -> bool {
        self.open.as_ref().and_then(|o| o.id.as_deref()) == Some(id)
    }

    /// Own slot and others, while connected.
    fn connected(&self) -> Option<(i64, &[(i64, String)])> {
        match &self.link {
            Link::Connected {
                own_slot, others, ..
            } => Some((*own_slot, others.as_slice())),
            _ => None,
        }
    }

    fn link_room(&self) -> Option<&str> {
        match &self.link {
            Link::Gone => None,
            Link::Connected { room, .. } | Link::Reconnecting { room, .. } => Some(room.as_str()),
        }
    }

    fn why_not(&self, q: TwitchQuestion) -> Option<String> {
        let connected = self.connected();
        let reason = if !self.ready {
            "Twitch isn't ready yet."
        } else if connected.is_none() {
            "Join a room first."
        } else if self.open.is_some() || self.foreign.is_some() {
            "A prediction is already running."
        } else if q == TwitchQuestion::WhoSends
            && !(1..=9).contains(&connected.map_or(0, |(_, others)| others.len()))
        {
            "Needs 1 to 9 other players in the room."
        } else if q == TwitchQuestion::Unstuck && self.stuck != StuckReading::Full {
            "Only while the stuck meter is full."
        } else {
            return None;
        };
        Some(reason.to_string())
    }

    /// Opens a prediction for `q` and returns the Create command for it.
    fn create(&mut self, q: TwitchQuestion, now: i64) -> Command {
        let check_count = self.settings.check_count;
        let (outcomes, plan): (Vec<String>, Plan) = match q {
            TwitchQuestion::KeyItemSoon => (
                vec!["Yes".to_string(), "No".to_string()],
                Plan {
                    target: check_count as usize,
                    ..Plan::default()
                },
            ),
            TwitchQuestion::NextCheck => (
                ["Key item", "Useful", "Filler", "Trap"]
                    .map(String::from)
                    .to_vec(),
                Plan::default(),
            ),
            TwitchQuestion::WhoSends => {
                let (own, others) = self.connected().unwrap_or((0, &[]));
                let names: Vec<String> = others.iter().map(|(_, name)| name.clone()).collect();
                let mut slots: Vec<i64> = others.iter().map(|(slot, _)| *slot).collect();
                slots.push(own);
                (
                    who_sends_outcomes(&names),
                    Plan {
                        slots,
                        ..Plan::default()
                    },
                )
            }
            TwitchQuestion::Pace => {
                let history = self
                    .connected_since
                    .filter(|&since| now - since >= FIFTEEN_MIN_MS)
                    .map(|_| self.check_times.len());
                let ranges = pace_ranges(history);
                let outcomes = ranges.iter().map(|(_, _, title)| title.clone()).collect();
                let plan = Plan {
                    ranges: ranges.iter().map(|&(lo, hi, _)| (lo, hi)).collect(),
                    ..Plan::default()
                };
                (outcomes, plan)
            }
            TwitchQuestion::Unstuck => (
                ["Under 5 min", "5 to 15 min", "Over 15 min"]
                    .map(String::from)
                    .to_vec(),
                Plan::default(),
            ),
        };
        let title = question_title(q, check_count);
        self.open = Some(Open {
            question: q,
            title: title.clone(),
            outcomes: outcomes.clone(),
            id: None,
            outcome_ids: Vec::new(),
            phase: Phase::Starting { abandon: None },
            plan,
        });
        self.notice = None;
        Command::Create {
            question: q,
            title,
            outcomes,
            window_seconds: self.settings.window_seconds,
        }
    }

    /// Settles the open prediction on outcome `i`, or cancels it when Twitch's outcomes don't
    /// match ours.
    fn settle(&mut self, i: usize, now: i64, out: &mut Vec<Command>) {
        let Some(o) = self.open.as_ref() else { return };
        let Some(id) = o.id.clone() else { return };
        if matches!(o.phase, Phase::Ending { .. }) {
            return;
        }
        if o.outcome_ids.len() != o.outcomes.len() {
            self.cancel("Twitch reported different outcomes", now, out);
            return;
        }
        let command = Command::Resolve {
            id,
            outcome_id: o.outcome_ids[i].clone(),
        };
        let result = o.outcomes[i].clone();
        out.push(command.clone());
        if let Some(o) = self.open.as_mut() {
            o.phase = Phase::Ending {
                result,
                resolving: true,
                last_try_ms: now,
                command,
            };
        }
    }

    fn cancel(&mut self, reason: &str, now: i64, out: &mut Vec<Command>) {
        let Some(o) = self.open.as_mut() else { return };
        match &mut o.phase {
            Phase::Starting { abandon } => *abandon = Some(reason.to_string()),
            Phase::Ending { .. } => {}
            Phase::Betting { .. } | Phase::Counting { .. } => {
                let Some(id) = o.id.clone() else { return };
                let command = Command::Cancel { id };
                out.push(command.clone());
                o.phase = Phase::Ending {
                    result: format!("Cancelled: {reason}"),
                    resolving: false,
                    last_try_ms: now,
                    command,
                };
            }
        }
    }

    fn finish(&mut self, result: String, now: i64) {
        if let Some(o) = self.open.take() {
            self.recent.push_front(RecentPredictionView {
                question: o.question,
                title: o.title,
                result,
            });
            self.recent.truncate(RECENT_MAX);
        }
        self.gap_from = Some(now);
    }

    fn apply_next(&mut self, next: Next, now: i64, out: &mut Vec<Command>) {
        match next {
            Next::Nothing => {}
            Next::Settle(i) => self.settle(i, now, out),
            Next::Cancel(reason) => self.cancel(reason, now, out),
        }
    }

    fn room(&mut self, ev: RoomEvent, now: i64, out: &mut Vec<Command>) {
        if let RoomEvent::Checked { count, .. } = ev {
            self.check_times.extend(std::iter::repeat_n(now, count));
        }
        let next = self.counting_event(ev);
        self.apply_next(next, now, out);
    }

    /// Reads one room event against the counting prediction, and updates its progress.
    fn counting_event(&mut self, ev: RoomEvent) -> Next {
        let Some(o) = self.open.as_mut() else {
            return Next::Nothing;
        };
        let question = o.question;
        let Phase::Counting { progress, .. } = &mut o.phase else {
            return Next::Nothing;
        };
        let many = matches!(ev, RoomEvent::Burst)
            || matches!(ev, RoomEvent::Checked { count, .. } if count > 3);
        if many
            && matches!(
                question,
                TwitchQuestion::KeyItemSoon | TwitchQuestion::NextCheck | TwitchQuestion::Pace
            )
        {
            return Next::Cancel("a release, collect or goal checked many locations at once");
        }
        match (progress, ev) {
            (
                Progress::KeyItemSoon { .. },
                RoomEvent::Received {
                    kind: ItemKind::Progression,
                    ..
                },
            ) => Next::Settle(0),
            (Progress::KeyItemSoon { checks, target }, RoomEvent::Checked { count, replayed }) => {
                *checks += count;
                if *checks < *target {
                    Next::Nothing
                } else if replayed {
                    Next::Cancel("the order of checks during the drop is unknown")
                } else {
                    Next::Settle(1)
                }
            }
            (Progress::NextCheck, RoomEvent::LocationItem { kind }) => {
                Next::Settle(kind_index(kind))
            }
            (
                Progress::NextCheck,
                RoomEvent::Checked {
                    count,
                    replayed: true,
                },
            ) if count > 0 => Next::Cancel("a check happened while the room was gone"),
            (
                Progress::WhoSends { slots },
                RoomEvent::Received {
                    kind: ItemKind::Progression,
                    sender,
                    ..
                },
            ) => match slots.iter().position(|&slot| slot == sender) {
                Some(i) => Next::Settle(i),
                None => Next::Cancel("the sender wasn't one of the outcomes"),
            },
            (Progress::Pace { count, .. }, RoomEvent::Checked { count: n, .. }) => {
                *count += n;
                Next::Nothing
            }
            _ => Next::Nothing,
        }
    }

    fn twitch(&mut self, t: TwitchInput, now: i64, out: &mut Vec<Command>) {
        match t {
            TwitchInput::Ready(b) => self.ready = b,
            TwitchInput::Created { id, outcome_ids } => {
                if !self.starting() {
                    out.push(Command::Cancel { id });
                    return;
                }
                if self.began_while_starting.as_deref() == Some(id.as_str()) {
                    self.began_while_starting = None;
                }
                if self.foreign.as_deref() == Some(id.as_str()) {
                    self.foreign = None;
                }
                let Some(o) = self.open.as_mut() else { return };
                o.id = Some(id);
                o.outcome_ids = outcome_ids;
                let abandon = match &mut o.phase {
                    Phase::Starting { abandon } => abandon.take(),
                    _ => None,
                };
                o.phase = Phase::Betting { since_ms: now };
                if let Some(reason) = abandon {
                    self.cancel(&reason, now, out);
                }
            }
            TwitchInput::CreateFailed { busy, message } => {
                if self.starting() {
                    self.open = None;
                }
                self.notice = Some(if busy {
                    "Another prediction is already running.".to_string()
                } else {
                    format!("Twitch didn't open the prediction: {message}")
                });
                let began = self.began_while_starting.take();
                if busy {
                    self.foreign = began;
                    self.gap_from = Some(now);
                }
            }
            TwitchInput::Began { id } => {
                if self.starting() {
                    self.began_while_starting = Some(id);
                } else if !self.open_has(&id) {
                    self.foreign = Some(id);
                }
            }
            TwitchInput::Locked { id } => {
                let Some(o) = self.open.as_ref() else { return };
                if o.id.as_deref() != Some(id.as_str()) || !matches!(o.phase, Phase::Betting { .. })
                {
                    return;
                }
                let reason = if matches!(self.link, Link::Reconnecting { .. }) {
                    Some("betting locked while the room was gone")
                } else if o.question == TwitchQuestion::Unstuck && self.stuck != StuckReading::Full
                {
                    Some("the stuck meter cleared during betting")
                } else {
                    None
                };
                match reason {
                    Some(reason) => self.cancel(reason, now, out),
                    None => {
                        if let Some(o) = self.open.as_mut() {
                            let progress = lock_progress(o);
                            o.phase = Phase::Counting {
                                locked_ms: now,
                                progress,
                            };
                        }
                    }
                }
            }
            TwitchInput::Ended { id, resolved } => self.ended(&id, resolved, now),
            TwitchInput::Current(current) => match current {
                Some((id, status)) if self.open_has(&id) => {
                    self.foreign = None;
                    let betting = matches!(
                        self.open,
                        Some(Open {
                            phase: Phase::Betting { .. },
                            ..
                        })
                    );
                    match status {
                        PredictionStatus::Locked if betting => {
                            self.cancel("events from Twitch were missed", now, out);
                        }
                        PredictionStatus::Resolved => self.ended(&id, true, now),
                        PredictionStatus::Canceled => self.ended(&id, false, now),
                        PredictionStatus::Locked | PredictionStatus::Active => {}
                    }
                }
                Some((other, status)) => {
                    self.foreign =
                        matches!(status, PredictionStatus::Active | PredictionStatus::Locked)
                            .then_some(other);
                }
                None => self.foreign = None,
            },
            TwitchInput::EndDone { id } => {
                if let Some(result) = self.ending_result(&id) {
                    self.finish(result, now);
                }
            }
            TwitchInput::EndFailed { id, signed_out } => {
                let resolving = match &self.open {
                    Some(Open {
                        phase: Phase::Ending { resolving, .. },
                        ..
                    }) if self.open_has(&id) => Some(*resolving),
                    _ => None,
                };
                if resolving == Some(true) && !signed_out {
                    let command = Command::Cancel { id };
                    out.push(command.clone());
                    if let Some(o) = self.open.as_mut() {
                        o.phase = Phase::Ending {
                            result: "Cancelled: Twitch refused the result".to_string(),
                            resolving: false,
                            last_try_ms: now,
                            command,
                        };
                    }
                } else if resolving.is_some() && signed_out {
                    self.finish("Left open: signed out of Twitch".to_string(), now);
                }
            }
        }
    }

    /// Twitch says prediction `id` ended. Ours is finished with the result we sent, or a note that
    /// it was settled or cancelled by hand. A foreign one just stops blocking.
    fn ended(&mut self, id: &str, resolved: bool, now: i64) {
        if self.open_has(id) {
            let result = match self.ending_result(id) {
                Some(result) => result,
                None if resolved => "Settled by hand at Twitch".to_string(),
                None => "Cancelled by hand at Twitch".to_string(),
            };
            self.finish(result, now);
        } else if self.foreign.as_deref() == Some(id) {
            self.foreign = None;
            self.gap_from = Some(now);
        }
    }

    /// The result we sent for `id`, while it is being ended.
    fn ending_result(&self, id: &str) -> Option<String> {
        match &self.open {
            Some(Open {
                phase: Phase::Ending { result, .. },
                ..
            }) if self.open_has(id) => Some(result.clone()),
            _ => None,
        }
    }

    fn link_input(&mut self, link: RoomLink, now: i64, out: &mut Vec<Command>) {
        match link {
            RoomLink::Connected {
                room,
                own_slot,
                others,
            } => {
                if self.link_room() != Some(room.as_str()) && !matches!(self.link, Link::Gone) {
                    self.link_gone(now, out);
                }
                if matches!(self.link, Link::Gone) {
                    self.connected_since = Some(now);
                    self.check_times.clear();
                    self.gap_from = Some(now);
                }
                self.link = Link::Connected {
                    room,
                    own_slot,
                    others,
                };
            }
            RoomLink::Reconnecting => {
                if let Link::Connected { room, .. } = &self.link {
                    let next = Link::Reconnecting {
                        since_ms: now,
                        room: room.clone(),
                    };
                    self.link = next;
                    let unstuck_running = self.open.as_ref().is_some_and(|o| {
                        o.question == TwitchQuestion::Unstuck
                            && !matches!(o.phase, Phase::Ending { .. })
                    });
                    if unstuck_running {
                        self.cancel("the room dropped", now, out);
                    }
                }
            }
            RoomLink::Gone => self.link_gone(now, out),
        }
    }

    fn link_gone(&mut self, now: i64, out: &mut Vec<Command>) {
        if !matches!(self.link, Link::Gone) && self.open.is_some() {
            self.cancel("you left the room", now, out);
        }
        self.link = Link::Gone;
        self.connected_since = None;
        self.check_times.clear();
    }

    fn stuck_input(&mut self, reading: StuckReading, now: i64, out: &mut Vec<Command>) {
        self.stuck = reading;
        let Some(o) = self.open.as_ref() else { return };
        if o.question != TwitchQuestion::Unstuck {
            return;
        }
        let next = match (&o.phase, reading) {
            (Phase::Starting { .. } | Phase::Betting { .. }, r) if r != StuckReading::Full => {
                Next::Cancel("the stuck meter cleared during betting")
            }
            (Phase::Counting { locked_ms, .. }, StuckReading::Clear(ClearReason::Reachable)) => {
                let elapsed = now - *locked_ms;
                Next::Settle(if elapsed < 5 * MINUTE_MS {
                    0
                } else if elapsed < FIFTEEN_MIN_MS {
                    1
                } else {
                    2
                })
            }
            (Phase::Counting { .. }, StuckReading::Clear(ClearReason::NotReal)) => {
                Next::Cancel("the stuck meter stopped without a real clear")
            }
            _ => Next::Nothing,
        };
        self.apply_next(next, now, out);
    }

    fn tick(&mut self, now: i64, out: &mut Vec<Command>) {
        if let Link::Reconnecting { since_ms, .. } = self.link
            && now - since_ms >= TWO_MIN_MS
            && self.open.is_some()
        {
            self.cancel("the room was gone over 2 minutes", now, out);
        }

        let window_ms = i64::from(self.settings.window_seconds) * 1000;
        let betting_since = match &self.open {
            Some(Open {
                phase: Phase::Betting { since_ms },
                ..
            }) => Some(*since_ms),
            _ => None,
        };
        if betting_since.is_some_and(|since| now - since >= window_ms + MINUTE_MS) {
            self.cancel("Twitch never reported the lock", now, out);
        }

        let counting = match &self.open {
            Some(Open {
                question,
                phase:
                    Phase::Counting {
                        locked_ms,
                        progress,
                    },
                ..
            }) => Some((*question, *locked_ms, progress.clone())),
            _ => None,
        };
        if let Some((question, locked_ms, progress)) = counting {
            let elapsed = now - locked_ms;
            match question {
                TwitchQuestion::Pace if elapsed >= FIFTEEN_MIN_MS => {
                    if let Progress::Pace { ranges, count } = progress {
                        if self.connected().is_some() {
                            let i = ranges
                                .iter()
                                .position(|&(lo, hi)| {
                                    count >= lo && hi.is_none_or(|hi| count <= hi)
                                })
                                .unwrap_or(ranges.len() - 1);
                            self.settle(i, now, out);
                        } else {
                            self.cancel("the room was gone when time ran out", now, out);
                        }
                    }
                }
                TwitchQuestion::Unstuck if elapsed >= FIFTEEN_MIN_MS => self.settle(2, now, out),
                TwitchQuestion::Pace | TwitchQuestion::Unstuck => {}
                _ if elapsed >= THIRTY_MIN_MS => {
                    self.cancel("no result within 30 minutes", now, out)
                }
                _ => {}
            }
        }

        if let Some(Open {
            phase:
                Phase::Ending {
                    last_try_ms,
                    command,
                    ..
                },
            ..
        }) = &mut self.open
            && now - *last_try_ms >= THIRTY_SEC_MS
        {
            out.push(command.clone());
            *last_try_ms = now;
        }

        let gap_ok = self
            .gap_from
            .is_none_or(|from| now >= from + i64::from(self.settings.gap_seconds) * 1000);
        let eligible = !self.paused
            && !self.auto.is_empty()
            && self.open.is_none()
            && self.foreign.is_none()
            && self.ready
            && self.connected().is_some()
            && gap_ok;
        if !eligible {
            return;
        }
        for k in 0..ALL.len() {
            let idx = (self.rotation + k) % ALL.len();
            let q = ALL[idx];
            if self.auto.contains(&q) && self.why_not(q).is_none() {
                let command = self.create(q, now);
                out.push(command);
                self.rotation = (idx + 1) % ALL.len();
                return;
            }
        }
    }
}

fn clamp_settings(s: PredictionSettings) -> PredictionSettings {
    PredictionSettings {
        window_seconds: s.window_seconds.clamp(30, 300),
        gap_seconds: s.gap_seconds.clamp(0, 1800),
        check_count: s.check_count.clamp(3, 30),
    }
}

fn question_title(q: TwitchQuestion, check_count: u32) -> String {
    match q {
        TwitchQuestion::KeyItemSoon => format!("Key item in my next {check_count} checks?"),
        TwitchQuestion::NextCheck => "What's in my next check?".to_string(),
        TwitchQuestion::WhoSends => "Who sends my next key item?".to_string(),
        TwitchQuestion::Pace => "Checks in the next 15 minutes?".to_string(),
        TwitchQuestion::Unstuck => "How long until I'm unstuck?".to_string(),
    }
}

fn question_description(q: TwitchQuestion, check_count: u32) -> String {
    match q {
        TwitchQuestion::KeyItemSoon => {
            format!("Yes if a key item reaches you within your next {check_count} checks.")
        }
        TwitchQuestion::NextCheck => {
            "Settled by the item in the next location you check.".to_string()
        }
        TwitchQuestion::WhoSends => "Settled by who sends your next key item.".to_string(),
        TwitchQuestion::Pace => "Settled by how many checks you make in 15 minutes.".to_string(),
        TwitchQuestion::Unstuck => "Settled when something becomes reachable again.".to_string(),
    }
}

fn kind_index(kind: ItemKind) -> usize {
    match kind {
        ItemKind::Progression => 0,
        ItemKind::Useful => 1,
        ItemKind::Other => 2,
        ItemKind::Trap => 3,
    }
}

/// The progress a prediction starts counting with, copied from its plan at lock.
fn lock_progress(o: &Open) -> Progress {
    match o.question {
        TwitchQuestion::KeyItemSoon => Progress::KeyItemSoon {
            checks: 0,
            target: o.plan.target,
        },
        TwitchQuestion::NextCheck => Progress::NextCheck,
        TwitchQuestion::WhoSends => Progress::WhoSends {
            slots: o.plan.slots.clone(),
        },
        TwitchQuestion::Pace => Progress::Pace {
            ranges: o.plan.ranges.clone(),
            count: 0,
        },
        TwitchQuestion::Unstuck => Progress::Unstuck,
    }
}

/// Whole units needed to cover `ms`, never negative: 0 when nothing is left.
fn ceil_units(ms: i64, unit: i64) -> i64 {
    if ms <= 0 { 0 } else { (ms + unit - 1) / unit }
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
    let mut bases: Vec<String> = names
        .iter()
        .map(|name| {
            let trimmed = name.trim();
            let text = if trimmed.is_empty() {
                "Player"
            } else {
                trimmed
            };
            if text.chars().count() > OUTCOME_MAX {
                format!(
                    "{}…",
                    text.chars().take(OUTCOME_MAX - 1).collect::<String>()
                )
            } else {
                text.to_string()
            }
        })
        .collect();
    bases.push("My own game".to_string());

    // A name may not match any name in the list, so a suffix skips every taken spelling.
    let taken: HashSet<String> = bases.iter().map(|b| b.to_lowercase()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut outcomes = Vec::with_capacity(bases.len());
    for base in bases {
        if seen.insert(base.to_lowercase()) {
            outcomes.push(base);
            continue;
        }
        let mut n = 2;
        loop {
            let candidate = with_suffix(&base, &format!(" {n}"));
            let key = candidate.to_lowercase();
            if !taken.contains(&key) && seen.insert(key) {
                outcomes.push(candidate);
                break;
            }
            n += 1;
        }
    }
    outcomes
}

/// `base` followed by `suffix`, with the base cut and "…" added when the total would be too long.
fn with_suffix(base: &str, suffix: &str) -> String {
    let full = format!("{base}{suffix}");
    if full.chars().count() <= OUTCOME_MAX {
        return full;
    }
    let keep = OUTCOME_MAX - suffix.chars().count() - 1;
    format!("{}…{suffix}", base.chars().take(keep).collect::<String>())
}

/// "Checks in the next 15 minutes?": four ranges `(low, high inclusive or None for "and up",
/// title)` built around `recent`, the checks in the last 15 minutes, or the default ranges when
/// there is no history (None).
pub fn pace_ranges(recent: Option<usize>) -> Vec<(usize, Option<usize>, String)> {
    let s = match recent {
        None => 5,
        Some(h) => (2 * h).div_ceil(3).max(2),
    };
    vec![
        (0, Some(s - 1), format!("0–{}", s - 1)),
        (s, Some(2 * s - 1), format!("{}–{}", s, 2 * s - 1)),
        (2 * s, Some(3 * s - 1), format!("{}–{}", 2 * s, 3 * s - 1)),
        (3 * s, None, format!("{}+", 3 * s)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ItemKind::*;
    use crate::api::TwitchQuestion::*;

    fn link(others: &[(i64, &str)]) -> RoomLink {
        RoomLink::Connected {
            room: "r".to_string(),
            own_slot: 1,
            others: others.iter().map(|(s, n)| (*s, n.to_string())).collect(),
        }
    }

    fn engine_with(settings: PredictionSettings, others: &[(i64, &str)]) -> Engine {
        let mut e = Engine::new(settings, BTreeSet::new(), false);
        e.step(Input::Twitch(TwitchInput::Ready(true)), 0);
        e.step(Input::Link(link(others)), 0);
        e.step(Input::Stuck(StuckReading::Full), 0);
        e
    }

    fn ready_engine() -> Engine {
        engine_with(PredictionSettings::default(), &[(2, "Mara"), (3, "Sam")])
    }

    fn twitch(e: &mut Engine, t: TwitchInput, now: i64) -> Vec<Command> {
        e.step(Input::Twitch(t), now)
    }

    fn room(e: &mut Engine, ev: RoomEvent, now: i64) -> Vec<Command> {
        e.step(Input::Room(ev), now)
    }

    fn checked(count: usize) -> RoomEvent {
        RoomEvent::Checked {
            count,
            replayed: false,
        }
    }

    fn replayed(count: usize) -> RoomEvent {
        RoomEvent::Checked {
            count,
            replayed: true,
        }
    }

    fn resolve(outcome: &str) -> Command {
        Command::Resolve {
            id: "p1".to_string(),
            outcome_id: outcome.to_string(),
        }
    }

    fn cancel_p1() -> Command {
        Command::Cancel {
            id: "p1".to_string(),
        }
    }

    fn outcomes_of(cmds: &[Command]) -> Vec<String> {
        match cmds {
            [Command::Create { outcomes, .. }] => outcomes.clone(),
            other => panic!("expected one create, got {other:?}"),
        }
    }

    /// Starts `q` and returns the Create command.
    fn start(e: &mut Engine, q: TwitchQuestion, now: i64) -> Vec<Command> {
        e.step(Input::Start(q), now)
    }

    /// Twitch accepts the Create from `cmds`: the prediction is betting.
    fn bet(e: &mut Engine, cmds: &[Command], now: i64) {
        let n = outcomes_of(cmds).len();
        let outcome_ids = (0..n).map(|i| format!("o{i}")).collect();
        twitch(
            e,
            TwitchInput::Created {
                id: "p1".to_string(),
                outcome_ids,
            },
            now,
        );
    }

    fn lock(e: &mut Engine, now: i64) -> Vec<Command> {
        twitch(
            e,
            TwitchInput::Locked {
                id: "p1".to_string(),
            },
            now,
        )
    }

    /// Start, Twitch accepts, Twitch locks: the prediction is counting.
    fn open(e: &mut Engine, q: TwitchQuestion, now: i64) {
        let cmds = start(e, q, now);
        bet(e, &cmds, now);
        lock(e, now);
    }

    fn stuck(e: &mut Engine, reading: StuckReading, now: i64) -> Vec<Command> {
        e.step(Input::Stuck(reading), now)
    }

    /// The streamer cancels, and Twitch confirms the cancel.
    fn end_by_streamer(e: &mut Engine, now: i64) {
        e.step(Input::Cancel, now);
        twitch(
            e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            now,
        );
    }

    fn last_result(e: &Engine) -> String {
        e.recent()[0].result.clone()
    }

    fn progress(e: &Engine, now: i64) -> String {
        e.now_view(now).expect("an open prediction").progress
    }

    fn check_outcomes(outcomes: &[String]) {
        assert!(
            (OUTCOMES_MIN..=OUTCOMES_MAX).contains(&outcomes.len()),
            "{outcomes:?}"
        );
        for o in outcomes {
            assert!(o.chars().count() <= OUTCOME_MAX, "{o}");
        }
        let mut lower: Vec<String> = outcomes.iter().map(|o| o.to_lowercase()).collect();
        lower.sort();
        lower.dedup();
        assert_eq!(lower.len(), outcomes.len(), "{outcomes:?}");
    }

    #[test]
    fn key_item_soon_yes_on_key_item() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        let got = room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 2,
                replayed: false,
            },
            1,
        );
        assert_eq!(got, vec![resolve("o0")]);
    }

    #[test]
    fn key_item_soon_no_on_tenth_check() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        for _ in 0..9 {
            assert!(room(&mut e, checked(1), 1).is_empty());
        }
        assert_eq!(room(&mut e, checked(1), 1), vec![resolve("o1")]);
    }

    #[test]
    fn key_item_soon_key_item_from_my_own_slot_counts() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        let got = room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 1,
                replayed: false,
            },
            1,
        );
        assert_eq!(got, vec![resolve("o0")]);
    }

    #[test]
    fn key_item_soon_checks_during_betting_do_not_count() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        bet(&mut e, &cmds, 0);
        assert!(room(&mut e, checked(3), 1).is_empty());
        lock(&mut e, 2);
        assert_eq!(progress(&e, 2), "0 of 10 checks, no key item yet");
    }

    #[test]
    fn key_item_soon_replayed_key_item_is_yes() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        let got = room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 3,
                replayed: true,
            },
            1,
        );
        assert_eq!(got, vec![resolve("o0")]);
    }

    #[test]
    fn key_item_soon_replayed_checks_reaching_target_cancel() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert!(room(&mut e, replayed(3), 1).is_empty());
        assert!(room(&mut e, replayed(3), 1).is_empty());
        assert!(room(&mut e, replayed(3), 1).is_empty());
        assert_eq!(room(&mut e, replayed(1), 1), vec![cancel_p1()]);
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            2,
        );
        assert_eq!(
            last_result(&e),
            "Cancelled: the order of checks during the drop is unknown"
        );
    }

    #[test]
    fn key_item_soon_time_limit_at_thirty_minutes() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert!(e.step(Input::Tick, 1_799_999).is_empty());
        assert_eq!(e.step(Input::Tick, 1_800_000), vec![cancel_p1()]);
    }

    #[test]
    fn key_item_soon_burst_cancels() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert_eq!(room(&mut e, RoomEvent::Burst, 1), vec![cancel_p1()]);
    }

    #[test]
    fn key_item_soon_four_checks_at_once_cancel() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert_eq!(room(&mut e, checked(4), 1), vec![cancel_p1()]);
    }

    #[test]
    fn next_check_settles_each_kind() {
        for (kind, outcome) in [
            (Progression, "o0"),
            (Useful, "o1"),
            (Other, "o2"),
            (Trap, "o3"),
        ] {
            let mut e = ready_engine();
            open(&mut e, NextCheck, 0);
            assert_eq!(
                room(&mut e, RoomEvent::LocationItem { kind }, 1),
                vec![resolve(outcome)]
            );
        }
    }

    #[test]
    fn next_check_replayed_check_cancels() {
        let mut e = ready_engine();
        open(&mut e, NextCheck, 0);
        assert_eq!(room(&mut e, replayed(1), 1), vec![cancel_p1()]);
    }

    #[test]
    fn next_check_ignores_events_during_betting() {
        let mut e = ready_engine();
        let cmds = start(&mut e, NextCheck, 0);
        bet(&mut e, &cmds, 0);
        assert!(room(&mut e, RoomEvent::LocationItem { kind: Trap }, 1).is_empty());
        lock(&mut e, 2);
        assert_eq!(
            room(&mut e, RoomEvent::LocationItem { kind: Trap }, 3),
            vec![resolve("o3")]
        );
    }

    #[test]
    fn who_sends_settles_on_each_player_and_my_own_game() {
        for (sender, outcome) in [(2, "o0"), (3, "o1"), (1, "o2")] {
            let mut e = ready_engine();
            open(&mut e, WhoSends, 0);
            let got = room(
                &mut e,
                RoomEvent::Received {
                    kind: Progression,
                    sender,
                    replayed: false,
                },
                1,
            );
            assert_eq!(got, vec![resolve(outcome)]);
        }
    }

    #[test]
    fn who_sends_late_joiner_cancels() {
        let mut e = ready_engine();
        open(&mut e, WhoSends, 0);
        let got = room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 9,
                replayed: false,
            },
            1,
        );
        assert_eq!(got, vec![cancel_p1()]);
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            2,
        );
        assert_eq!(
            last_result(&e),
            "Cancelled: the sender wasn't one of the outcomes"
        );
    }

    #[test]
    fn who_sends_ignores_non_key_items() {
        let mut e = ready_engine();
        open(&mut e, WhoSends, 0);
        assert!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Useful,
                    sender: 2,
                    replayed: false
                },
                1
            )
            .is_empty()
        );
        assert!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Trap,
                    sender: 9,
                    replayed: false
                },
                1
            )
            .is_empty()
        );
        assert_eq!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Progression,
                    sender: 2,
                    replayed: false
                },
                2
            ),
            vec![resolve("o0")]
        );
    }

    #[test]
    fn who_sends_burst_does_not_cancel() {
        let mut e = ready_engine();
        open(&mut e, WhoSends, 0);
        assert!(room(&mut e, RoomEvent::Burst, 1).is_empty());
        assert!(room(&mut e, checked(5), 1).is_empty());
        assert_eq!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Progression,
                    sender: 2,
                    replayed: false
                },
                2
            ),
            vec![resolve("o0")]
        );
    }

    #[test]
    fn who_sends_needs_one_to_nine_other_players() {
        let mut none = engine_with(PredictionSettings::default(), &[]);
        assert!(start(&mut none, WhoSends, 0).is_empty());
        assert_eq!(
            none.notice(),
            Some("Needs 1 to 9 other players in the room.".to_string())
        );

        let others: Vec<(i64, String)> = (0..10).map(|i| (i + 2, format!("P{i}"))).collect();
        let mut ten = Engine::new(PredictionSettings::default(), BTreeSet::new(), false);
        ten.step(Input::Twitch(TwitchInput::Ready(true)), 0);
        ten.step(
            Input::Link(RoomLink::Connected {
                room: "r".into(),
                own_slot: 1,
                others,
            }),
            0,
        );
        ten.step(Input::Stuck(StuckReading::Full), 0);
        assert!(start(&mut ten, WhoSends, 0).is_empty());
        assert_eq!(
            ten.notice(),
            Some("Needs 1 to 9 other players in the room.".to_string())
        );
    }

    #[test]
    fn pace_default_ranges_without_history() {
        let mut e = ready_engine();
        let cmds = start(&mut e, Pace, 0);
        assert_eq!(outcomes_of(&cmds), vec!["0–4", "5–9", "10–14", "15+"]);
    }

    #[test]
    fn pace_settles_on_the_range_containing_the_count_at_fifteen_minutes() {
        let mut e = ready_engine();
        open(&mut e, Pace, 0);
        room(&mut e, checked(3), 1);
        room(&mut e, checked(3), 2);
        assert!(e.step(Input::Tick, 899_999).is_empty());
        assert_eq!(e.step(Input::Tick, 900_000), vec![resolve("o1")]);
    }

    #[test]
    fn pace_room_gone_at_fifteen_minutes_cancels() {
        let mut e = ready_engine();
        open(&mut e, Pace, 0);
        e.step(Input::Link(RoomLink::Reconnecting), 840_000);
        assert_eq!(e.step(Input::Tick, 900_000), vec![cancel_p1()]);
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            900_001,
        );
        assert_eq!(
            last_result(&e),
            "Cancelled: the room was gone when time ran out"
        );
    }

    #[test]
    fn pace_ranges_come_from_the_checks_in_the_last_fifteen_minutes() {
        let mut e = ready_engine();
        room(&mut e, checked(3), 0);
        room(&mut e, checked(3), 500_000);
        room(&mut e, checked(3), 600_000);
        let cmds = start(&mut e, Pace, 1_000_000);
        assert_eq!(outcomes_of(&cmds), vec!["0–3", "4–7", "8–11", "12+"]);
    }

    #[test]
    fn unstuck_under_five_minutes() {
        let mut e = ready_engine();
        open(&mut e, Unstuck, 0);
        let got = stuck(&mut e, StuckReading::Clear(ClearReason::Reachable), 299_999);
        assert_eq!(got, vec![resolve("o0")]);
    }

    #[test]
    fn unstuck_five_to_fifteen_at_exactly_five_minutes() {
        let mut e = ready_engine();
        open(&mut e, Unstuck, 0);
        let got = stuck(&mut e, StuckReading::Clear(ClearReason::Reachable), 300_000);
        assert_eq!(got, vec![resolve("o1")]);
    }

    #[test]
    fn unstuck_over_fifteen_minutes_without_a_clear() {
        let mut e = ready_engine();
        open(&mut e, Unstuck, 0);
        assert_eq!(e.step(Input::Tick, 900_000), vec![resolve("o2")]);
    }

    #[test]
    fn unstuck_not_real_clear_cancels() {
        let mut e = ready_engine();
        open(&mut e, Unstuck, 0);
        let got = stuck(&mut e, StuckReading::Clear(ClearReason::NotReal), 1_000);
        assert_eq!(got, vec![cancel_p1()]);
    }

    #[test]
    fn unstuck_clear_during_betting_cancels() {
        let mut e = ready_engine();
        let cmds = start(&mut e, Unstuck, 0);
        bet(&mut e, &cmds, 0);
        let got = stuck(&mut e, StuckReading::Clear(ClearReason::Reachable), 10);
        assert_eq!(got, vec![cancel_p1()]);
    }

    #[test]
    fn unstuck_room_drop_cancels_at_once() {
        let mut e = ready_engine();
        open(&mut e, Unstuck, 0);
        assert_eq!(
            e.step(Input::Link(RoomLink::Reconnecting), 10),
            vec![cancel_p1()]
        );
    }

    #[test]
    fn unstuck_offered_only_while_the_meter_is_full() {
        let mut e = ready_engine();
        stuck(&mut e, StuckReading::Clear(ClearReason::NotReal), 0);
        assert!(start(&mut e, Unstuck, 0).is_empty());
        assert_eq!(
            e.notice(),
            Some("Only while the stuck meter is full.".to_string())
        );
        let unstuck = e
            .questions(None, 0)
            .into_iter()
            .find(|q| q.question == Unstuck)
            .unwrap();
        assert!(!unstuck.can_start);
    }

    #[test]
    fn room_drop_within_two_minutes_carries_on() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        e.step(Input::Link(RoomLink::Reconnecting), 1_000);
        assert!(
            e.step(Input::Link(link(&[(2, "Mara"), (3, "Sam")])), 60_000)
                .is_empty()
        );
        assert!(e.step(Input::Tick, 61_000).is_empty());
        let got = room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 2,
                replayed: false,
            },
            62_000,
        );
        assert_eq!(got, vec![resolve("o0")]);
    }

    #[test]
    fn room_drop_past_two_minutes_cancels() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        e.step(Input::Link(RoomLink::Reconnecting), 1_000);
        assert_eq!(e.step(Input::Tick, 121_000), vec![cancel_p1()]);
    }

    #[test]
    fn room_leaving_on_purpose_cancels_at_once() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert_eq!(e.step(Input::Link(RoomLink::Gone), 500), vec![cancel_p1()]);
    }

    #[test]
    fn room_joining_another_room_cancels() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        let other = RoomLink::Connected {
            room: "other".into(),
            own_slot: 1,
            others: vec![],
        };
        assert_eq!(e.step(Input::Link(other), 500), vec![cancel_p1()]);
    }

    #[test]
    fn room_lock_while_reconnecting_cancels() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        bet(&mut e, &cmds, 0);
        e.step(Input::Link(RoomLink::Reconnecting), 10);
        assert_eq!(lock(&mut e, 20), vec![cancel_p1()]);
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            21,
        );
        assert_eq!(
            last_result(&e),
            "Cancelled: betting locked while the room was gone"
        );
    }

    #[test]
    fn twitch_streamer_cancel_is_recorded_once_twitch_confirms() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert_eq!(e.step(Input::Cancel, 10), vec![cancel_p1()]);
        assert!(
            twitch(
                &mut e,
                TwitchInput::EndDone {
                    id: "p1".to_string()
                },
                11
            )
            .is_empty()
        );
        assert_eq!(last_result(&e), "Cancelled: cancelled by the streamer");
    }

    #[test]
    fn twitch_moderator_resolve_and_cancel_need_no_command() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert!(
            twitch(
                &mut e,
                TwitchInput::Ended {
                    id: "p1".to_string(),
                    resolved: true
                },
                10
            )
            .is_empty()
        );
        assert_eq!(last_result(&e), "Settled by hand at Twitch");
        assert_eq!(e.open_id(), None);

        open(&mut e, KeyItemSoon, 20);
        assert!(
            twitch(
                &mut e,
                TwitchInput::Ended {
                    id: "p1".to_string(),
                    resolved: false
                },
                30
            )
            .is_empty()
        );
        assert_eq!(last_result(&e), "Cancelled by hand at Twitch");
    }

    #[test]
    fn twitch_foreign_prediction_blocks_start_until_it_ends() {
        let mut e = ready_engine();
        assert!(
            twitch(
                &mut e,
                TwitchInput::Began {
                    id: "x9".to_string()
                },
                0
            )
            .is_empty()
        );
        assert!(start(&mut e, KeyItemSoon, 1).is_empty());
        assert_eq!(
            e.notice(),
            Some("A prediction is already running.".to_string())
        );

        assert!(
            twitch(
                &mut e,
                TwitchInput::Ended {
                    id: "x9".to_string(),
                    resolved: true
                },
                2
            )
            .is_empty()
        );
        assert!(matches!(
            start(&mut e, KeyItemSoon, 3).as_slice(),
            [Command::Create { .. }]
        ));
    }

    #[test]
    fn twitch_began_before_created_is_not_foreign() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        assert!(
            twitch(
                &mut e,
                TwitchInput::Began {
                    id: "p1".to_string()
                },
                1
            )
            .is_empty()
        );
        bet(&mut e, &cmds, 2);
        lock(&mut e, 3);
        assert_eq!(e.open_id(), Some("p1".to_string()));
        assert!(
            twitch(
                &mut e,
                TwitchInput::Ended {
                    id: "p1".to_string(),
                    resolved: true
                },
                4
            )
            .is_empty()
        );
        assert!(matches!(
            start(&mut e, KeyItemSoon, 5).as_slice(),
            [Command::Create { .. }]
        ));
    }

    #[test]
    fn twitch_own_prediction_seen_by_resync_before_created_is_not_foreign() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        // The resync read returns our own prediction before the Created reply arrives.
        twitch(
            &mut e,
            TwitchInput::Current(Some(("p1".to_string(), PredictionStatus::Active))),
            1,
        );
        bet(&mut e, &cmds, 2);
        lock(&mut e, 3);
        end_by_streamer(&mut e, 4);
        assert!(matches!(
            start(&mut e, KeyItemSoon, 5).as_slice(),
            [Command::Create { .. }]
        ));
    }

    #[test]
    fn twitch_refused_create_sets_notice_and_sends_nothing() {
        let mut e = ready_engine();
        start(&mut e, KeyItemSoon, 0);
        let got = twitch(
            &mut e,
            TwitchInput::CreateFailed {
                busy: true,
                message: "busy".into(),
            },
            5,
        );
        assert!(got.is_empty());
        assert_eq!(
            e.notice(),
            Some("Another prediction is already running.".to_string())
        );
        assert!(e.now_view(5).is_none());

        start(&mut e, KeyItemSoon, 6);
        twitch(
            &mut e,
            TwitchInput::CreateFailed {
                busy: false,
                message: "Twitch said no".into(),
            },
            7,
        );
        assert_eq!(
            e.notice(),
            Some("Twitch didn't open the prediction: Twitch said no".to_string())
        );
    }

    #[test]
    fn twitch_created_after_quit_sends_cancel() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        assert!(e.step(Input::Quit, 1).is_empty());
        assert_eq!(twitch_created(&mut e, &cmds, 2), vec![cancel_p1()]);
    }

    fn twitch_created(e: &mut Engine, cmds: &[Command], now: i64) -> Vec<Command> {
        let n = outcomes_of(cmds).len();
        let outcome_ids = (0..n).map(|i| format!("o{i}")).collect();
        twitch(
            e,
            TwitchInput::Created {
                id: "p1".to_string(),
                outcome_ids,
            },
            now,
        )
    }

    #[test]
    fn twitch_created_without_a_start_sends_cancel() {
        let mut e = ready_engine();
        let got = twitch(
            &mut e,
            TwitchInput::Created {
                id: "zz".into(),
                outcome_ids: vec![],
            },
            0,
        );
        assert_eq!(got, vec![Command::Cancel { id: "zz".into() }]);
    }

    #[test]
    fn twitch_end_failed_on_resolve_falls_back_to_cancel() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert_eq!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Progression,
                    sender: 2,
                    replayed: false
                },
                1
            ),
            vec![resolve("o0")]
        );
        let got = twitch(
            &mut e,
            TwitchInput::EndFailed {
                id: "p1".to_string(),
                signed_out: false,
            },
            2,
        );
        assert_eq!(got, vec![cancel_p1()]);
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            3,
        );
        assert_eq!(last_result(&e), "Cancelled: Twitch refused the result");
    }

    #[test]
    fn twitch_ending_resends_after_thirty_seconds() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        room(
            &mut e,
            RoomEvent::Received {
                kind: Progression,
                sender: 2,
                replayed: false,
            },
            1_000,
        );
        assert!(e.step(Input::Tick, 30_999).is_empty());
        assert_eq!(e.step(Input::Tick, 31_000), vec![resolve("o0")]);
    }

    #[test]
    fn twitch_never_sends_a_command_for_a_foreign_id() {
        let mut e = ready_engine();
        twitch(
            &mut e,
            TwitchInput::Began {
                id: "x9".to_string(),
            },
            0,
        );
        assert!(
            twitch(
                &mut e,
                TwitchInput::Locked {
                    id: "x9".to_string()
                },
                1
            )
            .is_empty()
        );
        assert!(
            twitch(
                &mut e,
                TwitchInput::Ended {
                    id: "x9".to_string(),
                    resolved: true
                },
                2
            )
            .is_empty()
        );
        assert!(
            twitch(
                &mut e,
                TwitchInput::EndDone {
                    id: "x9".to_string()
                },
                3
            )
            .is_empty()
        );
    }

    #[test]
    fn twitch_current_locked_while_betting_cancels() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        bet(&mut e, &cmds, 0);
        let got = twitch(
            &mut e,
            TwitchInput::Current(Some(("p1".into(), PredictionStatus::Locked))),
            5,
        );
        assert_eq!(got, vec![cancel_p1()]);
    }

    #[test]
    fn twitch_current_about_another_prediction_leaves_ours_alone() {
        let mut e = ready_engine();
        let cmds = start(&mut e, KeyItemSoon, 0);
        bet(&mut e, &cmds, 0);
        assert!(twitch(&mut e, TwitchInput::Current(None), 10).is_empty());
        assert_eq!(e.open_id(), Some("p1".to_string()));
        assert!(e.recent().is_empty());
        assert!(
            twitch(
                &mut e,
                TwitchInput::Current(Some(("old".into(), PredictionStatus::Resolved))),
                11
            )
            .is_empty()
        );
        assert_eq!(e.open_id(), Some("p1".to_string()));
        assert!(e.recent().is_empty());
        assert!(
            twitch(
                &mut e,
                TwitchInput::Current(Some(("x".into(), PredictionStatus::Active))),
                12
            )
            .is_empty()
        );
        assert_eq!(
            e.why_not(KeyItemSoon),
            Some("A prediction is already running.".to_string())
        );
    }

    #[test]
    fn twitch_current_of_ours_resolved_finishes_it() {
        let mut e = ready_engine();
        open(&mut e, KeyItemSoon, 0);
        assert!(
            twitch(
                &mut e,
                TwitchInput::Current(Some(("p1".into(), PredictionStatus::Resolved))),
                10
            )
            .is_empty()
        );
        assert_eq!(e.open_id(), None);
        assert_eq!(last_result(&e), "Settled by hand at Twitch");
    }

    #[test]
    fn auto_start_is_off_by_default() {
        let mut e = ready_engine();
        assert!(e.auto().is_empty());
        assert!(e.step(Input::Tick, 1_000_000).is_empty());
    }

    #[test]
    fn auto_start_waits_the_gap_after_connecting_and_after_each_end() {
        let mut e = ready_engine();
        e.step(Input::Auto(KeyItemSoon, true), 0);
        assert!(e.step(Input::Tick, 119_999).is_empty());
        let created = e.step(Input::Tick, 120_000);
        assert_eq!(outcomes_of(&created), vec!["Yes", "No"]);
        bet(&mut e, &created, 120_000);
        lock(&mut e, 120_000);
        assert_eq!(
            room(
                &mut e,
                RoomEvent::Received {
                    kind: Progression,
                    sender: 2,
                    replayed: false
                },
                130_000
            ),
            vec![resolve("o0")]
        );
        twitch(
            &mut e,
            TwitchInput::EndDone {
                id: "p1".to_string(),
            },
            131_000,
        );
        assert!(e.step(Input::Tick, 250_999).is_empty());
        assert!(matches!(
            e.step(Input::Tick, 251_000).as_slice(),
            [Command::Create { .. }]
        ));
    }

    #[test]
    fn auto_start_rotation_skips_ineligible_and_disabled_questions() {
        let mut e = ready_engine();
        stuck(&mut e, StuckReading::Clear(ClearReason::NotReal), 0);
        e.step(Input::Auto(NextCheck, true), 0);
        e.step(Input::Auto(Unstuck, true), 0);

        let first = e.step(Input::Tick, 120_000);
        assert_eq!(outcomes_of(&first).len(), 4);
        assert!(matches!(
            &first[0],
            Command::Create {
                question: NextCheck,
                ..
            }
        ));
        bet(&mut e, &first, 120_000);
        lock(&mut e, 120_000);
        end_by_streamer(&mut e, 121_000);

        let second = e.step(Input::Tick, 241_000);
        assert!(matches!(
            second.as_slice(),
            [Command::Create {
                question: NextCheck,
                ..
            }]
        ));
    }

    #[test]
    fn auto_start_pause_stops_it_without_cancelling() {
        let mut e = ready_engine();
        e.step(Input::Auto(NextCheck, true), 0);
        open(&mut e, KeyItemSoon, 0);
        assert!(e.step(Input::Pause(true), 10).is_empty());
        assert!(e.step(Input::Tick, 200_000).is_empty());
        assert_eq!(e.open_id(), Some("p1".to_string()));
        end_by_streamer(&mut e, 300_000);
        assert!(e.step(Input::Tick, 500_000).is_empty());
        assert!(e.paused());
        e.step(Input::Pause(false), 500_000);
        assert!(matches!(
            e.step(Input::Tick, 500_000).as_slice(),
            [Command::Create {
                question: NextCheck,
                ..
            }]
        ));
    }

    #[test]
    fn auto_start_manual_start_leaves_rotation_unchanged() {
        let mut e = ready_engine();
        e.step(Input::Auto(KeyItemSoon, true), 0);
        e.step(Input::Auto(NextCheck, true), 0);
        let first = e.step(Input::Tick, 120_000);
        assert!(matches!(
            first.as_slice(),
            [Command::Create {
                question: KeyItemSoon,
                ..
            }]
        ));
        bet(&mut e, &first, 120_000);
        lock(&mut e, 120_000);
        end_by_streamer(&mut e, 121_000);

        let manual = start(&mut e, Pace, 122_000);
        bet(&mut e, &manual, 122_000);
        lock(&mut e, 122_000);
        end_by_streamer(&mut e, 123_000);

        let next = e.step(Input::Tick, 243_000);
        assert!(matches!(
            next.as_slice(),
            [Command::Create {
                question: NextCheck,
                ..
            }]
        ));
    }

    #[test]
    fn settings_are_clamped() {
        let s = PredictionSettings {
            window_seconds: 1000,
            gap_seconds: 9999,
            check_count: 1,
        };
        let e = Engine::new(s, BTreeSet::new(), false);
        assert_eq!(
            e.settings(),
            PredictionSettings {
                window_seconds: 300,
                gap_seconds: 1800,
                check_count: 3
            }
        );
    }

    #[test]
    fn limits_hold_for_every_question_and_check_count() {
        for check_count in [3u32, 30] {
            for q in ALL {
                let settings = PredictionSettings {
                    check_count,
                    ..PredictionSettings::default()
                };
                let mut e = engine_with(settings, &[(2, "Mara"), (3, "Sam")]);
                match start(&mut e, q, 0).as_slice() {
                    [
                        Command::Create {
                            title, outcomes, ..
                        },
                    ] => {
                        assert!(title.chars().count() <= TITLE_MAX, "{title}");
                        check_outcomes(outcomes);
                    }
                    other => panic!("expected a create for {q:?}, got {other:?}"),
                }
            }
        }
    }

    #[test]
    fn limits_hold_for_awkward_who_sends_names() {
        let long: Vec<String> = (0..9)
            .map(|i| format!("{}{:010}", "a".repeat(30), i))
            .collect();
        check_outcomes(&who_sends_outcomes(&long));

        let names = vec![
            "My own game".to_string(),
            "🎮".repeat(30),
            "Mara".to_string(),
            "mara".to_string(),
            "MARA".to_string(),
        ];
        check_outcomes(&who_sends_outcomes(&names));

        let same =
            who_sends_outcomes(&["Mara".to_string(), "mara".to_string(), "MARA".to_string()]);
        assert_eq!(same, vec!["Mara", "mara 2", "MARA 3", "My own game"]);
    }

    #[test]
    fn pace_ranges_cover_every_count_exactly_once() {
        let histories = std::iter::once(None).chain((0..=200).map(Some));
        for history in histories {
            let ranges = pace_ranges(history);
            for count in 0..=500usize {
                let hits = ranges
                    .iter()
                    .filter(|(lo, hi, _)| count >= *lo && hi.is_none_or(|hi| count <= hi))
                    .count();
                assert_eq!(hits, 1, "count {count}, history {history:?}");
            }
        }
    }
}
