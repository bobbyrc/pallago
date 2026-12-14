//! flows: games pallago remembers, and the operation that starts one: shuffle, host on this
//! computer, set up, launch, each step reported as an `Event::Start`. A child of `app`, so it
//! shares `Inner`.

use super::{App, Inner, JOIN_POLL, lock, now_ms};
use crate::api::{
    ConnectionStatus, Event, GameDetails, GameStart, HostPhase, HostPlayer, HostRoute, HostedGame,
    InGameStep, RecipeStatus, SavedGame, StartAsk, StartFix, StartStep, StartStepView, StartView,
    StepState,
};
use crate::catalog;
use crate::games::{self, GameRecord};
use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::Path;
use tokio::sync::oneshot;
use uuid::Uuid;

/// A remembered game whose shuffled game is gone: shuffling again would lose its progress.
pub(super) const FILES_MISSING: &str = "This game's files are missing from this computer.";

/// Words the main path never shows (the Archipelago words live under Details).
const JARGON: [&str; 12] = [
    "yaml", "room", "rooms", "slot", "slots", "seed", "seeds", "patch", "patches", "host", "hosts",
    "hosting",
];

/// The cause a failed step shows. Messages from the helper, a join or a launch can carry
/// Archipelago's words; those become the step's plain sentence, and the original goes to the log.
pub(super) fn plain_cause(step: StartStep, message: &str) -> String {
    let lower = message.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let jargon = words
        .windows(2)
        .any(|w| w[0] == "player" && w[1].starts_with("file"))
        || words.iter().any(|w| JARGON.contains(w));
    if !jargon {
        return message.to_string();
    }
    eprintln!("pallago: a start step failed: {message}");
    match step {
        StartStep::Shuffle => "pallago couldn't shuffle this game.",
        StartStep::Room => "pallago couldn't get the game online.",
        StartStep::SetUp => "pallago couldn't set the game up.",
        StartStep::Launch => "The game couldn't start.",
    }
    .to_string()
}

/// The room port a game is served on when it has never had one.
const ROOM_PORT: u16 = 38281;

/// The start stopped here. Its view already says why, so the run just returns.
struct Halt;

/// What the flows keep in memory between calls.
#[derive(Default)]
pub(super) struct FlowState {
    view: Option<StartView>,
    /// Bumped by every start and cancel: a run whose number is no longer this one stops quietly.
    run: u64,
    /// The question the running start waits on; `game_answer` sends the reply here.
    answer: Option<oneshot::Sender<bool>>,
    /// The game whose room this computer's host serves.
    hosting: Option<String>,
    /// done/total last saved, so a session change writes games.json only when they change.
    progress: Option<(usize, usize)>,
}

fn step(which: StartStep, title: String, detail: &str) -> StartStepView {
    StartStepView {
        step: which,
        title,
        detail: detail.to_string(),
        state: StepState::Waiting,
        fix: None,
    }
}

fn new_view(record: &GameRecord) -> StartView {
    let game = &record.game;
    let set_up = match record.start {
        GameStart::Recipe { .. } => {
            format!("Adding what {game} needs to connect. Remove setup puts it all back.")
        }
        GameStart::Rom => "Checking RetroArch, its core and your ROM".to_string(),
    };
    StartView {
        game_id: record.id.clone(),
        game: game.clone(),
        steps: vec![
            step(
                StartStep::Shuffle,
                "Shuffling your game".into(),
                "Deciding where every item is hidden",
            ),
            step(
                StartStep::Room,
                "Getting your game online".into(),
                "On this computer. Nothing to sign up for.",
            ),
            step(StartStep::SetUp, format!("Setting up {game}"), &set_up),
            step(
                StartStep::Launch,
                format!("Launching {game}"),
                "pallago opens it for you.",
            ),
        ],
        ask: None,
        running: true,
        done: false,
        details: None,
        in_game: None,
    }
}

fn set_step(view: &mut StartView, which: StartStep, state: StepState, fix: Option<StartFix>) {
    if let Some(s) = view.steps.iter_mut().find(|s| s.step == which) {
        s.state = state;
        s.fix = fix;
    }
}

fn set_detail(view: &mut StartView, which: StartStep, detail: String) {
    if let Some(s) = view.steps.iter_mut().find(|s| s.step == which) {
        s.detail = detail;
    }
}

impl Inner {
    fn load_games(&self) -> Vec<GameRecord> {
        games::load(&self.data_dir.join("games.json"))
    }

