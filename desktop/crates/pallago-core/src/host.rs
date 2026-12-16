//! Hosting a game: collects player files, creates a game from them, and hosts it on archipelago.gg
//! or on this computer. Ported from the former Swift `HostService`. Each step runs `host.py` through the
//! `HostLaunch` closure; only a local server stays running.

use crate::api::{HostPhase, HostPlayer, HostRoute, HostView, HostedGame};
use crate::seams::{HelperChannel, Launched, Notify, Os};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const MISSING_HELPER: &str = "pallago can't host games: its hosting helper isn't installed.";
pub const FAILED: &str = "Something went wrong creating the game.";

pub fn server_stopped(os: Os) -> String {
    format!("The game on {} stopped unexpectedly.", os.this_machine())
}

pub fn slow_start(os: Os) -> String {
    format!("The game on {} didn't start in time.", os.this_machine())
}

fn starting(os: Os) -> String {
    format!("Starting the game on {}…", os.this_machine())
}

/// One line from `helper/host.py`; see the protocol at the top of that script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    Players {
        players: Vec<HostPlayer>,
        problems: Vec<String>,
    },
    Progress(String),
    Generated(PathBuf),
    Room {
        url: String,
        address: String,
    },
    Serving {
        port: i64,
        addresses: Vec<String>,
    },
    Error {
        message: String,
        player: Option<String>,
    },
}

#[derive(Deserialize)]
struct WirePlayer {
    file: String,
    name: String,
    game: String,
}

#[derive(Deserialize)]
struct WireProblem {
    message: String,
}

#[derive(Deserialize)]
struct Wire {
    event: String,
    players: Option<Vec<WirePlayer>>,
    problems: Option<Vec<WireProblem>>,
    message: Option<String>,
    player: Option<String>,
    path: Option<String>,
    url: Option<String>,
    address: Option<String>,
    port: Option<i64>,
    addresses: Option<Vec<String>>,
}

pub fn decode_host_event(line: &str) -> Option<HostEvent> {
    let w: Wire = serde_json::from_str(line).ok()?;
    match w.event.as_str() {
        "players" => Some(HostEvent::Players {
            players: w
                .players
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    let id = format!("{}\n{}", p.file, p.name);
                    HostPlayer {
                        id,
                        file: p.file,
                        name: p.name,
                        game: p.game,
                    }
                })
                .collect(),
            problems: w
                .problems
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.message)
                .collect(),
        }),
        "progress" => w.message.map(HostEvent::Progress),
        "generated" => w.path.map(|p| HostEvent::Generated(PathBuf::from(p))),
        "room" => Some(HostEvent::Room {
            url: w.url?,
            address: w.address?,
        }),
        "serving" => Some(HostEvent::Serving {
            port: w.port?,
            addresses: w.addresses.unwrap_or_default(),
        }),
        "error" => Some(HostEvent::Error {
            message: w.message.unwrap_or_else(|| FAILED.to_string()),
            player: w.player,
        }),
        _ => None,
    }
}

/// Starts one `host.py` run. `None` means the helper isn't installed or couldn't start; the
/// phase has already been set to `Failed`.
pub type HostLaunch = Arc<dyn Fn(Vec<String>) -> io::Result<Option<Launched>> + Send + Sync>;

struct State {
    players: Vec<HostPlayer>,
    problems: Vec<String>,
    phase: HostPhase,
    /// Bumped by create, stop and every failure; a step holding an older number drops its result.
    run: u64,
    /// The running `host.py`, if any, so `stop` can end it.
    channel: Option<Arc<dyn HelperChannel>>,
    /// The generated game zip of the current run, once shuffled.
    generated: Option<PathBuf>,
}

impl State {
    fn busy(&self) -> bool {
        matches!(self.phase, HostPhase::Reading | HostPhase::Creating { .. })
    }

    fn is_hosted(&self) -> bool {
        matches!(self.phase, HostPhase::Hosted { .. })
    }
}

