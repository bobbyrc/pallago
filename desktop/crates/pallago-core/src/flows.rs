//! flows: games pallago remembers, and the operation that starts one: shuffle, host on this
//! computer, set up, launch, each step reported as an `Event::Start`. A child of `app`, so it
//! shares `Inner`.

use super::{App, Inner, JOIN_POLL, lock, now_ms};
use crate::api::{
    Backend, ChecklistRow, ConnectionStatus, Event, FriendFile, GameDetails, GameStart, HostPhase,
    HostPlayer, HostRoute, HostedGame, InGameStep, RecipeProgress, RecipeStatus, RoomLookup,
    SavedGame, SiteFiles, StartAsk, StartFix, StartStep, StartStepView, StartView, StepState,
};
use crate::catalog;
use crate::game_files::{self, MadeFrom};
use crate::games::{self, FriendRecord, GameRecord};
use crate::play_checklist::{play_script_error, supported_game};
use crate::run_titles;
use crate::session::SessionState;
// snes-sni:
use crate::api::RetroArchOffer;
use crate::play_checklist::Link;
use crate::room_link::{JoinError, JoinTarget, fetch_room, parse_join_target};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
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
    if !has_jargon(message) {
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

/// The message names Archipelago's machinery (a room, a slot, a player file…).
fn has_jargon(message: &str) -> bool {
    let lower = message.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words
        .windows(2)
        .any(|w| w[0] == "player" && w[1].starts_with("file"))
        || words.iter().any(|w| JARGON.contains(w))
}

// invited:
/// What a link's look-up says when it fails, in the invited path's words. `host` is the web host.
/// `owner`: the game is the player's own on archipelago.gg, so the words speak of "your game".
fn joined_problem(error: JoinError, host: &str, owner: bool) -> String {
    // friends: the owner's words; the friend's stay as they were.
    let whose = if owner {
        "Your game"
    } else {
        "Your friend's game"
    };
    match error {
        JoinError::NotFound => format!("This game is gone from {host}."),
        JoinError::Offline => error.message().to_string(),
        JoinError::Starting => format!("{whose} is waking up. Try again in a few seconds."),
        JoinError::FailedToStart if owner => {
            format!("Your game couldn't start on {host}. Open its page and check it.")
        }
        JoinError::FailedToStart => {
            format!("{whose} couldn't start on {host}. Ask them to open its page and check it.")
        }
        JoinError::Unexpected if owner => {
            format!("{host} sent something unexpected. Try again.")
        }
        JoinError::Unexpected => {
            format!(
                "{host} sent something unexpected. Try again, or ask your friend for the address."
            )
        }
    }
}

// friends:
/// Refusals and notices of a game set up for friends, in the plain words the screens show.
const FRIEND_GAME_UNKNOWN: &str = "pallago doesn't remember that game.";
const FRIENDS_STARTED: &str = "This game has already started, so its players can't change.";
const FRIEND_FILE_UNREADABLE: &str = "pallago couldn't read that file. Ask your friend to make it again with \"I don't have a link yet\".";
const FRIEND_MORE_THAN_ONE: &str =
    "That file holds more than one player. Ask each friend for their own file.";
const FRIEND_NONE_YET: &str = "Add a friend's file first.";
const FRIEND_FILE_MISSING: &str =
    "A friend's file is missing from this computer. Remove them and add their file again.";
const FRIEND_ROOM_DETAIL: &str = "On archipelago.gg, a community website.";
/// Refused for a change to a game whose own start is running (as forgetting it is).
const FRIEND_GAME_STARTING: &str = "That game is starting. Stop it first.";

/// The one player a friend's file holds, from host.py's `inspect` line (`None` if it didn't run).
/// Anything that isn't exactly one player is refused, in pallago's words.
fn friend_player(
    line: Option<String>,
    own: &str,
    friends: &[FriendRecord],
) -> Result<InspectedPlayer, String> {
    let inspected: Inspected = line
        .and_then(|line| serde_json::from_str(&line).ok())
        .filter(|i: &Inspected| i.event == "players")
        .ok_or_else(|| FRIEND_FILE_UNREADABLE.to_string())?;
    let problems = inspected.problems.unwrap_or_default();
    if let Some(game) = problems.iter().find_map(|p| p.game.clone()) {
        return Err(format!(
            "This file is for {game}, which pallago doesn't have yet. Add {game} in Community games (under Advanced), then add the file again."
        ));
    }
    if !problems.is_empty() {
        return Err(FRIEND_FILE_UNREADABLE.to_string());
    }
    let mut players = inspected.players.unwrap_or_default();
    if players.len() > 1 {
        return Err(FRIEND_MORE_THAN_ONE.to_string());
    }
    let Some(player) = players.pop() else {
        return Err(FRIEND_FILE_UNREADABLE.to_string());
    };
    if let Some(problem) = catalog::player_name_problem(&player.name) {
        return Err(format!("pallago can't use that file. {problem}"));
    }
    if let Some(other) = name_clash(&player.name, own, friends) {
        return Err(friend_duplicate(&player.name, other));
    }
    Ok(player)
}

fn friend_duplicate(name: &str, other: &str) -> String {
    if name.to_lowercase() == other.to_lowercase() {
        format!(
            "{name} is already in this game. Each player needs their own name: ask your friend to make the file again with another name."
        )
    } else {
        format!(
            "{name} is too close to {other}: two players would have the same name. Ask your friend to make the file again with another name."
        )
    }
}

/// Who in the game `name` can't be told apart from: the player or a friend with the same name
/// ignoring case, or one whose name gives the same file name (the shuffle names each player's
/// file after them, so "Bob?" and "Bob" would get the same one).
fn name_clash<'a>(name: &str, own: &'a str, friends: &'a [FriendRecord]) -> Option<&'a str> {
    let key = |n: &str| games::file_safe(n).to_lowercase();
    let wanted = key(name);
    std::iter::once(own)
        .chain(friends.iter().map(|f| f.name.as_str()))
        .find(|n| key(n) == wanted)
}

// friends: the fields of host.py's `inspect` line that pallago reads.
#[derive(Deserialize)]
struct Inspected {
    event: String,
    players: Option<Vec<InspectedPlayer>>,
    problems: Option<Vec<InspectedProblem>>,
}

#[derive(Deserialize)]
struct InspectedPlayer {
    name: String,
    game: String,
    /// rom-warning: only ever true; see host.py's inspect.
    #[serde(default)]
    needs_rom: bool,
}

#[derive(Deserialize)]
struct InspectedProblem {
    game: Option<String>,
}

/// A pasted text that is neither a link nor an address.
const NOT_A_LINK: &str = "That doesn't look like a link. It looks like https://archipelago.gg/… or archipelago.gg:38281.";

/// The tracker was refused for the password (`session`'s words for `InvalidPassword`).
const WRONG_PASSWORD: &str = "That password isn't right.";

/// A game id: lowercase hex, `games::ID_LEN` long, the only shape `games::folder` accepts.
fn new_id() -> String {
    Uuid::new_v4().simple().to_string()[..games::ID_LEN].to_string()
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
    /// done, total and goal last saved, so a session change writes games.json only when one changes.
    progress: Option<(usize, usize, bool)>,
    // invited:
    /// The running start joins a room someone else runs, so it never touches this computer's host.
    joined: bool,
    /// The game the tracker joins from a start: its progress is the one saved.
    tracking: Option<Tracking>,
    /// The start's own tracker join is in flight: a cancel disconnects to end it.
    joining: bool,
}

/// Which connection is a saved game's own.
#[derive(Clone)]
struct Tracking {
    /// The saved game's id and player.
    id: String,
    name: String,
    /// The room address the start joins.
    room: String,
    /// The multiworld there, learnt when the start's own join connects: this computer's address and
    /// a player's name are used again by other games. None until then.
    seed: Option<String>,
}

impl Tracking {
    /// The tracker is connected (or reconnecting) to this very game, as its player.
    fn matches(&self, state: &SessionState) -> bool {
        connected(state) && self.at(state) && self.seed.as_deref() == Some(&state.seed_name)
    }

    fn at(&self, state: &SessionState) -> bool {
        state.room == self.room && state.slot_name == self.name
    }
}

fn connected(state: &SessionState) -> bool {
    matches!(
        state.status,
        ConnectionStatus::Connected | ConnectionStatus::Reconnecting
    )
}

/// A connection the player was asked about leaving: its room and player.
type Connection = (String, String);

fn step(which: StartStep, title: String, detail: &str) -> StartStepView {
    StartStepView {
        step: which,
        title,
        detail: detail.to_string(),
        state: StepState::Waiting,
        fix: None,
    }
}

// finished-rom: a game its website makes with the player's settings file: the ROM is the file the
// player gives back, and it is remembered under this key.
fn settings_made(game: &str) -> bool {
    game_files::site_step(game).is_some_and(|site| site.made_from == MadeFrom::Settings)
}

fn site_rom_key(game: &str, name: &str) -> String {
    format!("finished.{game}.{name}")
}

fn new_view(record: &GameRecord) -> StartView {
    // invited: a game learnt from a bare address has no title until the tracker joins.
    let game = if record.game.is_empty() {
        "your game"
    } else {
        record.game.as_str()
    };
    let set_up = match record.start {
        GameStart::Recipe { .. } => {
            format!("Adding what {game} needs to connect. Remove setup puts it all back.")
        }
        GameStart::Rom if record.game.is_empty() => "pallago checks what it needs.".to_string(),
        GameStart::Rom => "Checking RetroArch, its core and your ROM".to_string(),
    };
    let mut steps = vec![
        step(
            StartStep::Shuffle,
            "Shuffling your game".into(),
            "Deciding where every item is hidden",
        ),
        step(
            StartStep::Room,
            "Getting your game online".into(),
            // friends:
            if record.website {
                FRIEND_ROOM_DETAIL
            } else {
                "On this computer. Nothing to sign up for."
            },
        ),
        step(StartStep::SetUp, format!("Setting up {game}"), &set_up),
        step(
            StartStep::Launch,
            format!("Launching {game}"),
            "Starts when you press Launch game.",
        ),
    ];
    // invited: someone else shuffled and runs the game, so the start only joins it.
    if record.joined.is_some() {
        steps.remove(0);
        steps[0] = step(
            StartStep::Room,
            "Joining your friend's game".into(),
            &format!("pallago connects you as {}.", record.name),
        );
    }
    StartView {
        game_id: record.id.clone(),
        game: record.game.clone(),
        steps,
        ask: None,
        running: true,
        done: false,
        details: None,
        in_game: None,
        // friends:
        invite: None,
        friend_files: Vec::new(),
        // runfix-flow:
        ready: false,
        // rom-onboarding:
        setup: None,
        // finished-rom:
        site: game_files::site_step(&record.game),
    }
}

// invited:
fn joined_record(
    game: String,
    start: GameStart,
    name: String,
    target: String,
    title: String,
) -> GameRecord {
    GameRecord {
        id: new_id(),
        game,
        start,
        name,
        title,
        created_ms: now_ms(),
        played_ms: None,
        done: 0,
        total: 0,
        zip: None,
        password: String::new(),
        port: None,
        joined: Some(target),
        // friends:
        friends: None,
        website: false,
        link: None,
        finished: false,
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

    /// The title to keep for what the player typed (see `run_titles::resolve`).
    fn run_title(&self, given: Option<&str>) -> Result<String, String> {
        run_titles::resolve(given, &self.taken_titles(), run_titles::random)
    }

    fn taken_titles(&self) -> Vec<String> {
        self.load_games().into_iter().map(|g| g.title).collect()
    }

    /// Gives every remembered game that has no title a generated one, saving once. Old files
    /// have none, and the names must stay the same from then on.
    fn fill_titles(&self) {
        let _writing = lock(&self.flows);
        let path = self.data_dir.join("games.json");
        let Ok(mut list) = games::load_for_edit(&path) else {
            return;
        };
        if list.iter().all(|g| !g.title.is_empty()) {
            return;
        }
        let mut taken: Vec<String> = list.iter().map(|g| g.title.clone()).collect();
        for game in list.iter_mut().filter(|g| g.title.is_empty()) {
            game.title = run_titles::fresh(&taken);
            taken.push(game.title.clone());
        }
        if let Err(e) = games::save(&path, &list) {
            eprintln!("pallago: couldn't save the games' names: {e}");
        }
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

    /// The tracker is connected (or reconnecting) to `room`.
    fn tracker_in(&self, room: &str) -> bool {
        let state = lock(&self.store);
        connected(&state) && state.room == room.trim()
    }

    /// The room, player and game the tracker is connected (or reconnecting) to.
    fn connection(&self) -> Option<(String, String, String)> {
        let state = lock(&self.store);
        connected(&state).then(|| {
            (
                state.room.clone(),
                state.slot_name.clone(),
                state.game.clone(),
            )
        })
    }

    /// The tracker is connected to game `g` as its player now.
    fn is_live(&self, g: &GameRecord) -> bool {
        // The flows lock is dropped first: nothing holds it while taking the store lock.
        let tracking = lock(&self.flows).tracking.clone();
        tracking.is_some_and(|t| t.id == g.id && t.matches(&lock(&self.store)))
    }

    /// pallago started this run's game and it has not ended yet.
    fn game_running(&self, g: &GameRecord) -> bool {
        match &g.start {
            // shortcut: pallago knows which PC game runs, not for which run, so a second run of the same game started while the first one's window is still open counts as running; upgrade by keeping the run's id with the running recipe.
            GameStart::Recipe { id } => self.is_live(g) && lock(&self.recipes).running.contains(id),
            GameStart::Rom => {
                let Some(patch) = self.supervisor.running_patch() else {
                    return false;
                };
                if settings_made(&g.game) {
                    lock(&self.settings)
                        .roms
                        .get(&site_rom_key(&g.game, &g.name))
                        .is_some_and(|rom| Path::new(rom) == patch)
                } else {
                    patch.parent() == games::folder(&self.data_dir, &g.id).ok().as_deref()
                }
            }
        }
    }

    /// Learns which multiworld the tracked game is, once its start's join is connected.
    fn flows_learn_seed(&self) {
        let Some(tracking) = lock(&self.flows).tracking.clone() else {
            return;
        };
        if tracking.seed.is_some() {
            return;
        }
        let seed = {
            let state = lock(&self.store);
            (state.status == ConnectionStatus::Connected && tracking.at(&state))
                .then(|| state.seed_name.clone())
        };
        if let Some(now) = lock(&self.flows).tracking.as_mut()
            && now.id == tracking.id
            && now.room == tracking.room
            && seed.is_some()
        {
            now.seed = seed;
        }
    }

    /// Keeps the hosted game's checks count and goal current in games.json, once one changes.
    pub(super) fn flows_session_changed(&self) {
        self.flows_learn_seed();
        let Some(tracking) = lock(&self.flows).tracking.clone() else {
            return;
        };
        let counts = {
            let state = lock(&self.store);
            let here = state.status == ConnectionStatus::Connected && tracking.matches(&state);
            here.then(|| {
                (
                    state.done_count(),
                    state.total_count(),
                    state.client_status.get(&state.slot) == Some(&crate::overlay::CLIENT_GOAL),
                )
            })
        };
        let Some((done, total, goal)) = counts else {
            return;
        };
        if lock(&self.flows).progress == Some((done, total, goal)) {
            return;
        }
        lock(&self.flows).progress = Some((done, total, goal));
        if let Err(e) = self.edit_game(&tracking.id, |g| {
            g.done = done;
            g.total = total;
            // once finished, always finished
            g.finished |= goal;
        }) {
            eprintln!("pallago: couldn't save the game's progress: {e}");
        }
    }
}

impl App {
    pub(super) async fn flows_games(&self) -> Vec<SavedGame> {
        self.inner.fill_titles();
        let running = lock(&self.inner.flows)
            .view
            .as_ref()
            .filter(|v| v.running)
            .map(|v| v.game_id.clone());
        games::sorted(self.inner.load_games())
            .iter()
            .map(|g| self.listed(g, running.as_deref() == Some(g.id.as_str())))
            .collect()
    }

    /// friends: game `g` as the screens list it, with each friend whose kept file is gone marked,
    /// while the game's players can still change.
    fn listed(&self, g: &GameRecord, starting: bool) -> SavedGame {
        let mut view = g.view(starting);
        view.live = self.inner.is_live(g);
        view.running = self.inner.game_running(g);
        if let (true, Ok(folder), Some(shown), Some(kept)) = (
            g.collecting(),
            games::folder(&self.inner.data_dir, &g.id),
            view.friends.as_mut(),
            g.friends.as_ref(),
        ) {
            // rom-warning: the warning goes once the Library has found that game's ROM; a game the
            // Library has no ROM for keeps it, and no ROM folder is offered for it.
            let roms = self.inner.found_roms();
            let listed: std::collections::BTreeSet<String> = lock(&self.inner.library)
                .games
                .iter()
                .flatten()
                .map(|g| g.game.clone())
                .collect();
            for (friend, record) in shown.iter_mut().zip(kept) {
                friend.missing = games::friend_file(&folder, &record.file).is_none();
                friend.needs_rom = record.needs_rom && !roms.contains_key(&record.game);
                friend.rom_addable = listed.contains(&record.game);
            }
        }
        view
    }

    pub(super) async fn flows_game_new(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        if lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running)
        {
            return Err("pallago is already starting a game.".into());
        }
        let record = self
            .flows_create(game, recipe, name, values, title, None, None)
            .await?;
        let id = record.id.clone();
        self.flows_game_start(id).await?;
        Ok(record.view(true))
    }

    // finished-rom: the two files the website gave back, checked by the helper.
    pub(super) async fn flows_site_files(
        &self,
        game: String,
        paths: Vec<String>,
    ) -> Result<SiteFiles, String> {
        let [rom, settings] = paths.as_slice() else {
            return Err("Choose both files the website gave you.".into());
        };
        let Some(helper) = self.inner.helper.as_ref() else {
            return Err(super::NO_HELPER_PATCH.to_string());
        };
        let mut config = helper.running("play.py");
        config.arguments.extend([
            "site-files".to_string(),
            game,
            rom.clone(),
            settings.clone(),
        ]);
        let lines = self.inner.supervisor.run_script(config).await;
        if let Some(files) = lines
            .last()
            .and_then(|line| serde_json::from_str::<SiteFiles>(line).ok())
        {
            return Ok(files);
        }
        Err(play_script_error(&lines).unwrap_or_else(|| super::GENERIC_PLAY_ERROR.to_string()))
    }

    /// Remembers and starts (unless `friends`) a game made on its website: the ROM the player
    /// chose is kept as it is, and the settings file is the game's own.
    pub(super) async fn flows_game_new_from_site(
        &self,
        game: String,
        rom: String,
        settings: String,
        friends: bool,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        if !friends {
            self.flows_not_starting()?;
        }
        let site = game_files::site_step(&game)
            .ok_or_else(|| format!("pallago can't make {game} on a website."))?;
        let files = self
            .flows_site_files(game.clone(), vec![rom, settings])
            .await?;
        // The file is untrusted: read it only up to 1 MiB, which a settings file never comes near.
        let too_big = fs::metadata(&files.settings).map_or(true, |m| m.len() > 1 << 20);
        let text = if too_big {
            None
        } else {
            fs::read_to_string(&files.settings).ok()
        };
        let Some(text) = text else {
            return Err(format!(
                "That isn't a settings file from {}.",
                site.site_name
            ));
        };
        let record = self
            .flows_create(
                game.clone(),
                None,
                files.name.clone(),
                Map::new(),
                title,
                friends.then(Vec::new),
                Some(text),
            )
            .await?;
        self.inner.update_settings(|s| {
            s.roms
                .insert(site_rom_key(&game, &record.name), files.rom.clone());
        });
        if friends {
            return Ok(record.view(false));
        }
        self.flows_game_start(record.id.clone()).await?;
        Ok(record.view(true))
    }

    /// Makes a new game's folder and its settings file, and remembers the game (not started).
    /// `friends` is `Some` for a game set up for friends. `yaml`, when `Some`, is the settings file
    /// as it is; otherwise it is rendered from `values`.
    #[allow(clippy::too_many_arguments)] // finished-rom: the start's own arguments, plus the settings file.
    async fn flows_create(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
        title: Option<String>,
        friends: Option<Vec<FriendRecord>>,
        yaml: Option<String>,
    ) -> Result<GameRecord, String> {
        if let Some(problem) = catalog::player_name_problem(&name) {
            return Err(problem);
        }
        let title = self.inner.run_title(title.as_deref())?;
        let id = new_id();
        let yaml = match yaml {
            Some(yaml) => yaml,
            None => {
                self.inner
                    .render_player_file(&game, &name, &values)
                    .await?
                    .0
            }
        };
        let folder = games::folder(&self.inner.data_dir, &id)?;
        fs::create_dir_all(&folder)
            .and_then(|_| fs::write(folder.join("player.yaml"), yaml))
            .map_err(|e| format!("Couldn't save the game's settings: {e}"))?;
        let record = GameRecord {
            id: id.clone(),
            game,
            start: recipe.map_or(GameStart::Rom, |recipe| GameStart::Recipe { id: recipe }),
            name,
            title,
            created_ms: now_ms(),
            played_ms: None,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
            joined: None,
            // friends:
            friends,
            website: false,
            link: None,
            finished: false,
        };
        let saved = record.clone();
        if let Err(e) = self.inner.edit_games(|list| list.push(saved)) {
            // A game with no record is only clutter: take its folder back.
            let _ = fs::remove_dir_all(&folder);
            return Err(format!("Couldn't save the game: {e}"));
        }
        Ok(record)
    }

    pub(super) async fn flows_game_rename(
        &self,
        id: String,
        title: String,
    ) -> Result<SavedGame, String> {
        self.inner.fill_titles();
        let title = self.inner.run_title(Some(&title))?;
        if !self.inner.load_games().iter().any(|g| g.id == id) {
            return Err("pallago doesn't remember that game.".into());
        }
        self.inner
            .edit_game(&id, |g| g.title = title)
            .map_err(|e| format!("Couldn't save the game: {e}"))?;
        self.saved_game(&id)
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
            // friends: a game on archipelago.gg that is open is found, never hosted here.
            flows.joined = record.joined.is_some() || (record.website && record.link.is_some());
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
        let (view, stop_host, disconnect) = {
            let mut flows = lock(&self.inner.flows);
            if !flows.view.as_ref().is_some_and(|v| v.running) {
                return;
            }
            // A launch can't be taken back, so stopping during one changes nothing.
            if flows.view.as_ref().is_some_and(|v| v.ready) {
                return;
            }
            flows.run += 1;
            if let Some(reply) = flows.answer.take() {
                let _ = reply.send(false);
            }
            let joined = flows.joined;
            let disconnect = std::mem::take(&mut flows.joining);
            if disconnect {
                flows.tracking = None;
            }
            let Some(view) = flows.view.as_mut() else {
                return;
            };
            let stop_host = !joined
                && view.steps.iter().any(|s| {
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
            (view.clone(), stop_host, disconnect)
        };
        if disconnect {
            self.inner.client.disconnect();
        }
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
        // The live game's connection ends with it.
        if let Some(record) = self.inner.load_games().into_iter().find(|g| g.id == id)
            && self.inner.is_live(&record)
        {
            self.disconnect().await;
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

    // invited:
    pub(super) async fn flows_invite_look_up(&self, input: String) -> Result<RoomLookup, String> {
        match parse_join_target(&input) {
            None => Err(NOT_A_LINK.into()),
            Some(JoinTarget::Address(address)) => Ok(RoomLookup {
                target: input.trim().to_string(),
                address,
                players: None,
            }),
            Some(JoinTarget::Link(link)) => match fetch_room(&link, &*self.inner.fetch).await {
                Ok((address, players)) => Ok(RoomLookup {
                    target: link.canonical(),
                    address,
                    players: Some(players),
                }),
                Err(JoinError::NotFound) => Err(format!(
                    "{} Check the link with your friend.",
                    joined_problem(JoinError::NotFound, &link.host, false)
                )),
                Err(error) => Err(joined_problem(error, &link.host, false)),
            },
        }
    }

    pub(super) async fn flows_game_join(
        &self,
        target: String,
        name: String,
        game: String,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_not_starting()?;
        let name = name.trim().to_string();
        if let Some(problem) = catalog::player_name_problem(&name) {
            return Err(problem);
        }
        let title = self.inner.run_title(title.as_deref())?;
        let target = match parse_join_target(&target) {
            Some(JoinTarget::Link(link)) => link.canonical(),
            Some(JoinTarget::Address(address)) => address.trim().to_string(),
            None => return Err(NOT_A_LINK.into()),
        };
        let start = if game.is_empty() {
            GameStart::Rom
        } else {
            self.flows_start_for(&game).await
        };
        self.flows_remember_joined(joined_record(game, start, name, target, title), None)
            .await
    }

    pub(super) async fn flows_game_join_file(
        &self,
        path: String,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_not_starting()?;
        let title = self.inner.run_title(title.as_deref())?;
        if !crate::room_link::is_patch_file(Path::new(&path)) {
            return Err(
                "pallago can't use that file here. Drop the file your friend sent, or paste their link."
                    .into(),
            );
        }
        let info = match self.inner.play_open(path.clone()).await {
            Ok(view) => view.patch,
            Err(message) if has_jargon(&message) => {
                eprintln!("pallago: couldn't read a friend's file: {message}");
                return Err("pallago couldn't read that file.".into());
            }
            Err(message) => return Err(message),
        };
        let server = info.server.trim().to_string();
        if server.is_empty() {
            return Err(
                "That file doesn't say where your friend's game is. Paste the link they sent instead."
                    .into(),
            );
        }
        if let Some(problem) = crate::catalog::player_name_problem(&info.player_name) {
            return Err(format!("pallago can't use that file. {problem}"));
        }
        let record = joined_record(info.game, GameStart::Rom, info.player_name, server, title);
        self.flows_remember_joined(record, Some(Path::new(&path)))
            .await
    }

    pub(super) async fn flows_game_set_password(
        &self,
        id: String,
        password: String,
    ) -> Result<(), String> {
        self.flows_joined_game(&id)?;
        self.inner
            .edit_game(&id, |g| g.password = password)
            .map_err(|e| format!("Couldn't save the game: {e}"))?;
        self.flows_game_start(id).await
    }

    pub(super) async fn flows_game_add_file(&self, id: String, path: String) -> Result<(), String> {
        // finished-rom: a settings game's file is the ROM the website made; it is kept as it is.
        let settings = self
            .inner
            .load_games()
            .into_iter()
            .find(|g| g.id == id && settings_made(&g.game));
        if let Some(record) = settings {
            let key = site_rom_key(&record.game, &record.name);
            self.inner.update_settings(|settings| {
                settings.roms.insert(key, path);
            });
            return self.flows_game_start(id).await;
        }
        self.flows_joined_game(&id)?;
        let folder = games::folder(&self.inner.data_dir, &id)?;
        games::keep_patch(Path::new(&path), &folder)?;
        self.flows_game_start(id).await
    }

    // friends: a game set up for friends, shuffled with their files when it starts.

    /// Game `id` if it is a friends game that still collects its players; else why not.
    fn friends_game(&self, id: &str) -> Result<GameRecord, String> {
        let record = self
            .inner
            .load_games()
            .into_iter()
            .find(|g| g.id == id && g.friends.is_some())
            .ok_or_else(|| FRIEND_GAME_UNKNOWN.to_string())?;
        if record.collecting() {
            Ok(record)
        } else {
            Err(FRIENDS_STARTED.into())
        }
    }

    /// Changes game `id` while it still collects its players, under the flows lock. `change`
    /// returns whether it changed anything. A change drops a stale archipelago.gg shuffle (no room
    /// was opened for it), and its zip goes with it once the change is saved.
    fn edit_collecting(
        &self,
        id: &str,
        change: impl FnOnce(&mut GameRecord) -> Result<bool, String>,
    ) -> Result<(), String> {
        // The flows lock is held from the starting check to the save: a start that begins later
        // sees the whole change, and one that began earlier refuses it.
        let writing = lock(&self.inner.flows);
        if writing
            .view
            .as_ref()
            .is_some_and(|v| v.running && v.game_id == id)
        {
            return Err(FRIEND_GAME_STARTING.into());
        }
        let path = self.inner.data_dir.join("games.json");
        let mut list =
            games::load_for_edit(&path).map_err(|e| format!("Couldn't save the game: {e}"))?;
        let game = list
            .iter_mut()
            .find(|g| g.id == id && g.friends.is_some())
            .ok_or_else(|| FRIEND_GAME_UNKNOWN.to_string())?;
        if !game.collecting() {
            return Err(FRIENDS_STARTED.into());
        }
        let changed = change(&mut *game)?;
        let stale = (changed && game.website && game.link.is_none())
            .then(|| game.zip.take())
            .flatten();
        games::save(&path, &list).map_err(|e| format!("Couldn't save the game: {e}"))?;
        drop(writing);
        // friends: only a file in the game's own folder is deleted; a hand-edited path is left.
        if let (Some(zip), Ok(folder)) = (stale, games::folder(&self.inner.data_dir, id)) {
            games::remove_own(&folder, &zip);
        }
        Ok(())
    }

    /// Refuses a change to game `id` while its own start runs (as forgetting it does).
    fn refuse_while_starting(&self, id: &str) -> Result<(), String> {
        let starting = lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running && v.game_id == id);
        if starting {
            Err(FRIEND_GAME_STARTING.into())
        } else {
            Ok(())
        }
    }

    /// Game `id` as the screens list it, `starting` if its start is running now.
    fn saved_game(&self, id: &str) -> Result<SavedGame, String> {
        let starting = lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running && v.game_id == id);
        self.inner
            .load_games()
            .into_iter()
            .find(|g| g.id == id)
            .map(|g| self.listed(&g, starting))
            .ok_or_else(|| FRIEND_GAME_UNKNOWN.to_string())
    }

    /// Remembers a new game to play with friends, not started.
    pub(super) async fn flows_friends_new(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        let record = self
            .flows_create(game, recipe, name, values, title, Some(Vec::new()), None)
            .await?;
        Ok(record.view(false))
    }

    /// Checks a friend's file and adds them to the game's players.
    pub(super) async fn flows_friends_add(
        &self,
        id: String,
        path: String,
    ) -> Result<SavedGame, String> {
        let record = self.friends_game(&id)?;
        self.refuse_while_starting(&id)?;
        let folder = games::folder(&self.inner.data_dir, &id)?;
        // The copy is what gets checked and kept: the friend's own file is never touched.
        let temp = games::friend_copy(Path::new(&path), &folder)?;
        let line = self.inner.host.inspect_alone(&temp).await;
        // A friend whose kept file has gone missing may be added again under the same name.
        let present: Vec<FriendRecord> = record
            .friends
            .iter()
            .flatten()
            .filter(|f| games::friend_file(&folder, &f.file).is_some())
            .cloned()
            .collect();
        let InspectedPlayer {
            name,
            game,
            needs_rom,
        } = match friend_player(line, &record.name, &present) {
            Ok(player) => player,
            Err(message) => {
                let _ = fs::remove_file(&temp);
                return Err(message);
            }
        };
        let file = games::friend_keep(&temp, &folder)?;
        let kept = FriendRecord {
            name: name.clone(),
            game,
            file: file.clone(),
            needs_rom,
        };
        // Checked again under the lock: another add may have taken the name meanwhile.
        let kept_in = folder.clone();
        let added = self.edit_collecting(&id, move |game| {
            let own = game.name.clone();
            let friends = game.friends.get_or_insert_with(Vec::new);
            // friends: the entry of a friend whose file went missing gives way to the new file.
            let key = games::file_safe(&name).to_lowercase();
            friends.retain(|f| {
                games::file_safe(&f.name).to_lowercase() != key
                    || games::friend_file(&kept_in, &f.file).is_some()
            });
            if let Some(other) = name_clash(&name, &own, friends.as_slice()) {
                return Err(friend_duplicate(&name, other));
            }
            friends.push(kept);
            Ok(true)
        });
        if let Err(message) = added {
            let _ = fs::remove_file(folder.join(&file));
            // Forgotten while the copy was read: its folder must not be left behind.
            if !self.inner.load_games().iter().any(|g| g.id == id) {
                let _ = fs::remove_dir_all(&folder);
            }
            return Err(message);
        }
        self.saved_game(&id)
    }

    /// Takes the friend called `name` out of the game, and their copied file with them.
    pub(super) async fn flows_friends_remove(
        &self,
        id: String,
        name: String,
    ) -> Result<SavedGame, String> {
        self.friends_game(&id)?;
        self.refuse_while_starting(&id)?;
        let folder = games::folder(&self.inner.data_dir, &id)?;
        let mut taken = None;
        self.edit_collecting(&id, |game| {
            let Some(friends) = game.friends.as_mut() else {
                return Ok(false);
            };
            let Some(at) = friends.iter().position(|f| f.name == name) else {
                return Ok(false);
            };
            taken = Some(friends.remove(at).file);
            Ok(true)
        })?;
        if let Some(path) = taken.and_then(|file| games::friend_file(&folder, &file)) {
            let _ = fs::remove_file(path);
        }
        self.saved_game(&id)
    }

    /// Keeps where the game runs, then starts it as `flows_game_start` does.
    pub(super) async fn flows_friends_start(
        &self,
        id: String,
        website: bool,
    ) -> Result<(), String> {
        let record = self.friends_game(&id)?;
        if !record.friends.as_ref().is_some_and(|f| !f.is_empty()) {
            return Err(FRIEND_NONE_YET.into());
        }
        let starting_this = lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running && v.game_id == id);
        if starting_this {
            return Ok(());
        }
        self.flows_not_starting()?;
        self.inner
            .edit_game(&id, |g| g.website = website)
            .map_err(|e| format!("Couldn't save the game: {e}"))?;
        self.flows_game_start(id).await
    }

    fn flows_not_starting(&self) -> Result<(), String> {
        let running = lock(&self.inner.flows)
            .view
            .as_ref()
            .is_some_and(|v| v.running);
        if running {
            Err("pallago is already starting a game.".into())
        } else {
            Ok(())
        }
    }

    /// Refuses unless `id` is a remembered joined game and no start is running.
    fn flows_joined_game(&self, id: &str) -> Result<(), String> {
        self.flows_not_starting()?;
        let joined = self
            .inner
            .load_games()
            .iter()
            .any(|g| g.id == id && g.joined.is_some());
        if joined {
            Ok(())
        } else {
            Err("pallago doesn't remember that game.".into())
        }
    }

    /// The PC game recipe for this title, else a ROM game.
    async fn flows_start_for(&self, title: &str) -> GameStart {
        self.recipe_list()
            .await
            .into_iter()
            .find(|r| r.game == title)
            .map_or(GameStart::Rom, |r| GameStart::Recipe { id: r.id })
    }

    /// Saves a new joined game, with a copy of the friend's file when there is one, and starts it.
    async fn flows_remember_joined(
        &self,
        record: GameRecord,
        patch: Option<&Path>,
    ) -> Result<SavedGame, String> {
        let folder = games::folder(&self.inner.data_dir, &record.id)?;
        let made = self.flows_keep_joined(&record, &folder, patch).await;
        if made.is_err() {
            // A refused or failed creation leaves nothing behind: no record, no folder.
            let id = record.id.clone();
            if let Err(e) = self.inner.edit_games(|list| list.retain(|g| g.id != id)) {
                eprintln!("pallago: couldn't take back a game that didn't start: {e}");
            }
            let _ = fs::remove_dir_all(&folder);
        }
        made.map(|()| record.view(true))
    }

    async fn flows_keep_joined(
        &self,
        record: &GameRecord,
        folder: &Path,
        patch: Option<&Path>,
    ) -> Result<(), String> {
        fs::create_dir_all(folder).map_err(|e| format!("Couldn't save the game: {e}"))?;
        if let Some(patch) = patch {
            games::keep_patch(patch, folder)?;
        }
        let saved = record.clone();
        self.inner
            .edit_games(|list| list.push(saved))
            .map_err(|e| format!("Couldn't save the game: {e}"))?;
        self.flows_game_start(record.id.clone()).await
    }

    /// Where the room someone else runs is now. An archipelago.gg link is woken and read again,
    /// because a room that slept comes back on a new port.
    async fn flows_find(&self, mine: u64, target: &str, owner: bool) -> Result<String, Halt> {
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Room, StepState::Running, None)
        });
        let link = match parse_join_target(target) {
            Some(JoinTarget::Address(address)) => return Ok(address.trim().to_string()),
            Some(JoinTarget::Link(link)) => link,
            None => {
                let message = NOT_A_LINK.to_string();
                return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Forget));
            }
        };
        let found = fetch_room(&link, &*self.inner.fetch).await;
        self.inner.flows_live(mine)?;
        match found {
            Ok((address, _)) => Ok(address),
            Err(error) => {
                let fix = if error == JoinError::NotFound {
                    StartFix::Forget
                } else {
                    StartFix::Retry
                };
                let message = joined_problem(error, &link.host, owner);
                Err(self.flows_fail(mine, StartStep::Room, message, fix))
            }
        }
    }

    /// A game joined by bare address learns its title from the tracker, and so how it starts.
    async fn flows_learn_title(
        &self,
        id: &str,
        mine: u64,
        record: &mut GameRecord,
        address: &str,
    ) -> Result<(), Halt> {
        let title = {
            let state = lock(&self.inner.store);
            (state.room == address.trim()).then(|| state.game.clone())
        };
        let Some(title) = title else {
            let message = super::JOIN_REPLACED.to_string();
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        };
        let start = self.flows_start_for(&title).await;
        self.inner.flows_live(mine)?;
        let (saved_title, saved_start) = (title.clone(), start.clone());
        if let Err(e) = self.inner.edit_game(id, |g| {
            g.game = saved_title;
            g.start = saved_start;
        }) {
            let message = format!("Couldn't save the game: {e}");
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        }
        record.game = title.clone();
        record.start = start;
        let fresh = new_view(record);
        self.inner.flows_view(mine, |v| {
            v.game = title;
            for s in v.steps.iter_mut().filter(|s| s.step != StartStep::Room) {
                if let Some(f) = fresh.steps.iter().find(|f| f.step == s.step) {
                    s.title = f.title.clone();
                    s.detail = f.detail.clone();
                }
            }
        });
        Ok(())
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

        // invited: a room someone else runs is only found, never hosted here.
        // friends: so is a friends game whose archipelago.gg room is open (`link`).
        let remote = match record.joined.clone() {
            Some(target) => Some((target, false)),
            None if record.website => record.link.clone().map(|link| (link, true)),
            None => None,
        };
        // The live connection is left only once the player says yes.
        let (agreed, mut left) = self
            .flows_leave(
                mine,
                &record,
                remote.as_ref().map(|(target, _)| target.as_str()),
            )
            .await?;
        let address = match remote {
            Some((target, owner)) => {
                let friends = record.friends.is_some();
                // friends: the shuffled game this computer patches from is gone, so no step after
                // finding the room could work.
                if owner
                    && record.start == GameStart::Rom
                    && !record.zip.as_ref().is_some_and(|zip| zip.exists())
                {
                    let message = FILES_MISSING.to_string();
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Shuffle,
                        message,
                        StartFix::Forget,
                    ));
                }
                if friends {
                    self.inner.flows_view(mine, |v| {
                        set_step(v, StartStep::Shuffle, StepState::Done, None)
                    });
                }
                let address = self.flows_find(mine, &target, owner).await?;
                if friends {
                    self.inner
                        .flows_view(mine, |v| v.invite = Some(target.clone()));
                }
                address
            }
            None => {
                let address = self
                    .flows_hosted(id, mine, &mut record, &folder, &yaml, agreed.as_deref())
                    .await?;
                self.flows_friend_files(mine, &record, &folder);
                address
            }
        };

        // The tracker joins the room once, as the player; later steps find it already there.
        let password = record.password.clone();
        let seed = record.zip.as_deref().map(games::seed).unwrap_or_default();
        let details = GameDetails {
            address: address.clone(),
            slot: record.name.clone(),
            password: password.clone(),
            seed,
        };
        self.inner.flows_view(mine, |v| v.details = Some(details));
        // Tracked before the join, so the Connected count is saved; only while the tracker is in
        // this game's room, so no other join is credited to it.
        self.flows_leave_for(mine, &record, &address, &mut left)
            .await?;
        // The multiworld learnt before is kept only for this same live run in this room: while the
        // tracker reconnects no seed can be learnt, and another game at the same address must not be
        // taken for this run. Any other start begins with none.
        let room = address.trim().to_string();
        let live = self.inner.is_live(&record);
        let known = lock(&self.inner.flows)
            .tracking
            .as_ref()
            .filter(|t| t.id == id && t.name == record.name && t.room == room)
            .and_then(|t| t.seed.clone());
        let tracking = Tracking {
            id: id.to_string(),
            name: record.name.clone(),
            room,
            seed: if live { known } else { None },
        };
        // A tracker already in this room as this player is not joining: a Stop must not hang up its live connection.
        let joining = !super::in_room_as(&self.inner.store, &address, &record.name);
        if !self.inner.flows_edit(mine, |flows| {
            flows.tracking = Some(tracking);
            flows.progress = None;
            flows.joining = joining;
        }) {
            return Err(Halt);
        }
        let join = (self.inner.join_fn())(
            address.clone(),
            record.name.clone(),
            (!password.is_empty()).then(|| password.clone()),
        );
        // A cancel drops the join's wait (its own disconnect ends the connect), so a stale wait
        // never times out later and disconnects the next start's join.
        let error = tokio::select! {
            error = join => error,
            _ = async {
                while self.inner.flows_live(mine).is_ok() {
                    tokio::time::sleep(super::JOIN_POLL).await;
                }
            } => None,
        };
        self.inner.flows_edit(mine, |flows| {
            flows.joining = false;
            // A join that failed learns no game, so a later one by hand is not taken for it.
            if error.is_some() {
                flows.tracking = None;
            }
        });
        self.inner.flows_live(mine)?;
        self.inner.flows_session_changed();
        if let Some(message) = error {
            // invited: a password is asked for only once the game turns the tracker away for one.
            if message == WRONG_PASSWORD {
                let message = if password.is_empty() {
                    "This game has a password. Ask your friend for it.".to_string()
                } else {
                    message
                };
                return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Password));
            }
            return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
        }
        // invited: a bare address named no title; the joined tracker knows it now.
        if record.joined.is_some() && record.game.is_empty() {
            self.flows_learn_title(id, mine, &mut record, &address)
                .await?;
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Room, StepState::Done, None)
        });

        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::SetUp, StepState::Running, None)
        });
        match record.start.clone() {
            GameStart::Rom => {
                let patch = self.flows_patch(mine, &record, &folder)?;
                self.flows_rom(mine, &record, &patch, &address, &password)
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

        // The game starts only when the player presses Launch game (`flows_game_launch`). Before
        // that they see what to type, so the Recipe's room details are shown now.
        if let GameStart::Recipe { id: recipe } = record.start.clone() {
            let opened = self.recipe_open_view(recipe).await;
            self.inner.flows_live(mine)?;
            if let Ok(view) = opened
                && view.manual
            {
                let in_game = InGameStep {
                    server: address.clone(),
                    name: record.name.clone(),
                    password: password.clone(),
                    note: view.note,
                };
                self.inner.flows_view(mine, |v| v.in_game = Some(in_game));
            }
        }

        if let Err(e) = self.inner.edit_game(id, |g| g.played_ms = Some(now_ms())) {
            eprintln!("pallago: couldn't record that the game was played: {e}");
        }
        self.inner.flows_view(mine, |v| {
            v.ready = true;
            v.running = false;
        });
        Ok(())
    }

    /// The launch of game `id` as run `mine`, after `game_launch`: starts the game and marks the
    /// start done. Joins the tracker only if it has left the game's room.
    async fn flows_launch(&self, id: &str, mine: u64) -> Result<(), Halt> {
        let Some(record) = self.inner.load_games().into_iter().find(|g| g.id == id) else {
            let message = "pallago doesn't remember that game.".to_string();
            return Err(self.flows_fail(mine, StartStep::Launch, message, StartFix::Retry));
        };
        let details = lock(&self.inner.flows)
            .view
            .as_ref()
            .and_then(|v| v.details.clone());
        let Some(details) = details else {
            let message =
                "pallago lost where your game is online. Start the game again.".to_string();
            return Err(self.flows_fail(mine, StartStep::Launch, message, StartFix::Retry));
        };
        let (address, password) = (details.address, details.password);
        // The tracker may have joined another game since the start was ready.
        self.flows_leave_for(mine, &record, &address, &mut None)
            .await?;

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
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Launch,
                        message,
                        StartFix::Launch,
                    ));
                }
                if !steps.iter().take(3).any(|s| *s == StepState::Done) {
                    let message = format!("{} couldn't start.", record.game);
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Launch,
                        message,
                        StartFix::Launch,
                    ));
                }
            }
            GameStart::Recipe { id: recipe } => {
                let started = self
                    .recipe_start(recipe, address, record.name.clone(), password)
                    .await;
                if let Err(message) = started {
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Launch,
                        message,
                        StartFix::Launch,
                    ));
                }
                self.inner.flows_live(mine)?;
            }
        }
        self.inner.flows_view(mine, |v| {
            set_step(v, StartStep::Launch, StepState::Done, None);
            v.done = true;
            v.running = false;
        });
        Ok(())
    }

    /// Starts the game of a ready start, as run `mine`'s launch. Returns at once; the launch
    /// reports through `Event::Start`.
    pub(super) async fn flows_game_launch(&self, id: String) -> Result<(), String> {
        // A ROM run's open game is known only to its supervisor, so this is checked before the flows lock.
        let rom_open = self
            .inner
            .load_games()
            .into_iter()
            .find(|g| g.id == id)
            .is_some_and(|g| g.start == GameStart::Rom && self.inner.game_running(&g));
        let (mine, view) = {
            let mut guard = lock(&self.inner.flows);
            let FlowState { view, run, .. } = &mut *guard;
            let Some(view) = view.as_mut().filter(|v| v.game_id == id && v.ready) else {
                return Err("Start the game first.".into());
            };
            if view.running {
                return Err("pallago is already starting a game.".into());
            }
            // A PC game's refusal is its launch step's ("The game is running. Close it first.").
            if view.done || rom_open {
                return Err("The game is already running.".into());
            }
            *run += 1;
            view.running = true;
            set_step(view, StartStep::Launch, StepState::Running, None);
            (*run, view.clone())
        };
        self.inner.sink.emit(Event::Start(view));
        let app = self.clone();
        tokio::spawn(async move {
            let _ = app.flows_launch(&id, mine).await;
        });
        Ok(())
    }

    /// The name the Leave question gives the game the tracker is playing: the live run's title,
    /// else the session's game.
    fn playing(&self, game: String) -> String {
        self.inner
            .load_games()
            .into_iter()
            .find(|g| self.inner.is_live(g))
            .map(|g| g.title)
            .or_else(|| (!game.is_empty()).then_some(game))
            .unwrap_or_else(|| "another game".to_string())
    }

    /// Asks before a start leaves the tracker's live connection. Returns the address of the room
    /// this computer hosts that the player agreed to stop, if the tracker is connected to it, and
    /// the connection it asked about. `target` is the remote run's room (`None`: hosted here).
    async fn flows_leave(
        &self,
        mine: u64,
        record: &GameRecord,
        target: Option<&str>,
    ) -> Result<(Option<String>, Option<Connection>), Halt> {
        let Some((room, slot, game)) = self.inner.connection() else {
            return Ok((None, None));
        };
        if self.inner.is_live(record) {
            return Ok((None, None));
        }
        // The same player in the room this run is, joined by hand: already connected, nothing to leave.
        let same_player = slot == record.name && (game == record.game || record.game.is_empty());
        if same_player && let Some(target) = target {
            let found = self.inner.look_up_room(target.to_string()).await;
            self.inner.flows_live(mine)?;
            if found.is_ok_and(|found| found.address.trim() == room.as_str()) {
                return Ok((None, None));
            }
        }
        let live = self.playing(game);
        let hosted = match self.inner.host.view().phase {
            HostPhase::Hosted { game }
                if target.is_none()
                    && lock(&self.inner.flows).hosting.as_deref() != Some(record.id.as_str())
                    && game.join_address.trim() == room =>
            {
                Some(game)
            }
            _ => None,
        };
        let message = match &hosted {
            Some(game) if game.on_this_computer => format!(
                "You're playing {live}, which runs on this computer. Leave it, stop it and start {}?",
                record.title
            ),
            _ => format!(
                "You're playing {live}. Leave it and start {}?",
                record.title
            ),
        };
        self.flows_ask(mine, StartAsk::Leave { message }).await?;
        Ok((hosted.map(|game| game.join_address), Some((room, slot))))
    }

    /// Asks before the tracker leaves another game for `record`'s room at `address`: one joined by
    /// hand since the start began, or since it was ready to launch. `left` is the connection the
    /// player last agreed to leave; a yes covers no other.
    async fn flows_leave_for(
        &self,
        mine: u64,
        record: &GameRecord,
        address: &str,
        left: &mut Option<Connection>,
    ) -> Result<(), Halt> {
        // Again after each yes: the player may have joined yet another game meanwhile.
        while let Some((room, slot, game)) = self.inner.connection() {
            let now = Some((room, slot));
            if now == *left
                || now == Some((address.trim().to_string(), record.name.clone()))
                || self.inner.is_live(record)
            {
                break;
            }
            let live = self.playing(game);
            let message = format!(
                "You're playing {live}. Leave it and start {}?",
                record.title
            );
            self.flows_ask(mine, StartAsk::Leave { message }).await?;
            *left = now;
        }
        Ok(())
    }

    /// pallago's own room for game `id`: asks before replacing another game's room, then
    /// shuffles and hosts it (or finds it already up). Returns where the tracker joins it.
    async fn flows_hosted(
        &self,
        id: &str,
        mine: u64,
        record: &mut GameRecord,
        folder: &Path,
        yaml: &Path,
        agreed: Option<&str>,
    ) -> Result<String, Halt> {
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
            // The player already agreed to stop this room when the start asked about the live game.
            let agreed_already = matches!(&hv.phase, HostPhase::Hosted { game } if Some(game.join_address.as_str()) == agreed);
            if !agreed_already {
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
            }
            // The tracker leaves a room on this computer before it stops, so it doesn't reconnect to nothing.
            if let HostPhase::Hosted { game } = &hv.phase
                && game.on_this_computer
                && self.inner.tracker_in(&game.join_address)
            {
                self.disconnect().await;
            }
            self.inner.host.reset();
            self.inner.flows_edit(mine, |flows| flows.hosting = None);
        }

        let hosted = match ours {
            Some(game) => {
                self.inner.flows_view(mine, |v| {
                    set_step(v, StartStep::Shuffle, StepState::Done, None);
                    set_step(v, StartStep::Room, StepState::Done, None);
                });
                // friends: the room this computer already runs is the one to send.
                if record.friends.is_some() {
                    let link = game.link.clone();
                    self.inner.flows_view(mine, |v| v.invite = Some(link));
                }
                game
            }
            None => self.flows_host(id, mine, record, folder, yaml).await?,
        };

        Ok(hosted.join_address)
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
        // friends: a shuffle whose archipelago.gg room never opened is stale (its players may have
        // changed since), so it is shuffled again.
        if record.friends.is_some()
            && record.website
            && record.link.is_none()
            && let Some(stale) = record.zip.take()
        {
            if let Err(e) = self.inner.edit_game(id, |g| g.zip = None) {
                let message = format!("Couldn't save the game: {e}");
                return Err(self.flows_fail(mine, StartStep::Shuffle, message, StartFix::Retry));
            }
            // friends: only a file in the game's own folder is deleted; a hand-edited path is left.
            games::remove_own(folder, &stale);
        }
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
                // friends: host.py copies the players' files in here; a removed friend's old copy
                // must not be shuffled in.
                if let Err(e) = fs::remove_dir_all(folder.join("players"))
                    && e.kind() != io::ErrorKind::NotFound
                {
                    let message = games::NOT_WRITTEN.to_string();
                    return Err(self.flows_fail(
                        mine,
                        StartStep::Shuffle,
                        message,
                        StartFix::Retry,
                    ));
                }
                // friends: the player's file first, then each friend's kept file.
                let mut files = vec![yaml.to_path_buf()];
                for friend in record.friends.iter().flatten() {
                    match games::friend_file(folder, &friend.file) {
                        Some(path) => files.push(path),
                        None => {
                            let message = FRIEND_FILE_MISSING.to_string();
                            return Err(self.flows_fail(
                                mine,
                                StartStep::Shuffle,
                                message,
                                StartFix::Invite,
                            ));
                        }
                    }
                }
                self.inner.host.add(files).await;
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
                // friends: a game on archipelago.gg is uploaded, not served from this computer.
                let route = if record.website {
                    HostRoute::Website
                } else {
                    HostRoute::ThisComputer {
                        password: record.password.clone(),
                    }
                };
                let folder = folder.to_path_buf();
                // snes-sni: worlds that read their base ROM while generating get the one pallago found.
                let roms = self.inner.found_roms();
                tokio::spawn(async move {
                    host.create_into(route, folder, &roms).await;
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

        if record.website {
            // friends: the room lives on archipelago.gg, so nothing runs here for it. The link is
            // kept: a later Continue finds the room there, rather than hosting it again.
            let link = hosted.link.clone();
            if let Err(e) = self.inner.edit_game(id, |g| g.link = Some(link.clone())) {
                let message = format!("Couldn't save the game: {e}");
                return Err(self.flows_fail(mine, StartStep::Room, message, StartFix::Retry));
            }
            record.link = Some(link.clone());
            self.inner.host.reset();
            // friends: the invite only once the link is saved.
            if record.friends.is_some() {
                self.inner.flows_view(mine, |v| v.invite = Some(link));
            }
            return Ok(hosted);
        }
        // friends: the invite is the link this computer's room answers on.
        if record.friends.is_some() {
            let link = hosted.link.clone();
            self.inner.flows_view(mine, |v| v.invite = Some(link));
        }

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
            // friends: the address to send is the one the room shows (this computer's, on the network).
            let moved = if record.friends.is_some() {
                format!(
                    "It moved to a new address: {}. Send your friends the new one.",
                    hosted.link
                )
            } else {
                format!("It moved to a new address: {}.", hosted.join_address)
            };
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
    // rom-onboarding: the set-up stages, in order: ask for RetroArch, download it, install the core,
    // then patch the ROM. Each shows in `StartView::setup`; a failure clears it and stops the start.
    async fn flows_rom(
        &self,
        mine: u64,
        record: &GameRecord,
        patch: &Path,
        address: &str,
        password: &str,
    ) -> Result<(), Halt> {
        // finished-rom: for a settings game, the file is the ROM, so a bad one is fixed by choosing again.
        let settings = settings_made(&record.game);
        let opened = self
            .inner
            .play_open(patch.to_string_lossy().into_owned())
            .await;
        let view = match opened {
            Ok(view) => view,
            Err(message) => {
                let fix = if settings {
                    StartFix::ChooseFile
                } else {
                    StartFix::Retry
                };
                return Err(self.flows_fail(mine, StartStep::SetUp, message, fix));
            }
        };
        self.inner.flows_live(mine)?;
        if settings && view.patch.player_name != record.name {
            let message = format!(
                "That ROM was made for {}, but you're {} in this game.",
                view.patch.player_name, record.name
            );
            return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::ChooseFile));
        }
        self.inner.set_room_address(address.to_string());
        let password = password.to_string();
        self.inner
            .edit_play(move |open| open.setup.password = password);
        let game = supported_game(&record.game, self.inner.os);
        let rom_done = self.inner.play_view().is_some_and(|view| {
            view.checklist
                .iter()
                .any(|item| item.row == ChecklistRow::Rom && item.done)
        });
        self.inner.flows_live(mine)?;
        let (Some(game), true) = (game, rom_done) else {
            let message = format!("{} needs one more thing before it can start.", record.game);
            return Err(self.flows_fail(mine, StartStep::SetUp, message, StartFix::Checklist));
        };
        let fail = |message: String, fix: StartFix| {
            self.inner.flows_view(mine, |v| v.setup = None);
            self.flows_fail(mine, StartStep::SetUp, message, fix)
        };

        // snes-sni: SNI is asked for first; one question covers RetroArch too when both are missing.
        // evermore: a game whose native client reads it through SNI needs SNI too.
        let sni = game.link == Link::Sni || crate::game_files::needs_sni(&record.game);
        let mut retroarch_agreed = false;
        if sni && !self.inner.sni_installed() {
            let Some(build) = self.inner.sni_build.clone() else {
                let message = "pallago can't download SNI for this computer, so it can't start this game here.".to_string();
                return Err(fail(message, StartFix::Retry));
            };
            let retroarch = if self
                .inner
                .play_setup()
                .unwrap_or_default()
                .retroarch
                .is_none()
            {
                let (Some(own), Some(own_dir)) = (
                    self.inner.retroarch_build.clone(),
                    self.inner.retroarch.own_dir.clone(),
                ) else {
                    let message = "pallago can't download RetroArch for this computer. Install RetroArch from retroarch.com, then try again.".to_string();
                    return Err(fail(message, StartFix::Retry));
                };
                Some(RetroArchOffer {
                    version: own.version.clone(),
                    size: own.size,
                    folder: own_dir.to_string_lossy().into_owned(),
                })
            } else {
                None
            };
            retroarch_agreed = retroarch.is_some();
            let ask = StartAsk::InstallSni {
                version: build.version.trim_start_matches('v').to_string(),
                size: build.size,
                folder: self.inner.sni_dir().to_string_lossy().into_owned(),
                retroarch,
            };
            self.flows_ask(mine, ask).await?;
        }

        if self
            .inner
            .play_setup()
            .unwrap_or_default()
            .retroarch
            .is_none()
        {
            let (Some(build), Some(own_dir)) = (
                self.inner.retroarch_build.clone(),
                self.inner.retroarch.own_dir.clone(),
            ) else {
                let message = "pallago can't download RetroArch for this computer. Install RetroArch from retroarch.com, then try again.".to_string();
                return Err(fail(message, StartFix::Retry));
            };
            let ask = StartAsk::InstallRetroArch {
                version: build.version.clone(),
                size: build.size,
                folder: own_dir.to_string_lossy().into_owned(),
            };
            // snes-sni: already asked together with SNI
            if !retroarch_agreed {
                self.flows_ask(mine, ask).await?;
            }
            // Downloads report per network chunk: only a new stage or a new whole percent reaches the screens.
            let last = std::sync::Mutex::new(None::<(String, u64)>);
            let report = |progress: RecipeProgress| {
                let percent = (progress.done * 100)
                    .checked_div(progress.total)
                    .unwrap_or(0);
                let key = (progress.stage.clone(), percent);
                if lock(&last).replace(key.clone()) == Some(key) {
                    return;
                }
                self.inner.flows_view(mine, |v| v.setup = Some(progress));
            };
            let installed = self.inner.install_retroarch(&report).await;
            self.inner.flows_live(mine)?;
            if let Err(message) = installed {
                return Err(fail(message, StartFix::Retry));
            }
        }

        if self.inner.play_setup().unwrap_or_default().core.is_none() {
            let stage = format!("Installing {}", game.core_name);
            self.inner.flows_view(mine, |v| {
                v.setup = Some(RecipeProgress {
                    stage,
                    done: 0,
                    total: 0,
                })
            });
            let installed = self.inner.play_install_core().await;
            self.inner.flows_live(mine)?;
            if let Err(message) = installed {
                return Err(fail(message, StartFix::Retry));
            }
        }

        // snes-sni: SNI downloads after the core, before the start can be ready.
        if sni && !self.inner.sni_installed() {
            // Downloads report per network chunk: only a new stage or a new whole percent reaches the screens.
            let last = std::sync::Mutex::new(None::<(String, u64)>);
            let report = |progress: RecipeProgress| {
                let percent = (progress.done * 100)
                    .checked_div(progress.total)
                    .unwrap_or(0);
                let key = (progress.stage.clone(), percent);
                if lock(&last).replace(key.clone()) == Some(key) {
                    return;
                }
                self.inner.flows_view(mine, |v| v.setup = Some(progress));
            };
            let installed = self.inner.install_sni(&report).await;
            self.inner.flows_live(mine)?;
            if let Err(message) = installed {
                return Err(fail(message, StartFix::Retry));
            }
        }

        let ready = self.inner.play_view().is_some_and(|view| view.can_play);
        self.inner.flows_live(mine)?;
        if !ready {
            let message = format!("{} needs one more thing before it can start.", record.game);
            return Err(fail(message, StartFix::Checklist));
        }

        self.inner.flows_view(mine, |v| {
            v.setup = Some(RecipeProgress {
                stage: "Patching your ROM".into(),
                done: 0,
                total: 0,
            })
        });
        let patched = self.inner.rom_patch().await;
        self.inner.flows_live(mine)?;
        if let Err(message) = patched {
            return Err(fail(message, StartFix::Retry));
        }
        self.inner.flows_view(mine, |v| v.setup = None);
        Ok(())
    }

    /// friends: on this computer, pulls out of the shuffled game the file each friend's game needs
    /// and lists it for the start screen. A friend whose file can't be pulled is left off the list.
    fn flows_friend_files(&self, mine: u64, record: &GameRecord, folder: &Path) {
        // On archipelago.gg, friends get their files from the link.
        let (false, Some(friends), Some(zip)) =
            (record.website, record.friends.as_ref(), record.zip.as_ref())
        else {
            return;
        };
        let mut files = Vec::new();
        for friend in friends {
            match games::extract_patch_for(zip, folder, &friend.name) {
                Ok(Some(path)) => files.push(FriendFile {
                    name: friend.name.clone(),
                    path: path.to_string_lossy().into_owned(),
                }),
                Ok(None) => {}
                Err(e) => eprintln!("pallago: couldn't pull a friend's file out: {e}"),
            }
        }
        self.inner.flows_view(mine, |v| v.friend_files = files);
    }

    /// The ROM game's patch file in its folder: pulled from the shuffled game when pallago
    /// hosts it, else the file the friend sent (`game_add_file`).
    fn flows_patch(&self, mine: u64, record: &GameRecord, folder: &Path) -> Result<PathBuf, Halt> {
        let fail = |message: String, fix| self.flows_fail(mine, StartStep::SetUp, message, fix);
        // finished-rom: the ROM the player chose from the website is the game's file; no patch.
        if settings_made(&record.game) {
            let remembered = lock(&self.inner.settings)
                .roms
                .get(&site_rom_key(&record.game, &record.name))
                .cloned()
                .filter(|rom| Path::new(rom).exists());
            let site_name =
                game_files::site_step(&record.game).map_or_else(String::new, |s| s.site_name);
            let extension = game_files::find(&record.game)
                .and_then(|f| f.finished_rom.as_ref())
                .map_or("", |f| f.rom.extension.as_str());
            let Some(rom) = remembered.map(PathBuf::from) else {
                let message = format!(
                    "Choose your {} ROM from {site_name}: the {extension} file the website gave you with your settings file.",
                    record.game,
                );
                return Err(fail(message, StartFix::ChooseFile));
            };
            // Any file can be chosen; only the website's own kind is read, so a zip or another file
            // gets these words, not the patch reader's.
            let ending = rom
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
                .unwrap_or_default();
            if ending == ".zip" {
                let message = format!("Unzip it first, then choose the {extension} file inside.");
                return Err(fail(message, StartFix::ChooseFile));
            }
            if ending != extension.to_lowercase() {
                let message = format!("That isn't a {} ROM from {site_name}.", record.game);
                return Err(fail(message, StartFix::ChooseFile));
            }
            return Ok(rom);
        }
        // invited:
        if record.joined.is_some() {
            if supported_game(&record.game, self.inner.os).is_none() {
                let message = format!("pallago can't start {} on this computer yet.", record.game);
                return Err(fail(message, StartFix::Forget));
            }
            return games::kept_patch(folder).ok_or_else(|| {
                let message = format!(
                    "{} needs the file your friend's game made for you. Ask them for it, then choose it.",
                    record.game
                );
                fail(message, StartFix::ChooseFile)
            });
        }
        let Some(zip) = record.zip.clone() else {
            let message = "pallago lost track of the shuffled game.".to_string();
            return Err(fail(message, StartFix::Retry));
        };
        games::extract_patch(&zip, folder, &record.name)
            .map_err(|message| fail(message, StartFix::Retry))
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
            && !lock(&self.inner.flows).joined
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