    /// Loads games.json, lets `change` edit it and saves it. The flows lock is held throughout,
    /// so two writers cannot interleave.
    fn edit_games(&self, change: impl FnOnce(&mut Vec<GameRecord>)) -> io::Result<()> {
        let _writing = lock(&self.flows);
        let path = self.data_dir.join("games.json");
        let mut list = games::load_for_edit(&path)?;
        change(&mut list);
        games::save(&path, &list)
    }

    fn edit_game(&self, id: &str, change: impl FnOnce(&mut GameRecord)) -> io::Result<()> {
        self.edit_games(|list| {
            if let Some(game) = list.iter_mut().find(|g| g.id == id) {
                change(game);
            }
        })
    }

    /// Changes the flows while run `mine` is still current, then tells the screens. False, and
    /// nothing changes, once the run is cancelled or replaced.
    fn flows_edit(&self, mine: u64, change: impl FnOnce(&mut FlowState)) -> bool {
        let view = {
            let mut flows = lock(&self.flows);
            if flows.run != mine {
                return false;
            }
            change(&mut flows);
            flows.view.clone()
        };
        if let Some(view) = view {
            self.sink.emit(Event::Start(view));
        }
        true
    }

    fn flows_view(&self, mine: u64, change: impl FnOnce(&mut StartView)) -> bool {
        self.flows_edit(mine, |flows| {
            if let Some(view) = flows.view.as_mut() {
                change(view);
            }
        })
    }

    fn flows_live(&self, mine: u64) -> Result<(), Halt> {
        if lock(&self.flows).run == mine {
            Ok(())
        } else {
            Err(Halt)
        }
    }

    /// Keeps the hosted game's checks count current in games.json, once it changes.
    pub(super) fn flows_session_changed(&self) {
        let Some(id) = lock(&self.flows).hosting.clone() else {
            return;
        };
        let counts = {
            let state = lock(&self.store);
            matches!(state.status, ConnectionStatus::Connected).then(|| {
                (
                    state.done_count(),
                    state.total_count(),
                    state.slot_name.clone(),
                )
            })
        };
        let Some((done, total, slot)) = counts else {
            return;
        };
        if lock(&self.flows).progress == Some((done, total)) {
            return;
        }
        let name = self
            .load_games()
            .into_iter()
            .find(|g| g.id == id)
            .map(|g| g.name);
        if name.as_deref() != Some(slot.as_str()) {
            return;
        }
        lock(&self.flows).progress = Some((done, total));
        if let Err(e) = self.edit_game(&id, |g| {
            g.done = done;
            g.total = total;
        }) {
            eprintln!("pallago: couldn't save the game's progress: {e}");
        }
    }
}

impl App {
    pub(super) async fn flows_games(&self) -> Vec<SavedGame> {
        let running = lock(&self.inner.flows)
            .view
            .as_ref()
            .filter(|v| v.running)
            .map(|v| v.game_id.clone());
        games::sorted(self.inner.load_games())
            .iter()
            .map(|g| g.view(running.as_deref() == Some(g.id.as_str())))
            .collect()
    }