/// Moves to `Failed` and returns the channel to stop (stop it outside the lock).
fn fail_locked(
    s: &mut State,
    message: String,
    player: Option<String>,
) -> Option<Arc<dyn HelperChannel>> {
    s.run += 1;
    s.phase = HostPhase::Failed { message, player };
    s.channel.take()
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Collects player files, creates a game from them, and hosts it. Shared as `Arc<HostService>`;
/// the state lock is never held across an await.
pub struct HostService {
    state: Mutex<State>,
    launch: HostLaunch,
    workspace: PathBuf,
    start_deadline: Duration,
    os: Os,
    notify: Notify,
}

impl HostService {
    /// `workspace` holds one folder per created game (generated files and the local server's save).
    pub fn new(
        launch: HostLaunch,
        workspace: PathBuf,
        start_deadline: Duration,
        os: Os,
        notify: Notify,
    ) -> Arc<HostService> {
        Arc::new(HostService {
            state: Mutex::new(State {
                players: Vec::new(),
                problems: Vec::new(),
                phase: HostPhase::Collecting,
                run: 0,
                channel: None,
                generated: None,
            }),
            launch,
            workspace,
            start_deadline,
            os,
            notify,
        })
    }

    /// Changes the state under the lock, then notifies (never while the lock is held).
    fn update<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let out = f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        (self.notify)();
        out
    }

    fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Reads the files and adds their players; files already added are skipped.
    pub async fn add(self: &Arc<Self>, files: Vec<PathBuf>) {
        let files: Vec<String> = files.iter().map(|f| path_string(f)).collect();
        let started = self.update(|s| {
            if s.busy() || s.is_hosted() {
                return None;
            }
            let fresh: Vec<String> = files
                .into_iter()
                .filter(|f| !s.players.iter().any(|p| &p.file == f))
                .collect();
            if fresh.is_empty() {
                return None;
            }
            s.phase = HostPhase::Reading;
            s.problems.clear();
            Some((fresh, s.run))
        });
        let Some((fresh, mine)) = started else {
            return;
        };
        let mut arguments = vec!["inspect".to_string()];
        arguments.extend(fresh);
        let last = self.one_shot(arguments, mine).await;
        self.update(|s| match last {
            Some(HostEvent::Players { players, problems }) => {
                s.players.extend(players);
                s.problems = problems;
                s.phase = HostPhase::Collecting;
            }
            Some(HostEvent::Error { message, .. }) => {
                s.phase = HostPhase::Failed {
                    message,
                    player: None,
                };
            }
            None => {
                if s.phase == HostPhase::Reading {
                    s.phase = HostPhase::Failed {
                        message: FAILED.to_string(),
                        player: None,
                    };
                }
            }
            Some(_) => s.phase = HostPhase::Collecting,
        });
    }

    /// Removes every player read from the same file as the player with this `id`.
    pub fn remove(&self, id: &str) {
        self.update(|s| {
            if s.busy() || s.is_hosted() {
                return;
            }
            let Some(file) = s
                .players
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.file.clone())
            else {
                return;
            };
            s.players.retain(|p| p.file != file);
            if matches!(s.phase, HostPhase::Failed { .. }) {
                s.phase = HostPhase::Collecting;
            }
        });
    }

    /// Returns when hosting started or failed; for this computer, only once the server ends or is
    /// stopped.
    /// snes-sni: `roms` maps a game to the base ROM pallago found for it; a world that reads its
    /// ROM while generating gets it through `--rom`.
    pub async fn create(self: &Arc<Self>, route: HostRoute, roms: &BTreeMap<String, PathBuf>) {
        self.create_into(route, self.workspace.join(folder_name()), roms)
            .await;
    }

    /// `create`, generating the game into `folder`.
    pub async fn create_into(
        self: &Arc<Self>,
        route: HostRoute,
        folder: PathBuf,
        roms: &BTreeMap<String, PathBuf>,
    ) {
        let started = self.update(|s| {
            if s.players.is_empty() || s.busy() || s.is_hosted() {
                return None;
            }
            s.run += 1;
            s.generated = None;
            s.phase = HostPhase::Creating {
                message: "Creating the game…".to_string(),
            };
            let files: BTreeSet<String> = s.players.iter().map(|p| p.file.clone()).collect();
            let games: BTreeSet<String> = s.players.iter().map(|p| p.game.clone()).collect();
            Some((s.run, files, games))
        });
        let Some((mine, files, games)) = started else {
            return;
        };
        let mut generate = vec![
            "generate".to_string(),
            "--out".to_string(),
            path_string(&folder),
        ];
        // snes-sni: only the players' games; host.py points each world's rom_file at its ROM.
        for (game, rom) in roms.iter().filter(|(game, _)| games.contains(*game)) {
            generate.extend(["--rom".to_string(), game.clone(), path_string(rom)]);
        }
        generate.extend(files);
        let Some(HostEvent::Generated(game)) = self.step(generate, mine).await else {
            return;
        };
        self.update(|s| {
            if s.run == mine {
                s.generated = Some(game.clone());
            }
        });
        match route {
            HostRoute::Website => {
                let upload = vec!["upload".to_string(), path_string(&game)];
                let Some(HostEvent::Room { url, address }) = self.step(upload, mine).await else {
                    return;
                };
                self.update(|s| {
                    if s.run == mine {
                        s.phase = HostPhase::Hosted {
                            game: HostedGame {
                                link: url,
                                address: address.clone(),
                                join_address: address,
                                password: None,
                                on_this_computer: false,
                            },
                        };
                    }
                });
            }
            HostRoute::ThisComputer { password } => self.serve(game, password, 38281, mine).await,
        }
    }

    /// Serves a game zip made earlier (a remembered game) on `port`, without generating it. For
    /// this computer, like `create`, it returns only once the server ends or is stopped.
    pub async fn serve_kept(
        self: &Arc<Self>,
        zip: PathBuf,
        password: String,
        port: u16,
        players: Vec<HostPlayer>,
    ) {
        let mine = self.update(|s| {
            if s.busy() || s.is_hosted() {
                return None;
            }
            s.run += 1;
            s.players = players;
            s.problems.clear();
            s.generated = Some(zip.clone());
            s.phase = HostPhase::Creating {
                message: "Creating the game…".to_string(),
            };
            Some(s.run)
        });
        let Some(mine) = mine else {
            return;
        };
        self.serve(zip, password, port, mine).await;
    }

    /// The generated game zip of the current run, once shuffled.
    pub fn generated(&self) -> Option<PathBuf> {
        self.read(|s| s.generated.clone())
    }

    // friends:
    /// Runs `host.py inspect` on one file without touching the collected players or the game
    /// (the friends path keeps its own list, and may read files while a game runs). The helper's
    /// last line, or `None` if it couldn't run.
    pub async fn inspect_alone(&self, file: &Path) -> Option<String> {
        let Ok(Some((channel, mut lines))) =
            (self.launch)(vec!["inspect".into(), path_string(file)])
        else {
            return None;
        };
        let read = async {
            let mut last = None;
            while let Some(line) = lines.recv().await {
                last = Some(line);
            }
            last
        };
        // A helper that never answers must not hold the add forever: it is stopped instead.
        match tokio::time::timeout(Duration::from_secs(60), read).await {
            Ok(last) => last,
            Err(_) => {
                channel.stop();
                None
            }
        }
    }

    /// Stops a game hosted on this computer (a website room keeps running on the site) and goes
    /// back to the player list.
    pub fn stop(&self) {
        let channel = self.update(|s| {
            s.run += 1;
            if s.busy() || s.is_hosted() {
                s.phase = HostPhase::Collecting;
            }
            s.channel.take()
        });
        if let Some(channel) = channel {
            channel.stop();
        }
    }

    /// Starts over with no players.
    pub fn reset(&self) {
        self.stop();
        self.update(|s| {
            s.players.clear();
            s.problems.clear();
            s.phase = HostPhase::Collecting;
        });
    }

    pub fn busy(&self) -> bool {
        self.read(|s| s.busy())
    }

    pub fn view(&self) -> HostView {
        self.read(|s| HostView {
            players: s.players.clone(),
            problems: s.problems.clone(),
            phase: s.phase.clone(),
            busy: s.busy(),
        })
    }

    /// Launches one `host.py` run; on failure sets the phase and returns `None`.
    fn start(&self, arguments: Vec<String>) -> Option<Launched> {
        match (self.launch)(arguments) {
            Ok(Some(launched)) => Some(launched),
            Ok(None) => {
                self.update(|s| {
                    s.phase = HostPhase::Failed {
                        message: MISSING_HELPER.to_string(),
                        player: None,
                    }
                });
                None
            }
            Err(_) => {
                self.update(|s| {
                    s.phase = HostPhase::Failed {
                        message: FAILED.to_string(),
                        player: None,
                    }
                });
                None
            }
        }
    }

    /// Fails the run when `when` holds, stopping the running `host.py`.
    fn fail_when(
        &self,
        when: impl FnOnce(&State) -> bool,
        message: String,
        player: Option<String>,
    ) {
        let channel = self.update(|s| {
            if when(&*s) {
                fail_locked(s, message, player)
            } else {
                None
            }
        });
        if let Some(channel) = channel {
            channel.stop();
        }
    }

    /// Launches `host.py` and returns its last event, showing progress events as they come.
    async fn one_shot(&self, arguments: Vec<String>, mine: u64) -> Option<HostEvent> {
        let (channel, mut lines) = self.start(arguments)?;
        self.update(|s| s.channel = Some(channel.clone()));
        let mut last = None;
        while let Some(line) = lines.recv().await {
            let Some(event) = decode_host_event(&line) else {
                continue;
            };
            if let HostEvent::Progress(message) = &event {
                self.update(|s| {
                    if s.run == mine {
                        s.phase = HostPhase::Creating {
                            message: message.clone(),
                        };
                    }
                });
            }
            last = Some(event);
        }
        self.update(|s| {
            if s.channel.as_ref().is_some_and(|c| Arc::ptr_eq(c, &channel)) {
                s.channel = None;
            }
        });
        last
    }

    /// Runs one step; on an error or a missing result sets `Failed` and returns `None`.
    async fn step(&self, arguments: Vec<String>, mine: u64) -> Option<HostEvent> {
        let last = self.one_shot(arguments, mine).await;
        self.update(|s| {
            if s.run != mine {
                return None;
            }
            match last {
                Some(HostEvent::Error { message, player }) => {
                    s.phase = HostPhase::Failed { message, player };
                    None
                }
                None => {
                    if !matches!(s.phase, HostPhase::Failed { .. }) {
                        s.phase = HostPhase::Failed {
                            message: FAILED.to_string(),
                            player: None,
                        };
                    }
                    None
                }
                event => event,
            }
        })
    }

    async fn serve(self: &Arc<Self>, game: PathBuf, password: String, port: u16, mine: u64) {
        let os = self.os;
        self.update(|s| {
            if s.run == mine {
                s.phase = HostPhase::Creating {
                    message: starting(os),
                };
            }
        });
        let mut arguments = vec![
            "serve".to_string(),
            path_string(&game),
            "--host".to_string(),
            "0.0.0.0".to_string(),
            "--port".to_string(),
            port.to_string(),
        ];
        if !password.is_empty() {
            arguments.push("--password".to_string());
            arguments.push(password.clone());
        }
        let Some((channel, mut lines)) = self.start(arguments) else {
            return;
        };
        // A stop() may have landed while the launch was running; then nothing may keep running.
        let stale = self.update(|s| {
            if s.run != mine {
                return true;
            }
            s.channel = Some(channel.clone());
            false
        });
        if stale {
            channel.stop();
            return;
        }

        let service = Arc::clone(self);
        let deadline = self.start_deadline;
        tokio::spawn(async move {
            tokio::time::sleep(deadline).await;
            service.fail_when(
                move |s| s.run == mine && matches!(s.phase, HostPhase::Creating { .. }),
                slow_start(os),
                None,
            );
        });

        while let Some(line) = lines.recv().await {
            if self.read(|s| s.run) != mine {
                return;
            }
            match decode_host_event(&line) {
                Some(HostEvent::Serving { port, addresses }) => {
                    let lan = addresses.first().map(|a| format!("{a}:{port}"));
                    let shown = lan.unwrap_or_else(|| format!("127.0.0.1:{port}"));
                    let game = HostedGame {
                        link: shown.clone(),
                        address: shown,
                        join_address: format!("127.0.0.1:{port}"),
                        password: (!password.is_empty()).then(|| password.clone()),
                        on_this_computer: true,
                    };
                    self.update(|s| {
                        if s.run == mine {
                            s.phase = HostPhase::Hosted { game };
                        }
                    });
                }
                Some(HostEvent::Error { message, player }) => {
                    self.fail_when(|_| true, message, player);
                    return;
                }
                _ => {}
            }
        }
        self.fail_when(move |s| s.run == mine, server_stopped(os), None);
    }
}

/// "YYYY-MM-DD HHMMSS XXXX": the UTC time, then the first 4 characters of a UUID.
fn folder_name() -> String {
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
    .unwrap_or(0);
    let (y, m, d) = civil_from_days(now.div_euclid(86_400));
    let rem = now.rem_euclid(86_400);
    let id: String = Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(4)
        .collect::<String>()
        .to_uppercase();
    format!(
        "{y:04}-{m:02}-{d:02} {:02}{:02}{:02} {id}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seams::{Lines, no_notify};
    use crate::testing::FakeChannel;
    use std::collections::VecDeque;

    const WORKSPACE: &str = "/tmp/hosted";
    const DEADLINE: Duration = Duration::from_secs(120);
    const PLAYERS_LINE: &str = r#"{"event":"players","players":[{"file":"/p/ash.yaml","name":"Ash","game":"Pokemon Emerald"},{"file":"/p/misty.yaml","name":"Misty","game":"Pokemon Emerald"}],"problems":[{"file":"/p/bad.yaml","message":"bad.yaml isn't a player file pallago can read."}]}"#;
    const GENERATED_LINE: &str = r#"{"event":"generated","path":"/tmp/hosted/g/AP_1.zip"}"#;

    /// Hands out the queued launches in order (an empty queue means the helper isn't installed)
    /// and records each launch's arguments.
    #[derive(Default)]
    struct Launches {
        queue: Mutex<VecDeque<Launched>>,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl Launches {
        fn launch(&self, arguments: Vec<String>) -> io::Result<Option<Launched>> {
            self.calls.lock().unwrap().push(arguments);
            Ok(self.queue.lock().unwrap().pop_front())
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    fn launched((channel, lines): (Arc<FakeChannel>, Lines)) -> Launched {
        let channel: Arc<dyn HelperChannel> = channel;
        (channel, lines)
    }

    fn service(queue: Vec<Launched>, deadline: Duration) -> (Arc<HostService>, Arc<Launches>) {
        let launches = Arc::new(Launches {
            queue: Mutex::new(queue.into()),
            calls: Mutex::default(),
        });
        let handle = launches.clone();
        let launch: HostLaunch = Arc::new(move |args: Vec<String>| handle.launch(args));
        let service = HostService::new(
            launch,
            PathBuf::from(WORKSPACE),
            deadline,
            Os::MacOs,
            no_notify(),
        );
        (service, launches)
    }

    /// A service that has already read the three test files. `queue` holds the launches after
    /// the inspect step.
    async fn with_players(
        queue: Vec<Launched>,
        deadline: Duration,
    ) -> (Arc<HostService>, Arc<Launches>) {
        let mut all = vec![launched(FakeChannel::finished(&[PLAYERS_LINE]))];
        all.extend(queue);
        let (service, launches) = service(all, deadline);
        service
            .add(vec![
                PathBuf::from("/p/ash.yaml"),
                PathBuf::from("/p/misty.yaml"),
                PathBuf::from("/p/bad.yaml"),
            ])
            .await;
        (service, launches)
    }

    fn phase(service: &HostService) -> HostPhase {
        service.view().phase
    }

    fn names(service: &HostService) -> Vec<String> {
        service.view().players.into_iter().map(|p| p.name).collect()
    }

    /// Waits until `cond` holds, letting spawned tasks run in between.
    async fn eventually(cond: impl Fn() -> bool) {
        for _ in 0..200 {
            if cond() {
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    /// Lets timers that were just registered get polled.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    fn create_in_background(
        service: &Arc<HostService>,
        route: HostRoute,
    ) -> tokio::task::JoinHandle<()> {
        let service = service.clone();
        tokio::spawn(async move { service.create(route, &BTreeMap::new()).await })
    }

    #[tokio::test]
    async fn adding_files_lists_players_and_problems() {
        let (svc, launches) = with_players(vec![], DEADLINE).await;
        assert_eq!(
            launches.calls(),
            vec![vec![
                "inspect",
                "/p/ash.yaml",
                "/p/misty.yaml",
                "/p/bad.yaml"
            ]]
        );
        assert_eq!(names(&svc), ["Ash", "Misty"]);
        assert_eq!(
            svc.view().problems,
            ["bad.yaml isn't a player file pallago can read."]
        );
        assert_eq!(phase(&svc), HostPhase::Collecting);
        svc.add(vec![PathBuf::from("/p/ash.yaml")]).await; // already added: no launch
        assert_eq!(launches.calls().len(), 1);
        let id = svc.view().players[0].id.clone();
        svc.remove(&id);
        assert_eq!(names(&svc), ["Misty"]);
    }

    #[tokio::test]
    async fn website_route_generates_then_uploads() {
        let (svc, launches) = with_players(
            vec![
                launched(FakeChannel::finished(&[
                    r#"{"event":"progress","message":"Creating the game…"}"#,
                    GENERATED_LINE,
                ])),
                launched(FakeChannel::finished(&[
                    r#"{"event":"progress","message":"Opening a room…"}"#,
                    r#"{"event":"room","url":"https://archipelago.gg/room/R1","address":"archipelago.gg:38281"}"#,
                ])),
            ],
            DEADLINE,
        )
        .await;
        svc.create(HostRoute::Website, &BTreeMap::new()).await;
        let calls = launches.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1][..2], ["generate", "--out"]);
        assert!(std::path::Path::new(&calls[1][2]).starts_with("/tmp/hosted"));
        assert_eq!(calls[1][3..], ["/p/ash.yaml", "/p/misty.yaml"]);
        assert_eq!(calls[2], ["upload", "/tmp/hosted/g/AP_1.zip"]);
        assert_eq!(
            phase(&svc),
            HostPhase::Hosted {
                game: HostedGame {
                    link: "https://archipelago.gg/room/R1".into(),
                    address: "archipelago.gg:38281".into(),
                    join_address: "archipelago.gg:38281".into(),
                    password: None,
                    on_this_computer: false,
                }
            }
        );
    }

    #[tokio::test]
    async fn generation_error_names_the_player() {
        let (svc, launches) = with_players(
            vec![launched(FakeChannel::finished(&[
                r#"{"event":"error","message":"Couldn't create the game: bad goal","player":"Misty"}"#,
            ]))],
            DEADLINE,
        )
        .await;
        svc.create(HostRoute::Website, &BTreeMap::new()).await;
        assert_eq!(launches.calls().len(), 2); // no upload after a failed generation
        assert_eq!(
            phase(&svc),
            HostPhase::Failed {
                message: "Couldn't create the game: bad goal".into(),
                player: Some("Misty".into()),
            }
        );
    }

    // snes-sni:
    #[tokio::test]
    async fn generate_names_the_rom_of_each_players_game_only() {
        let (svc, launches) = with_players(
            vec![launched(FakeChannel::finished(&[
                r#"{"event":"error","message":"stop here","player":null}"#,
            ]))],
            DEADLINE,
        )
        .await;
        let roms = BTreeMap::from([
            ("Pokemon Emerald".to_string(), PathBuf::from("/roms/e.gba")),
            ("Super Metroid".to_string(), PathBuf::from("/roms/sm.sfc")),
        ]);
        svc.create(HostRoute::Website, &roms).await;
        let calls = launches.calls();
        assert_eq!(
            calls[1][3..],
            [
                "--rom",
                "Pokemon Emerald",
                "/roms/e.gba",
                "/p/ash.yaml",
                "/p/misty.yaml"
            ]
        );
    }

    #[tokio::test]
    async fn this_mac_route_serves_and_stops() {
        let (server, lines) = FakeChannel::new();
        let (svc, launches) = with_players(
            vec![
                launched(FakeChannel::finished(&[GENERATED_LINE])),
                launched((server.clone(), lines)),
            ],
            DEADLINE,
        )
        .await;
        let creating = create_in_background(
            &svc,
            HostRoute::ThisComputer {
                password: "pw".into(),
            },
        );
        server.push(r#"{"event":"serving","port":38281,"addresses":["192.168.1.5"]}"#);
        eventually(|| matches!(phase(&svc), HostPhase::Hosted { .. })).await;
        let calls = launches.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(
            calls[2],
            [
                "serve",
                "/tmp/hosted/g/AP_1.zip",
                "--host",
                "0.0.0.0",
                "--port",
                "38281",
                "--password",
                "pw"
            ]
        );
        assert_eq!(
            phase(&svc),
            HostPhase::Hosted {
                game: HostedGame {
                    link: "192.168.1.5:38281".into(),
                    address: "192.168.1.5:38281".into(),
                    join_address: "127.0.0.1:38281".into(),
                    password: Some("pw".into()),
                    on_this_computer: true,
                }
            }
        );
        svc.stop();
        assert!(server.is_stopped());
        server.finish();
        creating.await.unwrap();
        assert_eq!(phase(&svc), HostPhase::Collecting); // the stream ending after stop() is not a crash
        assert_eq!(svc.view().players.len(), 2);
    }

    #[tokio::test]
    async fn create_into_generates_into_the_given_folder_and_remembers_the_zip() {
        let (svc, launches) = with_players(
            vec![
                launched(FakeChannel::finished(&[GENERATED_LINE])),
                launched(FakeChannel::finished(&[
                    r#"{"event":"room","url":"https://archipelago.gg/room/R1","address":"archipelago.gg:38281"}"#,
                ])),
            ],
            DEADLINE,
        )
        .await;
        svc.create_into(
            HostRoute::Website,
            PathBuf::from("/tmp/hosted/chosen"),
            &BTreeMap::new(),
        )
        .await;
        assert_eq!(launches.calls()[1][2], "/tmp/hosted/chosen");
        assert_eq!(
            svc.generated(),
            Some(PathBuf::from("/tmp/hosted/g/AP_1.zip"))
        );
    }

    #[tokio::test]
    async fn serve_kept_serves_the_zip_on_the_given_port_without_generating() {
        let (server, lines) = FakeChannel::new();
        let (svc, launches) = service(vec![launched((server.clone(), lines))], DEADLINE);
        let player = HostPlayer {
            id: "p1".into(),
            file: "/k/ash.yaml".into(),
            name: "Ash".into(),
            game: "Pokemon Emerald".into(),
        };
        let serving = tokio::spawn({
            let svc = svc.clone();
            let players = vec![player.clone()];
            async move {
                svc.serve_kept(PathBuf::from("/k/AP_1.zip"), String::new(), 40000, players)
                    .await
            }
        });
        server.push(r#"{"event":"serving","port":40000,"addresses":[]}"#);
        eventually(|| matches!(phase(&svc), HostPhase::Hosted { .. })).await;
        assert_eq!(
            launches.calls(),
            vec![vec![
                "serve",
                "/k/AP_1.zip",
                "--host",
                "0.0.0.0",
                "--port",
                "40000"
            ]]
        );
        assert_eq!(svc.view().players, vec![player]);
        assert!(matches!(
            phase(&svc),
            HostPhase::Hosted { game } if game.join_address == "127.0.0.1:40000"
        ));
        svc.stop();
        assert!(server.is_stopped());
        server.finish();
        serving.await.unwrap();
    }

    #[tokio::test]
    async fn server_that_exits_is_reported() {
        let (server, lines) = FakeChannel::new();
        let (svc, _) = with_players(
            vec![
                launched(FakeChannel::finished(&[GENERATED_LINE])),
                launched((server.clone(), lines)),
            ],
            DEADLINE,
        )
        .await;
        let creating = create_in_background(
            &svc,
            HostRoute::ThisComputer {
                password: String::new(),
            },
        );
        server.push(r#"{"event":"serving","port":5000,"addresses":[]}"#);
        eventually(|| matches!(phase(&svc), HostPhase::Hosted { .. })).await;
        match phase(&svc) {
            HostPhase::Hosted { game } => {
                assert!(game.link == "127.0.0.1:5000" && game.password.is_none())
            }
            other => panic!("expected hosted, got {other:?}"),
        }
        server.finish();
        creating.await.unwrap();
        assert_eq!(
            phase(&svc),
            HostPhase::Failed {
                message: server_stopped(Os::MacOs),
                player: None,
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn server_that_never_starts_times_out() {
        let (server, lines) = FakeChannel::new();
        let (svc, _) = with_players(
            vec![
                launched(FakeChannel::finished(&[GENERATED_LINE])),
                launched((server.clone(), lines)),
            ],
            Duration::from_secs(5),
        )
        .await;
        let creating = create_in_background(
            &svc,
            HostRoute::ThisComputer {
                password: String::new(),
            },
        );
        let starting_phase = HostPhase::Creating {
            message: starting(Os::MacOs),
        };
        eventually(|| phase(&svc) == starting_phase).await;
        settle().await;
        assert_eq!(phase(&svc), starting_phase);
        tokio::time::advance(Duration::from_secs(5)).await;
        let slow = HostPhase::Failed {
            message: slow_start(Os::MacOs),
            player: None,
        };
        eventually(|| phase(&svc) == slow).await;
        assert_eq!(phase(&svc), slow);
        assert!(server.is_stopped());
        server.finish();
        creating.await.unwrap();
        assert_eq!(phase(&svc), slow);
    }

    #[tokio::test(start_paused = true)]
    async fn deadline_after_starting_does_nothing() {
        let (server, lines) = FakeChannel::new();
        let (svc, _) = with_players(
            vec![
                launched(FakeChannel::finished(&[GENERATED_LINE])),
                launched((server.clone(), lines)),
            ],
            Duration::from_secs(5),
        )
        .await;
        let creating = create_in_background(
            &svc,
            HostRoute::ThisComputer {
                password: String::new(),
            },
        );
        server.push(r#"{"event":"serving","port":5000,"addresses":["10.0.0.2"]}"#);
        eventually(|| matches!(phase(&svc), HostPhase::Hosted { .. })).await;
        settle().await;
        tokio::time::advance(Duration::from_secs(5)).await;
        settle().await;
        assert!(
            matches!(phase(&svc), HostPhase::Hosted { .. }),
            "deadline ended a running game: {:?}",
            phase(&svc)
        );
        assert!(!server.is_stopped());
        svc.stop();
        server.finish();
        creating.await.unwrap();
    }

    #[tokio::test]
    async fn missing_helper_says_so() {
        let (svc, _) = service(vec![], DEADLINE);
        svc.add(vec![PathBuf::from("/p/ash.yaml")]).await;
        assert_eq!(
            phase(&svc),
            HostPhase::Failed {
                message: MISSING_HELPER.into(),
                player: None,
            }
        );
    }

    #[test]
    fn decodes_every_event() {
        assert_eq!(
            decode_host_event(r#"{"event":"progress","message":"x"}"#),
            Some(HostEvent::Progress("x".into()))
        );
        assert_eq!(
            decode_host_event(r#"{"event":"error","message":"m","player":null}"#),
            Some(HostEvent::Error {
                message: "m".into(),
                player: None,
            })
        );
        assert_eq!(
            decode_host_event(r#"{"event":"serving","port":1,"addresses":["a"]}"#),
            Some(HostEvent::Serving {
                port: 1,
                addresses: vec!["a".into()],
            })
        );
        assert_eq!(decode_host_event("not json"), None);
        assert_eq!(decode_host_event(r#"{"event":"room","url":"u"}"#), None);
    }

    #[test]
    fn windows_says_this_computer() {
        assert_eq!(
            server_stopped(Os::Windows),
            "The game on this computer stopped unexpectedly."
        );
        assert_eq!(
            slow_start(Os::Windows),
            "The game on this computer didn't start in time."
        );
        assert_eq!(starting(Os::Windows), "Starting the game on this computer…");
    }

    #[test]
    fn civil_dates_from_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
    }

    #[test]
    fn folder_name_has_date_time_and_four_id_characters() {
        let name = folder_name();
        assert_eq!(name.len(), 22);
        assert_eq!(&name[4..5], "-");
        assert_eq!(&name[10..11], " ");
        assert_eq!(&name[17..18], " ");
    }
}