    pub(super) async fn flows_game_new(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
    ) -> Result<SavedGame, String> {
        if lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running)
        {
            return Err("pallago is already starting a game.".into());
        }
        if let Some(problem) = catalog::player_name_problem(&name) {
            return Err(problem);
        }
        let id = Uuid::new_v4().simple().to_string()[..12].to_string();
        let (yaml, _) = self.inner.render_player_file(&game, &name, &values).await?;
        let folder = games::folder(&self.inner.data_dir, &id)?;
        fs::create_dir_all(&folder)
            .and_then(|_| fs::write(folder.join("player.yaml"), yaml))
            .map_err(|e| format!("Couldn't save the game's settings: {e}"))?;
        let record = GameRecord {
            id: id.clone(),
            game,
            start: recipe.map_or(GameStart::Rom, |recipe| GameStart::Recipe { id: recipe }),
            name,
            created_ms: now_ms(),
            played_ms: None,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
        };
        let saved = record.clone();
        self.inner
            .edit_games(|list| list.push(saved))
            .map_err(|e| format!("Couldn't save the game: {e}"))?;
        self.flows_game_start(id).await?;
        Ok(record.view(true))
    }

    pub(super) async fn flows_game_start(&self, id: String) -> Result<(), String> {
        let (mine, view) = {
            let mut flows = lock(&self.inner.flows);
            if let Some(view) = flows.view.as_ref().filter(|v| v.running) {
                return if view.game_id == id {
                    Ok(())
                } else {
                    Err("pallago is already starting a game.".into())
                };
            }
            let record = self
                .inner
                .load_games()
                .into_iter()
                .find(|g| g.id == id)
                .ok_or_else(|| "pallago doesn't remember that game.".to_string())?;
            flows.run += 1;
            let view = new_view(&record);
            flows.view = Some(view.clone());
            (flows.run, view)
        };
        self.inner.sink.emit(Event::Start(view));
        let app = self.clone();
        tokio::spawn(async move {
            let _ = app.flows_steps(&id, mine).await;
        });
        Ok(())
    }

    pub(super) async fn flows_game_answer(&self, yes: bool) {
        let reply = lock(&self.inner.flows).answer.take();
        if let Some(reply) = reply {
            let _ = reply.send(yes);
        }
    }

    pub(super) async fn flows_game_cancel(&self) {
        let (view, stop_host) = {
            let mut flows = lock(&self.inner.flows);
            if !flows.view.as_ref().is_some_and(|v| v.running) {
                return;
            }
            flows.run += 1;
            if let Some(reply) = flows.answer.take() {
                let _ = reply.send(false);
            }
            let Some(view) = flows.view.as_mut() else {
                return;
            };
            let stop_host = view.steps.iter().any(|s| {
                s.state == StepState::Running
                    && matches!(s.step, StartStep::Shuffle | StartStep::Room)
            });
            view.running = false;
            view.ask = None;
            for s in view
                .steps
                .iter_mut()
                .filter(|s| s.state == StepState::Running)
            {
                s.state = StepState::Waiting;
            }
            (view.clone(), stop_host)
        };
        self.inner.sink.emit(Event::Start(view));
        if stop_host {
            // Reset, not stop: the players this start added would make the next start ask
            // about "another game".
            self.inner.host.reset();
        }
    }

    pub(super) async fn flows_game_forget(&self, id: String) -> Result<(), String> {
        // Checked first: an id we do not remember must never reach the folder delete below.
        if !self.inner.load_games().iter().any(|g| g.id == id) {
            return Err("pallago doesn't remember that game.".into());
        }
        let folder = games::folder(&self.inner.data_dir, &id)?;
        let starting = lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running && v.game_id == id);
        if starting {
            return Err("That game is starting. Stop it first.".into());
        }
        let was_hosting = {
            let mut flows = lock(&self.inner.flows);
            if flows.hosting.as_deref() == Some(id.as_str()) {
                flows.hosting = None;
                true
            } else {
                false
            }
        };
        if was_hosting {
            self.inner.host.stop();
        }
        self.inner
            .edit_games(|list| list.retain(|g| g.id != id))
            .map_err(|e| format!("Couldn't forget the game: {e}"))?;
        // The record is already gone, so a folder left behind is only clutter.
        let _ = fs::remove_dir_all(folder);
        Ok(())
    }

    pub(super) async fn flows_game_start_view(&self) -> Option<StartView> {
        lock(&self.inner.flows).view.clone()
    }

    pub(super) async fn flows_game_save_settings(
        &self,
        id: String,
        path: String,
    ) -> Result<(), String> {
        if !self.inner.load_games().iter().any(|g| g.id == id) {
            return Err("pallago doesn't remember that game.".into());
        }
        let source = games::folder(&self.inner.data_dir, &id)?.join("player.yaml");
        fs::copy(source, &path)
            .map(|_| ())
            .map_err(|e| format!("Couldn't save the file: {e}"))
    }

    /// The whole start of game `id` as run `mine`. Stops at the first failed step; the view
    /// already says how it stopped by then.
    async fn flows_steps(&self, id: &str, mine: u64) -> Result<(), Halt> {
        let Some(mut record) = self.inner.load_games().into_iter().find(|g| g.id == id) else {
            self.inner.flows_view(mine, |v| v.running = false);
            return Err(Halt);
        };
        let folder = match games::folder(&self.inner.data_dir, id) {
            Ok(folder) => folder,
            Err(message) => {
                return Err(self.flows_fail(mine, StartStep::Shuffle, message, StartFix::Forget));
            }
        };
        let yaml = folder.join("player.yaml");

        // Only one game is hosted here at a time: ask before stopping another's room.
        let hosting = lock(&self.inner.flows).hosting.clone();
        let hv = self.inner.host.view();
        let ours = match &hv.phase {
            HostPhase::Hosted { game } if hosting.as_deref() == Some(id) => Some(game.clone()),
            _ => None,
        };
        let busy = matches!(
            hv.phase,
            HostPhase::Hosted { .. } | HostPhase::Creating { .. } | HostPhase::Reading
        );
        if ours.is_none() && (hv.busy || busy || !hv.players.is_empty()) {
            let other = hosting
                .as_deref()
                .and_then(|other| self.inner.load_games().into_iter().find(|g| g.id == other))
                .map(|g| g.game);
            let message = match other {
                Some(title) => {
                    format!(
                        "{title}'s game is running on this computer. Stop it and start this one?"
                    )
                }
                None => "Another game is running on this computer. Stop it and start this one?"
                    .to_string(),
            };
            self.flows_ask(mine, StartAsk::Replace { message }).await?;
            self.inner.host.reset();
            self.inner.flows_edit(mine, |flows| flows.hosting = None);
        }

        let hosted = match ours {
            Some(game) => {
                self.inner.flows_view(mine, |v| {
                    set_step(v, StartStep::Shuffle, StepState::Done, None);
                    set_step(v, StartStep::Room, StepState::Done, None);
                });
                game
            }
            None => {
                self.flows_host(id, mine, &mut record, &folder, &yaml)
                    .await?
            }
        };

        // The tracker joins the room once, as the player; later steps find it already there.
        let address = hosted.join_address.clone();
        let password = record.password.clone();
        let seed = record.zip.as_deref().map(games::seed).unwrap_or_default();
        let details = GameDetails {
            address: address.clone(),
            slot: record.name.clone(),
            password: password.clone(),
            seed,
        };
        self.inner.flows_view(mine, |v| v.details = Some(details));
        let join = (self.inner.join_fn())(
            address.clone(),
            record.name.clone(),
            (!password.is_empty()).then(|| password.clone()),
        );
        let error = join.await;
        self.inner.flows_live(mine)?;
        if let Some(message) = error {
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Room, StepState::Done, None)
        });

        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::SetUp, StepState::Running, None)
        });
        match record.start.clone() {
            GameStart::Rom => {
                self.flows_rom(mine, &record, &folder, &address, &password)
                    .await?
            }
            GameStart::Recipe { id: recipe } => {
                self.flows_recipe_set_up(mine, &recipe, &record.game)
                    .await?
            }
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::SetUp, StepState::Done, None)
        });

        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Launch, StepState::Running, None)
        });
        match record.start.clone() {
            GameStart::Rom => {
                self.inner.start_play().await;
                self.inner.flows_live(mine)?;
                let steps = self.inner.supervisor.steps();
                let failed = steps.iter().take(3).find_map(|s| match s {
                    StepState::Failed { message } => Some(message.clone()),
                    _ => None,
                });
                if let Some(message) = failed {
                    return Err(self.flows_fail(mine, StartStep::Launch, message, StartFix::Retry));
                }
                if !steps.iter().take(3).any(|s| *s == StepState::Done) {
                    let message = format!("{} couldn't start.", record.game);
                    return Err(self.flows_fail(mine, StartStep::Launch, message, StartFix::Retry));
                }
            }
            GameStart::Recipe { id: recipe } => {
                let started = self
                    .recipe_start(
                        recipe,
                        address.clone(),
                        record.name.clone(),
                        password.clone(),
                    )
                    .await;
                match started {
                    Err(message) => {
                        return Err(self.flows_fail(
                            mine,
                            StartStep::Launch,
                            message,
                            StartFix::Retry,
                        ));
                    }
                    Ok(view) => {
                        self.inner.flows_live(mine)?;
                        if view.manual {
                            let in_game = InGameStep {
                                server: address.clone(),
                                name: record.name.clone(),
                                password: password.clone(),
                                note: view.note,
                            };
                            self.inner.flows_view(mine, |v| v.in_game = Some(in_game));
                        }
                    }
                }
            }
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Launch, StepState::Done, None)
        });

        if let Err(e) = self.inner.edit_game(id, |g| g.played_ms = Some(now_ms())) {
            eprintln!("pallago: couldn't record that the game was played: {e}");
        }
        self.inner.flows_view(mine, |v| {
            v.done = true;
            v.running = false;
        });
        Ok(())
    }

    /// Shuffles the game (unless it was shuffled before) and brings its room up on this
    /// computer. Returns where the tracker joins it.
    async fn flows_host(
        &self,
        id: &str,
        mine: u64,
        record: &mut GameRecord,
        folder: &Path,
        yaml: &Path,
    ) -> Result<HostedGame, Halt> {
        // A game shuffled before is never shuffled again: that would throw its progress away.
        if record.zip.as_ref().is_some_and(|zip| !zip.exists()) {
            let message = FILES_MISSING.to_string();
            return Err(self.flows_fail(mine, StartStep::Shuffle, message, StartFix::Forget));
        }
        let kept = record.zip.clone();
        let mut step = if kept.is_some() {
            StartStep::Room
        } else {
            StartStep::Shuffle
        };
        match kept {
            Some(zip) => {
                self.inner.flows_view(mine, |v| {
                    set_step(v, StartStep::Shuffle, StepState::Done, None);
                    set_step(v, StartStep::Room, StepState::Running, None);
                });
                self.inner.host.reset();
                let player = HostPlayer {
                    id: format!("{}\n{}", yaml.to_string_lossy(), record.name),
                    file: yaml.to_string_lossy().into_owned(),
                    name: record.name.clone(),
                    game: record.game.clone(),
                };
                let (host, password) = (self.inner.host.clone(), record.password.clone());
                let port = record.port.unwrap_or(ROOM_PORT);
                tokio::spawn(async move {
                    host.serve_kept(zip, password, port, vec![player]).await;
                });
            }
            None => {
                self.inner.flows_view(mine, |v| {
                    set_step(v, StartStep::Shuffle, StepState::Running, None)
                });
                self.inner.host.reset();
                self.inner.host.add(vec![yaml.to_path_buf()]).await;
                self.inner.flows_live(mine)?;
                let view = self.inner.host.view();
                if let Some(problem) = view.problems.first() {
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Shuffle,
                        problem.clone(),
                        StartFix::Retry,
                    ));
                }
                if view.players.is_empty() {
                    let message = match view.phase {
                        HostPhase::Failed { message, .. } => message,
                        _ => "Couldn't shuffle the game.".to_string(),
                    };
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Shuffle,
                        message,
                        StartFix::Retry,
                    ));
                }
                let host = self.inner.host.clone();
                let route = HostRoute::ThisComputer {
                    password: record.password.clone(),
                };
                let folder = folder.to_path_buf();
                tokio::spawn(async move {
                    host.create_into(route, folder).await;
                });
            }
        }

        let hosted = loop {
            tokio::time::sleep(JOIN_POLL).await;
            self.inner.flows_live(mine)?;
            if step == StartStep::Shuffle
                && let Some(zip) = self.inner.host.generated()
            {
                let saved = zip.clone();
                if let Err(e) = self.inner.edit_game(id, |g| g.zip = Some(saved)) {
                    let message = format!("Couldn't save the game: {e}");
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Shuffle,
                        message,
                        StartFix::Retry,
                    ));
                }
                record.zip = Some(zip);
                self.inner.flows_view(mine, |v| {
                    set_step(v, StartStep::Shuffle, StepState::Done, None);
                    set_step(v, StartStep::Room, StepState::Running, None);
                });
                step = StartStep::Room;
            }
            match self.inner.host.view().phase {
                HostPhase::Hosted { game } => break game,
                HostPhase::Failed { message, .. } => {
                    return Err(self.flows_fail(mine, step, message, StartFix::Retry));
                }
                HostPhase::Collecting => {
                    let message = "The game stopped before it was up.".to_string();
                    return Err(self.flows_fail(mine, step, message, StartFix::Retry));
                }
                _ => {}
            }
        };

        let Some(port) = hosted
            .join_address
            .rsplit(':')
            .next()
            .and_then(|p| p.parse::<u16>().ok())
        else {
            let message = "pallago couldn't read the port the game is on.".to_string();
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        };
        if record.port.is_some_and(|old| old != port) {
            let moved = format!("It moved to a new address: {}.", hosted.join_address);
            self.inner
                .flows_view(mine, |v| set_detail(v, StartStep::Room, moved));
        }
        if let Err(e) = self.inner.edit_game(id, |g| g.port = Some(port)) {
            let message = format!("Couldn't save the game: {e}");
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        }
        record.port = Some(port);
        let hosting = id.to_string();
        if !self
            .inner
            .flows_edit(mine, |flows| flows.hosting = Some(hosting))
        {
            return Err(Halt);
        }
        Ok(hosted)
    }

    /// The ROM game's patch, opened and pointed at the room, with its checklist met.
    async fn flows_rom(
        &self,
        mine: u64,
        record: &GameRecord,
        folder: &Path,
        address: &str,
        password: &str,
    ) -> Result<(), Halt> {
        let Some(zip) = record.zip.clone() else {
            let message = "pallago lost track of the shuffled game.".to_string();
            return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::Retry));
        };
        let patch = match games::extract_patch(&zip, folder) {
            Ok(patch) => patch,
            Err(message) => {
                return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::Retry));
            }
        };
        let opened = self
            .inner
            .play_open(patch.to_string_lossy().into_owned())
            .await;
        if let Err(message) = opened {
            return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::Retry));
        }
        self.inner.flows_live(mine)?;
        self.inner.set_room_address(address.to_string());
        let password = password.to_string();
        self.inner
            .edit_play(move |open| open.setup.password = password);
        let ready = self.inner.play_view().is_some_and(|view| view.can_play);
        self.inner.flows_live(mine)?;
        if !ready {
            let message = format!("{} needs one more thing before it can start.", record.game);
            return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::Checklist));
        }
        Ok(())
    }

    /// Makes the PC game ready: asks before changing its folder, as the Recipe screen does.
    async fn flows_recipe_set_up(&self, mine: u64, recipe: &str, game: &str) -> Result<(), Halt> {
        let status = self
            .recipe_list()
            .await
            .into_iter()
            .find(|r| r.id == recipe)
            .map(|r| r.status)
            .unwrap_or(RecipeStatus::NotFound);
        self.inner.flows_live(mine)?;
        let fail =
            |message: String, fix: StartFix| self.flows_fail(mine, StartStep::SetUp, message, fix);
        match status {
            RecipeStatus::NotFound => Err(fail(
                format!("pallago couldn't find {game}. Choose its folder."),
                StartFix::ChooseFolder,
            )),
            RecipeStatus::Mismatch { message } => Err(fail(message, StartFix::Retry)),
            RecipeStatus::Unsupported => Err(fail(
                format!("pallago can't set {game} up on this computer yet."),
                StartFix::Retry,
            )),
            RecipeStatus::Ready => Ok(()),
            RecipeStatus::Found | RecipeStatus::SetUpAgain => {
                let plan = match self.recipe_plan(recipe.to_string()).await {
                    Ok(plan) => plan,
                    Err(message) => return Err(fail(message, StartFix::Retry)),
                };
                self.inner.flows_live(mine)?;
                self.flows_ask(mine, StartAsk::Allow { plan }).await?;
                if let Err(message) = self.recipe_set_up(recipe.to_string()).await {
                    return Err(fail(message, StartFix::Retry));
                }
                self.inner.flows_live(mine)?;
                Ok(())
            }
        }
    }

    /// Shows a question on the start and waits for `game_answer`. False stops the start.
    async fn flows_ask(&self, mine: u64, ask: StartAsk) -> Result<(), Halt> {
        let (reply, answer) = oneshot::channel();
        let asked = self.inner.flows_edit(mine, |flows| {
            flows.answer = Some(reply);
            if let Some(view) = flows.view.as_mut() {
                view.ask = Some(ask);
            }
        });
        if !asked {
            return Err(Halt);
        }
        let yes = answer.await.unwrap_or(false);
        self.inner.flows_live(mine)?;
        self.inner.flows_view(mine, |v| v.ask = None);
        if yes {
            return Ok(());
        }
        self.inner.flows_view(mine, |v| {
            v.running = false;
            for s in v.steps.iter_mut().filter(|s| s.state == StepState::Running) {
                s.state = StepState::Waiting;
            }
        });
        Err(Halt)
    }

    /// Records the failure of `step`, with the one action that fixes it, and stops the start.
    fn flows_fail(&self, mine: u64, step: StartStep, message: String, fix: StartFix) -> Halt {
        let message = plain_cause(step, &message);
        // A start that failed before its game was up leaves nothing on this computer, so the
        // next start doesn't ask about "another game". A game that is up keeps running.
        if matches!(step, StartStep::Shuffle | StartStep::Room)
            && self.inner.flows_live(mine).is_ok()
            && !matches!(self.inner.host.view().phase, HostPhase::Hosted { .. })
        {
            self.inner.host.reset();
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, step, StepState::Failed { message }, Some(fix));
            v.running = false;
            v.ask = None;
        });
        Halt
    }
}
