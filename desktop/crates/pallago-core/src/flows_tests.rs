// flows: the games pallago remembers and the start that runs them, end to end against fake
// processes, a fake game folder and the fake installer. Included into app.rs's tests.

use crate::api::{
    GameStart, HostPhase, HostRoute, StartAsk, StartFix, StartStep, StartStepView, StartView, StepState,
};
use crate::games;
use crate::recipe_setup::tests::{FakeInstaller, mod_zip, recipe_text, tool_zip};
use crate::recipe_setup::{LaunchSpec, RunResult, RunSpec, Runner};
use crate::seams::{HelperChannel, HelperConfig, Launched, Launcher, Transport};
use std::io::{self, Cursor};

/// What host.py's generate and serve answer in a test.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Works,
    Fails,
    /// Never answers: the run waits until it is cancelled.
    Silent,
    /// Answers a second late: the run is held while another join happens meanwhile.
    Late,
}

#[derive(Clone, Copy)]
struct Host {
    generate: Answer,
    serve: Answer,
    /// The website room's upload, for a game set up for friends on archipelago.gg.
    // friends:
    upload: Answer,
    /// The port the room reports it serves on.
    port: u16,
    /// The game's own launch fails.
    spawn_fails: bool,
    // snes-sni: the room's game is Super Metroid (a .apsm patch) instead of Pokemon Emerald.
    snes: bool,
    // finished-rom: the room's game is Final Fantasy Mystic Quest (a .apmq patch).
    mystic: bool,
}

impl Host {
    fn works() -> Host {
        Host {
            generate: Answer::Works,
            serve: Answer::Works,
            upload: Answer::Works,
            port: 38281,
            spawn_fails: false,
            snes: false,
            mystic: false,
        }
    }
}

/// Answers host.py's generate and serve itself and sends every other launch to the scripted
/// fakes, so the room can fail, stay silent or come up on another port.
struct HostLauncher {
    scripted: Arc<FakeLauncher>,
    calls: Mutex<Vec<Vec<String>>>,
    host: Host,
}

impl HostLauncher {
    /// host.py's arguments for each launch with this subcommand, such as "generate".
    fn host_calls(&self, subcommand: &str) -> Vec<Vec<String>> {
        lock(&self.calls)
            .iter()
            .filter(|args| args.get(1).is_some_and(|arg| arg == subcommand))
            .cloned()
            .collect()
    }

    // finished-rom: play.py's calls with this subcommand, such as "patch".
    fn play_calls(&self, subcommand: &str) -> Vec<Vec<String>> {
        lock(&self.calls)
            .iter()
            .filter(|args| {
                args.first().is_some_and(|script| script.ends_with("play.py"))
                    && args.get(1).is_some_and(|arg| arg == subcommand)
            })
            .cloned()
            .collect()
    }
}

fn answer_with(lines: &[String]) -> Launched {
    let (channel, lines_out) = FakeChannel::new();
    for line in lines {
        channel.push(line);
    }
    channel.finish();
    let channel: Arc<dyn HelperChannel> = channel;
    (channel, lines_out)
}

fn open_channel(lines: &[String]) -> Launched {
    let (channel, lines_out) = FakeChannel::new();
    for line in lines {
        channel.push(line);
    }
    let channel: Arc<dyn HelperChannel> = channel;
    (channel, lines_out)
}

// snes-sni: a Super Metroid room's zip: its patch is the .apsm file the scripted play.py reads as SNES.
fn snes_game_zip() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [("AP_4711.archipelago", &b"config"[..]), ("AP_4711_P1_Bridge.apsm", b"patch")] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

// finished-rom: a Mystic Quest room's zip: its patch is the .apmq file the scripted play.py reads.
fn mystic_zip() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [("AP_4711.archipelago", &b"config"[..]), ("AP_4711_P1_Bridge.apmq", b"patch")] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn game_zip() -> Vec<u8> {
    let entries: [(&str, &[u8]); 3] = [
        ("AP_4711.archipelago", b"config"),
        ("AP_4711_P1_Bridge.apemerald", b"patch"),
        // friends: the file Mara's game needs; Sam's game needs none.
        ("AP_4711_P2_Mara.aplttp", b"mara"),
    ];
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

impl Launcher for HostLauncher {
    fn launch(&self, config: &HelperConfig) -> io::Result<Launched> {
        let is_host = config
            .arguments
            .first()
            .is_some_and(|script| script.ends_with("host.py"));
        if !is_host {
            // finished-rom: play.py's calls are recorded too, so a test can see which ran.
            lock(&self.calls).push(config.arguments.clone());
            // invited: a friend's file whose player name pallago would refuse.
            let info = config.arguments.get(1).is_some_and(|a| a == "info");
            if info && config.arguments.get(2).is_some_and(|p| p.contains("reserved")) {
                let line = json!({
                    "game": "Pokemon Emerald", "player_name": "Archipelago", "server": ADDRESS,
                    "base_checksum": "", "result_file_ending": ".gba",
                });
                return Ok(answer_with(&[line.to_string()]));
            }
            // invited: a friend's file read slowly, so another start can begin meanwhile.
            if info && config.arguments.get(2).is_some_and(|p| p.contains("slow")) {
                let (channel, lines) = FakeChannel::new();
                let later = channel.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    later.push(&json!({
                        "game": "Pokemon Emerald", "player_name": "Bridge", "server": ADDRESS,
                        "base_checksum": "", "result_file_ending": ".gba",
                    }).to_string());
                    later.finish();
                });
                let channel: Arc<dyn HelperChannel> = channel;
                return Ok((channel, lines));
            }
            return self.scripted.launch(config);
        }
        lock(&self.calls).push(config.arguments.clone());
        let arg = |i: usize| config.arguments.get(i).cloned().unwrap_or_default();
        match arg(1).as_str() {
            "generate" => match self.host.generate {
                Answer::Works => {
                    let folder = PathBuf::from(arg(3));
                    fs::create_dir_all(&folder)?;
                    let zip = folder.join("AP_4711.zip");
                    // snes-sni: the SNES room's zip instead.
                    let bytes = if self.host.mystic {
                        mystic_zip()
                    } else if self.host.snes {
                        snes_game_zip()
                    } else {
                        game_zip()
                    };
                    fs::write(&zip, bytes)?;
                    let line = json!({"event": "generated", "path": zip}).to_string();
                    Ok(answer_with(&[line]))
                }
                Answer::Fails => Ok(answer_with(&[
                    json!({"event": "error", "message": "The shuffle broke."}).to_string(),
                ])),
                Answer::Silent => Ok(open_channel(&[])),
                Answer::Late => {
                    let folder = PathBuf::from(arg(3));
                    fs::create_dir_all(&folder)?;
                    let zip = folder.join("AP_4711.zip");
                    fs::write(&zip, game_zip())?;
                    let (channel, lines) = FakeChannel::new();
                    let later = channel.clone();
                    let line = json!({"event": "generated", "path": zip}).to_string();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        later.push(&line);
                        later.finish();
                    });
                    let channel: Arc<dyn HelperChannel> = channel;
                    Ok((channel, lines))
                }
            },
            "serve" => Ok(match self.host.serve {
                Answer::Works | Answer::Late => {
                    let port = self.host.port;
                    open_channel(&[
                        json!({"event": "serving", "port": port, "addresses": []}).to_string()
                    ])
                }
                Answer::Fails => answer_with(&[
                    json!({"event": "error", "message": "The serve broke."}).to_string(),
                ]),
                Answer::Silent => open_channel(&[]),
            }),
            // friends: the players of each file, as host.py reads its name and game.
            "inspect" => {
                let files = config.arguments.get(2..).unwrap_or_default();
                let texts: Vec<String> = files
                    .iter()
                    .map(|f| fs::read_to_string(f).unwrap_or_default())
                    .collect();
                // friends: a helper that never answers, and one that answers a second late.
                if texts.iter().any(|t| t.contains("silent")) {
                    return Ok(open_channel(&[]));
                }
                let mut players = Vec::new();
                let mut problems = Vec::new();
                for (file, text) in files.iter().zip(&texts) {
                    let (name, game) = friend_fields(text);
                    if text.trim() == "broken" {
                        problems.push(json!({"file": file, "message": "x.yaml isn't a player file pallago can read."}));
                    } else if game == "Unknown Game" {
                        problems.push(json!({"file": file, "message": "x.yaml is for Unknown Game, a game pallago doesn't have.", "game": "Unknown Game"}));
                    } else {
                        let count = if text.contains("two players") { 2 } else { 1 };
                        for i in 0..count {
                            let player = if i == 0 { name.clone() } else { format!("{name}2") };
                            let mut entry = json!({"file": file, "name": player, "game": game});
                            // rom-warning: the game host.py's dry run says can't shuffle without its ROM.
                            if game == ROM_GAME || game == UNLISTED_ROM_GAME {
                                entry["needs_rom"] = json!(true);
                            }
                            players.push(entry);
                        }
                    }
                }
                let line = json!({"event": "players", "players": players, "problems": problems})
                    .to_string();
                if texts.iter().any(|t| t.contains("slow")) {
                    let (channel, lines) = FakeChannel::new();
                    let later = channel.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        later.push(&line);
                        later.finish();
                    });
                    let channel: Arc<dyn HelperChannel> = channel;
                    return Ok((channel, lines));
                }
                Ok(answer_with(&[line]))
            }
            "upload" => Ok(match self.host.upload {
                Answer::Works | Answer::Late => answer_with(&[
                    json!({"event": "room", "url": ROOM_PAGE, "address": ADDRESS}).to_string()
                ]),
                Answer::Fails => answer_with(&[
                    json!({"event": "error", "message": "The upload broke."}).to_string()
                ]),
                Answer::Silent => open_channel(&[]),
            }),
            _ => self.scripted.launch(config),
        }
    }
}

// friends: the name and game lines of a settings file, as host.py reads them.
fn friend_fields(text: &str) -> (String, String) {
    let field = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    };
    (field("name:"), field("game:"))
}

/// The catalog answers by command: the games, each game's options and the settings file.
fn flows_catalog() -> CatalogRun {
    Arc::new(
        |arguments: Vec<String>,
         _input: Option<Vec<u8>>|
         -> BoxFuture<'static, Result<Vec<u8>, CatalogError>> {
            let reply = match arguments.first().map(String::as_str) {
                Some("games") => json!({
                    "version": "0.6.9",
                    "games": ["Pokemon Emerald", "Fake Game"],
                    "installed": [],
                    "world_versions": {"Fake Game": "7.4.25"},
                }),
                Some("options") => json!({
                    "game": arguments.get(1).cloned().unwrap_or_default(),
                    "groups": [{"name": "Game Options", "collapsed": false, "options": [
                        {"key": "goal", "name": "Goal", "description": "", "type": "choice", "default": 0,
                         "choices": [{"value": 0, "label": "Win"}, {"value": 1, "label": "Beat the Elite"}]}
                    ]}],
                }),
                Some("write") => json!({"yaml": "name: Bridge\ngame: Fake Game\n"}),
                _ => json!({"error": "unknown command"}),
            };
            Box::pin(async move { Ok(reply.to_string().into_bytes()) })
        },
    )
}

/// The app the flows run in: a manual PC recipe, the fakes, and a room that behaves as `host`
/// says. `present` are the files that exist on this fake computer.
struct Flow {
    app: App,
    sink: Arc<Recorder>,
    connector: Arc<FakeConnector>,
    launcher: Arc<HostLauncher>,
    // invited:
    fetch: Arc<FakeFetch>,
    /// How many times the game's own launch was started.
    spawns: Arc<Mutex<usize>>,
    /// One sender per PC game started: sending (or dropping) it ends that game.
    ends: Arc<Mutex<Vec<tokio::sync::oneshot::Sender<()>>>>,
}

fn flow_app(dir: &Path, host: Host, present: Vec<PathBuf>) -> Flow {
    flow_app_with(dir, host, present, vec![FakeTransport::new(&HANDSHAKE, false)])
}

/// As `flow_app`, with the tracker's connections answered by `transports` in turn.
fn flow_app_with(
    dir: &Path,
    host: Host,
    present: Vec<PathBuf>,
    transports: Vec<Arc<FakeTransport>>,
) -> Flow {
    let home = dir.join("home");
    let mut parts = Parts::new(&home);
    parts.present = present;
    parts.catalog = Some(flows_catalog());
    parts.connector = FakeConnector::new(transports, &[]);
    for (name, bytes) in [("tool", tool_zip()), ("mod", mod_zip())] {
        let url = format!("https://github.com/o/r/releases/download/1/{name}.zip");
        parts.fetch.answer(&url, 200, bytes);
    }
    parts.recipes = vec![recipe_text(|v| {
        v["connect"] = json!({"how": "manual", "note": "Type them in."});
    })];
    // rom-onboarding: the RetroArch build a player without one gets, and its AppImage step.
    parts.retroarch_build = Some(test_build());
    parts.recipe_runner = Arc::new(AppImageRunner(FakeInstaller::new(false)));
    // snes-sni: the SNI build a SNES game downloads, served as its archive.
    parts.sni_build = Some(test_sni_build());
    parts.fetch.answer(SNI_URL, 200, SNI_ARCHIVE);
    let spawns = Arc::new(Mutex::new(0usize));
    let counted = spawns.clone();
    let ends = Arc::new(Mutex::new(Vec::new()));
    let open = ends.clone();
    parts.recipe_spawn = Arc::new(move |_: &LaunchSpec| {
        if host.spawn_fails {
            return Err(io::Error::other("boom"));
        }
        *lock(&counted) += 1;
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        lock(&open).push(end);
        Ok(Box::pin(async move {
            let _ = ended.await;
        }) as BoxFuture<'static, ()>)
    });
    let launcher = Arc::new(HostLauncher {
        scripted: scripted_launcher(),
        calls: Mutex::new(Vec::new()),
        host,
    });
    let connector = parts.connector.clone();
    let fetch = parts.fetch.clone();
    let sink = Recorder::new();
    let mut deps = parts.deps();
    deps.launcher = launcher.clone();
    // rom-onboarding: pallago's own RetroArch is written to the real temp disk under the data folder.
    let fake = deps.retroarch.file_exists.clone();
    let data = dir.join("data");
    deps.retroarch.file_exists =
        Arc::new(move |p: &Path| fake(p) || (p.starts_with(&data) && p.exists()));
    let app = App::with_deps(
        AppOptions {
            data_dir: dir.join("data"),
            helper: Some(make_helper(dir)),
            sink: sink.clone(),
        },
        deps,
    );
    Flow {
        app,
        sink,
        connector,
        launcher,
        fetch,
        spawns,
        ends,
    }
}

// rom-onboarding:
/// The Linux RetroArch archive the tests serve: the fixture the retroarch_install tests unpack.
const RETROARCH_7Z: &[u8] = include_bytes!("testdata/retroarch-linux.7z");
const RETROARCH_URL: &str = "https://buildbot.libretro.com/stable/1.22.2/linux/x86_64/RetroArch.7z";

// rom-onboarding:
fn test_build() -> crate::retroarch_install::RetroArchBuild {
    crate::retroarch_install::RetroArchBuild {
        version: "1.22.2".into(),
        url: RETROARCH_URL.into(),
        size: RETROARCH_7Z.len() as u64,
        sha256: crate::community::sha256_hex(RETROARCH_7Z),
    }
}

// snes-sni: a made-up SNI archive, so its checksum is the one the test build pins.
const SNI_ARCHIVE: &[u8] = b"sni archive bytes";
const SNI_URL: &str = "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-linux-amd64-notray.tar.xz";

// snes-sni:
fn test_sni_build() -> crate::sni::SniBuild {
    crate::sni::SniBuild {
        version: crate::sni::VERSION.into(),
        url: SNI_URL.into(),
        size: SNI_ARCHIVE.len() as u64,
        sha256: crate::community::sha256_hex(SNI_ARCHIVE),
    }
}

/// The AppImage's `--appimage-extract` leaves its program, as the real one does; other programs
/// go to the fake installer.
// rom-onboarding:
struct AppImageRunner(FakeInstaller);

impl Runner for AppImageRunner {
    fn run(&self, spec: RunSpec) -> BoxFuture<'_, io::Result<RunResult>> {
        // snes-sni: tar writes SNI's program into the folder it unpacks to.
        if spec.program.to_string_lossy() == "tar" {
            fs::write(spec.dir.join("sni"), "sni program").unwrap();
            return Box::pin(async {
                Ok(RunResult { code: Some(0), timed_out: false, output: Vec::new() })
            });
        }
        if spec.program.to_string_lossy().ends_with(".AppImage") {
            let root = spec.dir.join("squashfs-root");
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("AppRun"), "run").unwrap();
            return Box::pin(async {
                Ok(RunResult { code: Some(0), timed_out: false, output: Vec::new() })
            });
        }
        self.0.run(spec)
    }
}

/// A PC game's folder, found by its marker file.
fn fake_game(dir: &Path) -> PathBuf {
    let game = dir.join("Fake Game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("Game.dll"), "game").unwrap();
    fs::write(game.join("Game.deps.json"), "{\"deps\": 1}").unwrap();
    fs::write(game.join("Launcher"), "#!original launcher").unwrap();
    game
}

/// Points the test recipe at a folder with the game in it, so the recipe is found.
async fn find_recipe(app: &App, dir: &Path) {
    let game = fake_game(dir);
    app.recipe_choose_folder("fake".into(), game.to_string_lossy().into_owned())
        .await
        .unwrap();
}

/// Polls the start's view on the paused clock until `done` holds.
async fn wait_for_start(app: &App, done: impl Fn(&StartView) -> bool) -> StartView {
    for _ in 0..2000 {
        if let Some(view) = app.game_start_view().await
            && done(&view)
        {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the start never reached the expected state: {:?}", app.game_start_view().await);
}

/// Waits until the start is ready, launches the game, then waits until it is done.
async fn launch_when_ready(app: &App, id: &str) -> StartView {
    wait_for_start(app, |v| v.ready).await;
    app.game_launch(id.to_string()).await.unwrap();
    wait_for_start(app, |v| v.done).await
}

fn step_of(view: &StartView, which: StartStep) -> &StartStepView {
    view.steps.iter().find(|s| s.step == which).unwrap()
}

fn states(view: &StartView) -> Vec<StepState> {
    view.steps.iter().map(|s| s.state.clone()).collect()
}

// rom-onboarding:
/// How many times the start asked to install RetroArch.
fn retroarch_asks(sink: &Recorder) -> usize {
    lock(&sink.0)
        .iter()
        .filter(|e| {
            matches!(e, Event::Start(v) if matches!(v.ask, Some(StartAsk::InstallRetroArch { .. })))
        })
        .count()
}

fn is_allow(view: &StartView) -> bool {
    matches!(view.ask, Some(StartAsk::Allow { .. }))
}

/// How many times the start asked to set the PC game up.
fn allow_asks(sink: &Recorder) -> usize {
    lock(&sink.0)
        .iter()
        .filter(|e| matches!(e, Event::Start(v) if is_allow(v)))
        .count()
}

fn game_folder(dir: &Path, id: &str) -> PathBuf {
    games::folder(&dir.join("data"), id).unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_pc_game_goes_from_new_to_the_tracker_and_asks_once() {
    let dir = temp_dir("flows-pc");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    assert!(saved.starting);

    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &saved.id).await;

    assert_eq!(allow_asks(&flow.sink), 1, "the PC game asks once");
    assert_eq!(
        states(&view),
        [
            StepState::Done,
            StepState::Done,
            StepState::Done,
            StepState::Done
        ]
    );
    assert!(!view.running);
    // The test recipe is manual, so the player types the room's details into the game.
    assert!(view.in_game.is_some());
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    let folder = game_folder(&dir, &saved.id);
    assert!(folder.join("player.yaml").exists());
    assert!(folder.join("AP_4711.zip").exists());
    let listed = flow.app.games().await;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].played_ms.is_some());
    assert!(!listed[0].starting);
}

#[tokio::test(start_paused = true)]
async fn a_pc_game_stops_ready_and_launches_only_when_asked() {
    let dir = temp_dir("flows-pc-ready");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();

    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let ready = wait_for_start(&flow.app, |v| v.ready).await;

    assert!(!ready.running);
    assert!(!ready.done);
    assert_eq!(step_of(&ready, StartStep::Launch).state, StepState::Waiting);
    assert_eq!(*lock(&flow.spawns), 0, "the game is not started before launch");
    assert_eq!(
        states(&ready)[..3],
        [StepState::Done, StepState::Done, StepState::Done]
    );
    assert!(ready.in_game.is_some(), "the player sees what to type before launching");
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    // The fake recipe's launch is not recorded, so the Launch step is the only sign it has not run.

    flow.app.game_launch(saved.id.clone()).await.unwrap();
    let view = wait_for_start(&flow.app, |v| v.done).await;

    assert_eq!(
        states(&view),
        [
            StepState::Done,
            StepState::Done,
            StepState::Done,
            StepState::Done
        ]
    );
    assert!(!view.running);
    assert!(view.ready);
    assert_eq!(*lock(&flow.spawns), 1, "launch starts the game once");
    assert_eq!(flow.connector.urls().len(), 1, "launching never joins");
}

#[tokio::test(start_paused = true)]
async fn a_launched_game_is_not_launched_twice() {
    let dir = temp_dir("flows-launch-twice");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &saved.id).await;

    assert!(flow.app.game_launch(saved.id.clone()).await.is_err());
    wait_for_start(&flow.app, |v| v.done && !v.running).await;
    assert_eq!(*lock(&flow.spawns), 1, "a second launch starts no second copy");
}

#[tokio::test(start_paused = true)]
async fn a_forgotten_game_fails_its_launch_in_words() {
    let dir = temp_dir("flows-launch-forgotten");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.ready).await;

    flow.app.game_forget(saved.id.clone()).await.unwrap();
    flow.app.game_launch(saved.id.clone()).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;

    assert_eq!(
        step_of(&view, StartStep::Launch).state,
        StepState::Failed {
            message: "pallago doesn't remember that game.".into()
        }
    );
    assert_eq!(*lock(&flow.spawns), 0);
}

#[tokio::test(start_paused = true)]
async fn stop_during_a_launch_changes_nothing() {
    let dir = temp_dir("flows-launch-stop");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.ready).await;

    flow.app.game_launch(saved.id.clone()).await.unwrap();
    flow.app.game_cancel().await;
    let view = wait_for_start(&flow.app, |v| v.done).await;

    assert_eq!(step_of(&view, StartStep::Launch).state, StepState::Done);
    assert_eq!(*lock(&flow.spawns), 1, "the launch still runs once");
}

#[tokio::test(start_paused = true)]
async fn a_rom_game_stops_on_its_checklist_then_reaches_the_tracker() {
    let dir = temp_dir("flows-rom");
    let home = dir.join("home");
    let core = home.join(".config/retroarch/cores/mgba_libretro.so");
    let info = home.join(".config/retroarch/cores/mgba_libretro.info");
    let good = dir.join("emerald.good.gba");
    fs::write(&good, "rom").unwrap();
    let flow = flow_app(
        &dir,
        Host::works(),
        vec![PathBuf::from(RETROARCH), core, info],
    );
    let app = &flow.app;
    let saved = app
        .game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    let stopped = wait_for_start(app, |v| !v.running).await;
    assert_eq!(
        states(&stopped),
        [
            StepState::Done,
            StepState::Done,
            StepState::Failed {
                message: "Pokemon Emerald needs one more thing before it can start.".into()
            },
            StepState::Waiting
        ]
    );
    assert_eq!(
        step_of(&stopped, StartStep::SetUp).fix,
        Some(StartFix::Checklist)
    );

    app.play_choose_retroarch(RETROARCH.into()).await;
    app.play_choose_rom(good.to_string_lossy().into_owned())
        .await;
    app.game_start(saved.id.clone()).await.unwrap();
    let view = launch_when_ready(app, &saved.id).await;

    assert_eq!(
        flow.launcher.host_calls("generate").len(),
        1,
        "shuffled once"
    );
    assert_eq!(flow.launcher.host_calls("serve").len(), 1, "served once");
    assert_eq!(flow.connector.urls().len(), 1);
    assert!(
        game_folder(&dir, &saved.id)
            .join("AP_4711_P1_Bridge.apemerald")
            .exists()
    );
    assert!(
        view.in_game.is_none(),
        "a ROM game is launched, not typed in"
    );
}

#[tokio::test(start_paused = true)]
async fn a_rom_game_waits_for_launch() {
    let dir = temp_dir("flows-rom-ready");
    let home = dir.join("home");
    let core = home.join(".config/retroarch/cores/mgba_libretro.so");
    let info = home.join(".config/retroarch/cores/mgba_libretro.info");
    let good = dir.join("emerald.good.gba");
    fs::write(&good, "rom").unwrap();
    let flow = flow_app(
        &dir,
        Host::works(),
        vec![PathBuf::from(RETROARCH), core, info],
    );
    let app = &flow.app;
    let saved = app
        .game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| !v.running).await;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.play_choose_rom(good.to_string_lossy().into_owned())
        .await;
    app.game_start(saved.id.clone()).await.unwrap();

    let ready = wait_for_start(app, |v| v.ready).await;
    assert!(!ready.running && !ready.done);
    assert_eq!(step_of(&ready, StartStep::Launch).state, StepState::Waiting);
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    assert!(
        !app.inner.supervisor.steps().contains(&StepState::Done),
        "the game is not running before launch"
    );

    app.game_launch(saved.id.clone()).await.unwrap();
    let view = wait_for_start(app, |v| v.done).await;
    assert_eq!(
        states(&view),
        [StepState::Done, StepState::Done, StepState::Done, StepState::Done]
    );
    assert_eq!(flow.launcher.host_calls("generate").len(), 1, "shuffled once");
    assert_eq!(flow.connector.urls().len(), 1, "launching never joins");
    // rom-onboarding: with RetroArch and the core there, no question is asked.
    assert_eq!(retroarch_asks(&flow.sink), 0);
}

// rom-onboarding:
/// Remembers `game`'s ROM as a good file in the data folder, so the start needs no ROM picked.
fn remember_rom(dir: &Path, game: &str) -> PathBuf {
    let good = dir.join("emerald.good.gba");
    fs::write(&good, "rom").unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    let settings = json!({"roms": {format!("rom.{game}"): good.to_string_lossy()}});
    fs::write(dir.join("data/settings.json"), settings.to_string()).unwrap();
    good
}

// rom-onboarding:
/// Serves the fake internet's RetroArch archive and the core and info files for it.
fn answer_retroarch(flow: &Flow) {
    flow.fetch.answer(RETROARCH_URL, 200, RETROARCH_7Z);
    let core = platform::core_download_url(Os::Linux, "mgba_libretro.so");
    flow.fetch
        .answer(&core, 200, zip_with("nightly/mgba_libretro.so", b"core bytes"));
    flow.fetch
        .answer(platform::CORE_INFO_URL, 200, zip_with("mgba_libretro.info", b"info text"));
}

// rom-onboarding:
#[tokio::test(start_paused = true)]
async fn two_concurrent_retroarch_installs_fetch_the_archive_once() {
    let dir = temp_dir("flows-rom-install-twice");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    answer_retroarch(&flow);
    let app = &flow.app;
    app.game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallRetroArch { .. }))).await;

    let noop = |_: RecipeProgress| {};
    let (first, second) = tokio::join!(
        app.inner.install_retroarch(&noop),
        app.inner.install_retroarch(&noop)
    );
    assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    let archive = flow.fetch.asked().iter().filter(|u| *u == RETROARCH_URL).count();
    assert_eq!(archive, 1, "the second install waits, then sees the first");
}

// snes-sni: the bsnes core and its info, served as the buildbot does, for an SNES game's set-up.
fn answer_snes_core(flow: &Flow) {
    let core = platform::core_file(Os::Linux, "bsnes_mercury_performance");
    flow.fetch.answer(
        &platform::core_download_url(Os::Linux, &core),
        200,
        zip_with(&format!("nightly/{core}"), b"core bytes"),
    );
    flow.fetch.answer(
        platform::CORE_INFO_URL,
        200,
        zip_with(&platform::core_info_file(&core), b"info text"),
    );
}

// snes-sni: remembers a Super Metroid ROM as a good file, so the start needs no ROM picked.
fn remember_snes_rom(dir: &Path) {
    let good = dir.join("metroid.good.sfc");
    fs::write(&good, "rom").unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    let settings = json!({"roms": {"rom.Super Metroid": good.to_string_lossy()}});
    fs::write(dir.join("data/settings.json"), settings.to_string()).unwrap();
}

// snes-sni: the bsnes core and info already in RetroArch's folders under the test's home.
fn snes_present(dir: &Path) -> Vec<PathBuf> {
    let cores = dir.join("home/.config/retroarch/cores");
    let core = platform::core_file(Os::Linux, "bsnes_mercury_performance");
    vec![
        PathBuf::from(RETROARCH),
        cores.join(&core),
        cores.join(platform::core_info_file(&core)),
    ]
}

// snes-sni: how many times the start asked to install SNI.
fn sni_asks(sink: &Recorder) -> usize {
    lock(&sink.0)
        .iter()
        .filter(|e| {
            matches!(e, Event::Start(v) if matches!(v.ask, Some(StartAsk::InstallSni { .. })))
        })
        .count()
}

// snes-sni:
#[tokio::test(start_paused = true)]
async fn an_snes_game_asks_once_for_sni_and_is_ready_after_it_downloads() {
    let dir = temp_dir("flows-sni");
    remember_snes_rom(&dir);
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, snes_present(&dir));
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    let saved = app
        .game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    let asking = wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallSni { .. }))).await;
    let Some(StartAsk::InstallSni { version, retroarch, folder, .. }) = asking.ask else {
        panic!("not asked");
    };
    assert_eq!(version, "0.0.100");
    assert_eq!(retroarch, None, "RetroArch is already here");
    assert!(folder.ends_with("sni"), "{folder}");
    app.game_answer(true).await;

    let ready = wait_for_start(app, |v| v.ready).await;
    assert!(ready.ask.is_none() && ready.setup.is_none());
    assert_eq!(sni_asks(&flow.sink), 1, "asked once");
    assert_eq!(retroarch_asks(&flow.sink), 0);
    assert!(flow.fetch.asked().iter().any(|url| url == SNI_URL));
    let program = crate::sni::program_path(Os::Linux, &dir.join("data/sni"));
    assert!(program.is_file(), "{}", program.display());
    let view = launch_when_ready(app, &saved.id).await;
    assert!(view.done);
}

// snes-sni:
#[tokio::test(start_paused = true)]
async fn an_snes_game_with_no_retroarch_and_no_sni_asks_once_for_both() {
    let dir = temp_dir("flows-sni-both");
    remember_snes_rom(&dir);
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, Vec::new());
    answer_retroarch(&flow);
    answer_snes_core(&flow);
    let app = &flow.app;
    app.game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    let asking = wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallSni { .. }))).await;
    let Some(StartAsk::InstallSni { retroarch: Some(offer), .. }) = asking.ask else {
        panic!("not asked for both: {:?}", asking.ask);
    };
    assert_eq!(offer.version, "1.22.2");
    assert!(offer.folder.ends_with("retroarch"), "{}", offer.folder);
    app.game_answer(true).await;

    wait_for_start(app, |v| v.ready).await;
    assert_eq!(sni_asks(&flow.sink), 1, "one question");
    assert_eq!(retroarch_asks(&flow.sink), 0, "RetroArch was in the same question");
    let data = dir.join("data");
    assert!(data.join("retroarch/installed.json").exists());
    assert!(crate::sni::program_path(Os::Linux, &data.join("sni")).is_file());
}

// snes-sni:
#[tokio::test(start_paused = true)]
async fn not_now_on_sni_stops_the_snes_start_and_downloads_nothing() {
    let dir = temp_dir("flows-sni-not-now");
    remember_snes_rom(&dir);
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, snes_present(&dir));
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallSni { .. }))).await;

    app.game_answer(false).await;
    let stopped = wait_for_start(app, |v| !v.running).await;
    assert!(stopped.ask.is_none() && stopped.setup.is_none());
    assert!(!stopped.ready && !stopped.done);
    assert_eq!(step_of(&stopped, StartStep::SetUp).state, StepState::Waiting);
    assert!(!flow.fetch.asked().iter().any(|url| url == SNI_URL));
    assert!(!dir.join("data/sni").exists());
}

// snes-sni:
#[tokio::test(start_paused = true)]
async fn an_sni_download_that_does_not_match_fails_set_up_with_retry() {
    let dir = temp_dir("flows-sni-mismatch");
    remember_snes_rom(&dir);
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, snes_present(&dir));
    flow.fetch.answer(SNI_URL, 200, vec![0u8; SNI_ARCHIVE.len()]);
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallSni { .. }))).await;
    app.game_answer(true).await;

    let failed = wait_for_start(app, |v| !v.running).await;
    let set_up = step_of(&failed, StartStep::SetUp);
    match &set_up.state {
        StepState::Failed { message } => {
            assert!(message.contains("wasn't the file pallago expected"), "{message}")
        }
        other => panic!("not failed: {other:?}"),
    }
    assert_eq!(set_up.fix, Some(StartFix::Retry));
    assert!(failed.setup.is_none() && !failed.done);
    assert!(!dir.join("data/sni/v0.0.100/sni").exists());
}

// snes-sni:
#[tokio::test(start_paused = true)]
async fn an_installed_sni_is_not_asked_for_or_downloaded_again() {
    let dir = temp_dir("flows-sni-installed");
    remember_snes_rom(&dir);
    let program = crate::sni::program_path(Os::Linux, &dir.join("data/sni"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(&program, "sni program").unwrap();
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, snes_present(&dir));
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    wait_for_start(app, |v| v.ready).await;
    assert_eq!(sni_asks(&flow.sink), 0);
    assert!(!flow.fetch.asked().iter().any(|url| url == SNI_URL));
}

// snes-sni: a GBA game never asks for SNI.
#[tokio::test(start_paused = true)]
async fn a_gba_game_never_asks_for_sni() {
    let dir = temp_dir("flows-sni-gba");
    remember_rom(&dir, "Pokemon Emerald");
    let home = dir.join("home");
    let core = home.join(".config/retroarch/cores/mgba_libretro.so");
    let info = home.join(".config/retroarch/cores/mgba_libretro.info");
    let flow = flow_app(&dir, Host::works(), vec![PathBuf::from(RETROARCH), core, info]);
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    wait_for_start(app, |v| v.ready).await;
    assert_eq!(sni_asks(&flow.sink), 0);
    assert!(!flow.fetch.asked().iter().any(|url| url == SNI_URL));
}

// snes-sni: a launched SNES game runs SNI's program first, then the sni-client that links to it.
#[tokio::test(start_paused = true)]
async fn an_snes_launch_runs_sni_and_the_sni_client() {
    let dir = temp_dir("flows-sni-launch");
    remember_snes_rom(&dir);
    let flow = flow_app(&dir, Host { snes: true, ..Host::works() }, snes_present(&dir));
    let app = &flow.app;
    app.play_choose_retroarch(RETROARCH.into()).await;
    let saved = app
        .game_new("Super Metroid".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallSni { .. }))).await;
    app.game_answer(true).await;
    let view = launch_when_ready(app, &saved.id).await;
    assert!(view.done);

    let configs = flow.launcher.scripted.configs();
    let program = crate::sni::program_path(Os::Linux, &dir.join("data/sni"));
    let sni = configs
        .iter()
        .find(|c| c.executable == program)
        .expect("SNI was not launched");
    assert_eq!(
        sni.environment.get("SNI_USB2SNES_LISTEN_ADDRS").map(String::as_str),
        Some("127.0.0.1:23074")
    );
    assert!(
        configs.iter().any(|c| c.arguments.iter().any(|a| a == "sni-client")),
        "the sni-client was not run"
    );
}

// rom-onboarding:
#[tokio::test(start_paused = true)]
async fn a_rom_game_with_no_retroarch_asks_once_then_is_ready() {
    let dir = temp_dir("flows-rom-install");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    answer_retroarch(&flow);
    let app = &flow.app;
    let saved = app
        .game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    let asking = wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallRetroArch { .. })))
        .await;
    let Some(StartAsk::InstallRetroArch { version, folder, .. }) = asking.ask else {
        panic!("not asked");
    };
    assert_eq!(version, "1.22.2");
    assert!(folder.ends_with("retroarch"), "{folder}");
    app.game_answer(true).await;

    let ready = wait_for_start(app, |v| v.ready).await;
    assert!(ready.ask.is_none() && ready.setup.is_none());
    assert_eq!(retroarch_asks(&flow.sink), 1, "asked once");
    let data = dir.join("data");
    assert!(data.join("retroarch/installed.json").exists());
    assert_eq!(fs::read(data.join("retroarch/cores/mgba_libretro.so")).unwrap(), b"core bytes");
    assert_eq!(
        fs::read(data.join("retroarch/info/mgba_libretro.info")).unwrap(),
        b"info text"
    );
    let configs = flow.launcher.scripted.configs();
    let patches = configs
        .iter()
        .filter(|c| c.arguments.get(1).map(String::as_str) == Some("patch"))
        .count();
    assert_eq!(patches, 1, "patched once, by the set-up");

    let view = launch_when_ready(app, &saved.id).await;
    assert!(view.done);
    let configs = flow.launcher.scripted.configs();
    let retroarch = configs
        .iter()
        .find(|c| c.arguments.iter().any(|a| a == "-L"))
        .unwrap();
    let config = retroarch.arguments.iter().position(|a| a == "--config").unwrap();
    // Path equality, not strings: the test app uses Linux paths, so on Windows they mix separators.
    assert_eq!(
        Path::new(&retroarch.arguments[config + 1]),
        data.join("retroarch").join("retroarch.cfg")
    );
    assert!(config < retroarch.arguments.iter().position(|a| a == "-L").unwrap());
    let bridge = configs
        .iter()
        .find(|c| c.arguments.iter().any(|a| a.ends_with("ra_bizhawk_bridge.py")))
        .unwrap();
    let output = data.join("Games").join("AP_4711_P1_Bridge.gba");
    let rom = bridge.arguments.iter().position(|a| a == "--rom").unwrap();
    assert_eq!(rom + 2, bridge.arguments.len());
    assert_eq!(Path::new(&bridge.arguments[rom + 1]), output);
}

// rom-onboarding:
#[tokio::test(start_paused = true)]
async fn not_now_stops_the_rom_start_and_downloads_nothing() {
    let dir = temp_dir("flows-rom-not-now");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    answer_retroarch(&flow);
    let app = &flow.app;
    app.game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallRetroArch { .. }))).await;

    app.game_answer(false).await;
    let stopped = wait_for_start(app, |v| !v.running).await;
    assert!(stopped.ask.is_none() && stopped.setup.is_none());
    assert!(!stopped.ready && !stopped.done);
    assert_eq!(step_of(&stopped, StartStep::SetUp).state, StepState::Waiting);
    assert!(!flow.fetch.asked().iter().any(|url| url == RETROARCH_URL));
    assert!(!dir.join("data/retroarch").exists());
}

// rom-onboarding:
#[tokio::test(start_paused = true)]
async fn a_failed_retroarch_download_fails_set_up_with_retry() {
    let dir = temp_dir("flows-rom-download-fails");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    answer_retroarch(&flow);
    flow.fetch.answer(RETROARCH_URL, 500, Vec::new());
    let app = &flow.app;
    app.game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallRetroArch { .. }))).await;
    app.game_answer(true).await;

    let failed = wait_for_start(app, |v| !v.running).await;
    let set_up = step_of(&failed, StartStep::SetUp);
    assert!(matches!(set_up.state, StepState::Failed { .. }), "{:?}", set_up.state);
    assert_eq!(set_up.fix, Some(StartFix::Retry));
    assert!(failed.setup.is_none() && !failed.done);
}

// rom-onboarding:
#[tokio::test(start_paused = true)]
async fn a_retroarch_download_that_does_not_match_fails_with_retry() {
    let dir = temp_dir("flows-rom-download-mismatch");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    answer_retroarch(&flow);
    flow.fetch
        .answer(RETROARCH_URL, 200, vec![0u8; RETROARCH_7Z.len()]);
    let app = &flow.app;
    app.game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| matches!(v.ask, Some(StartAsk::InstallRetroArch { .. }))).await;
    app.game_answer(true).await;

    let failed = wait_for_start(app, |v| !v.running).await;
    let set_up = step_of(&failed, StartStep::SetUp);
    match &set_up.state {
        StepState::Failed { message } => {
            assert!(message.contains("wasn't the file pallago expected"), "{message}")
        }
        other => panic!("not failed: {other:?}"),
    }
    assert_eq!(set_up.fix, Some(StartFix::Retry));
    assert!(failed.setup.is_none() && !failed.done);
}

#[tokio::test(start_paused = true)]
async fn game_launch_is_refused_before_the_game_is_ready() {
    let dir = temp_dir("flows-launch-refused");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    assert!(flow.app.game_launch("unknown".into()).await.is_err());

    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    assert_eq!(
        flow.app.game_launch(saved.id.clone()).await.unwrap_err(),
        "Start the game first."
    );
    flow.app.game_cancel().await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_shuffle_stops_the_start_with_its_fix() {
    let dir = temp_dir("flows-shuffle-fails");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Fails,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "The shuffle broke.".into()
        }
    );
    assert_eq!(shuffle.fix, Some(StartFix::Retry));
    assert_eq!(
        states(&view)[1..],
        [StepState::Waiting, StepState::Waiting, StepState::Waiting]
    );
    assert!(!view.done);
}

#[tokio::test(start_paused = true)]
async fn a_failed_room_stops_the_start_after_the_shuffle() {
    let dir = temp_dir("flows-room-fails");
    let flow = flow_app(
        &dir,
        Host {
            serve: Answer::Fails,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(step_of(&view, StartStep::Shuffle).state, StepState::Done);
    let room = step_of(&view, StartStep::Room);
    assert_eq!(
        room.state,
        StepState::Failed {
            message: "The serve broke.".into()
        }
    );
    assert_eq!(room.fix, Some(StartFix::Retry));
    assert_eq!(states(&view)[2..], [StepState::Waiting, StepState::Waiting]);
}

#[tokio::test(start_paused = true)]
async fn a_pc_game_whose_folder_is_gone_asks_for_it_to_be_chosen() {
    let dir = temp_dir("flows-no-folder");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let set_up = step_of(&view, StartStep::SetUp);
    assert_eq!(
        set_up.state,
        StepState::Failed {
            message: "pallago couldn't find Fake Game. Choose its folder.".into()
        }
    );
    assert_eq!(set_up.fix, Some(StartFix::ChooseFolder));
    assert_eq!(states(&view)[..2], [StepState::Done, StepState::Done]);
    assert_eq!(states(&view)[3], StepState::Waiting);
}

#[tokio::test(start_paused = true)]
async fn a_failed_launch_keeps_the_set_up_game_finished() {
    let dir = temp_dir("flows-launch-fails");
    let flow = flow_app(
        &dir,
        Host {
            spawn_fails: true,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.ready).await;
    flow.app.game_launch(saved.id.clone()).await.unwrap();

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let launch = step_of(&view, StartStep::Launch);
    assert!(
        matches!(&launch.state, StepState::Failed { message } if message.contains("couldn't start")),
        "{:?}",
        launch.state
    );
    assert_eq!(launch.fix, Some(StartFix::Launch));
    assert_eq!(
        states(&view)[..3],
        [StepState::Done, StepState::Done, StepState::Done]
    );
    assert!(!view.done);
    assert!(view.ready);
    assert_eq!(flow.app.games().await[0].id, saved.id);
}

#[tokio::test(start_paused = true)]
async fn cancel_stops_the_start_and_the_shuffle() {
    let dir = temp_dir("flows-cancel");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| {
        step_of(v, StartStep::Shuffle).state == StepState::Running
    })
    .await;

    flow.app.game_cancel().await;

    let view = flow.app.game_start_view().await.unwrap();
    assert!(!view.running);
    assert_eq!(step_of(&view, StartStep::Shuffle).state, StepState::Waiting);
    assert!(matches!(flow.app.host().await.phase, HostPhase::Collecting));
}

#[tokio::test(start_paused = true)]
async fn the_start_keeps_running_without_the_screen() {
    let dir = temp_dir("flows-no-screen");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();

    // Nothing but games() is called from here on.
    assert!(flow.app.games().await[0].starting, "starting at first");
    let mut listed = flow.app.games().await;
    for _ in 0..2000 {
        if !listed[0].starting {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        listed = flow.app.games().await;
    }
    assert!(!listed[0].starting);
    assert!(listed[0].played_ms.is_some(), "the start reached its end");
}

#[tokio::test(start_paused = true)]
async fn a_game_survives_a_restart_and_continue_serves_it_again_on_the_same_port() {
    let dir = temp_dir("flows-restart");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &saved.id).await;
    flow.app.shutdown();

    let second = flow_app(&dir, Host::works(), Vec::new());
    let listed = second.app.games().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, saved.id);
    second.app.game_start(saved.id.clone()).await.unwrap();
    let view = launch_when_ready(&second.app, &saved.id).await;

    assert_eq!(allow_asks(&second.sink), 0, "the PC game is set up already");
    assert!(
        second.launcher.host_calls("generate").is_empty(),
        "nothing is shuffled again"
    );
    let serves = second.launcher.host_calls("serve");
    assert_eq!(serves.len(), 1);
    let zip = game_folder(&dir, &saved.id).join("AP_4711.zip");
    assert!(
        serves[0].contains(&zip.to_string_lossy().into_owned()),
        "{serves:?}"
    );
    assert!(
        serves[0]
            .windows(2)
            .any(|w| w[0] == "--port" && w[1] == "38281")
    );
    assert_eq!(second.connector.urls().len(), 1);
    assert!(view.done);
}

#[tokio::test(start_paused = true)]
async fn continue_on_a_changed_port_says_the_new_address() {
    let dir = temp_dir("flows-moved-port");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &saved.id).await;
    flow.app.shutdown();

    let second = flow_app(
        &dir,
        Host {
            port: 40001,
            ..Host::works()
        },
        Vec::new(),
    );
    second.app.game_start(saved.id.clone()).await.unwrap();
    let view = launch_when_ready(&second.app, &saved.id).await;

    let room = step_of(&view, StartStep::Room);
    assert!(room.detail.contains("127.0.0.1:40001"), "{}", room.detail);
    let stored = games::load(&dir.join("data").join("games.json"));
    assert_eq!(stored[0].port, Some(40001));
}

#[tokio::test(start_paused = true)]
async fn another_game_on_this_computer_is_asked_about_first() {
    let dir = temp_dir("flows-replace");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();

    // Another game (a plain room made from a settings file) is hosted on this computer.
    let yaml = dir.join("other.yaml");
    fs::write(&yaml, "name: Ash\ngame: Pokemon Emerald\n").unwrap();
    flow.app
        .host_add(vec![yaml.to_string_lossy().into_owned()])
        .await;
    flow.app
        .host_create(HostRoute::ThisComputer {
            password: String::new(),
        })
        .await;
    wait_for_host(&flow.app, |h| matches!(h.phase, HostPhase::Hosted { .. })).await;

    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    let asked = wait_for_start(&flow.app, |v| {
        matches!(v.ask, Some(StartAsk::Replace { .. }))
    })
    .await;
    assert!(asked.running);
    flow.app.game_answer(false).await;
    let stopped = wait_for_start(&flow.app, |v| !v.running).await;
    assert!(stopped.ask.is_none());
    assert!(matches!(
        flow.app.host().await.phase,
        HostPhase::Hosted { .. }
    ));

    flow.app.game_start(saved.id.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| {
        matches!(v.ask, Some(StartAsk::Replace { .. }))
    })
    .await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &saved.id).await;
    assert!(view.done);
}

#[tokio::test(start_paused = true)]
async fn declining_the_pc_game_set_up_leaves_no_step_spinning() {
    let dir = temp_dir("flows-decline");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(false).await;

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    assert!(view.ask.is_none());
    assert_eq!(step_of(&view, StartStep::SetUp).state, StepState::Waiting);
    assert_eq!(step_of(&view, StartStep::Shuffle).state, StepState::Done);
    assert_eq!(step_of(&view, StartStep::Room).state, StepState::Done);

    flow.app.game_start(saved.id.clone()).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &saved.id).await;
    assert!(!view.running);
}

#[tokio::test(start_paused = true)]
async fn forget_deletes_the_game_and_its_folder() {
    let dir = temp_dir("flows-forget");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    launch_when_ready(&flow.app, &saved.id).await;
    let folder = game_folder(&dir, &saved.id);
    assert!(folder.exists());

    flow.app.game_forget(saved.id.clone()).await.unwrap();

    assert!(flow.app.games().await.is_empty());
    assert!(!folder.exists());
    assert!(matches!(flow.app.host().await.phase, HostPhase::Collecting));
}

#[tokio::test(start_paused = true)]
async fn forget_refuses_an_id_it_does_not_remember_and_touches_nothing() {
    let dir = temp_dir("flows-forget-unknown");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    let id = flow.app.games().await[0].id.clone();
    launch_when_ready(&flow.app, &id).await;
    let data = dir.join("data");
    fs::write(data.join("settings.json"), "{}").unwrap();

    // ".." would resolve the game's folder to the data folder itself.
    assert!(flow.app.game_forget("..".into()).await.is_err());

    assert!(data.exists());
    assert!(data.join("settings.json").exists());
    assert!(data.join("games.json").exists());
    assert_eq!(flow.app.games().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_game_is_refused_while_one_is_starting() {
    let dir = temp_dir("flows-new-while-starting");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| {
        step_of(v, StartStep::Shuffle).state == StepState::Running
    })
    .await;

    let second = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await;

    assert!(second.is_err());
    assert_eq!(flow.app.games().await.len(), 1);
    flow.app.game_cancel().await;
}

/// A record whose id pallago never made: forget refuses it and nothing is written or deleted.
#[tokio::test(start_paused = true)]
async fn forget_refuses_ids_pallago_never_makes() {
    let dir = temp_dir("flows-forget-bad-ids");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let data = dir.join("data");
    let outside = dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    // "../x" from games/ is data/x; the absolute id is a folder outside the data folder.
    let sentinels = [
        data.join("x").join("keep"),
        outside.join("keep"),
        data.join("games").join("a").join("b").join("keep"),
    ];
    for sentinel in &sentinels {
        fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
        fs::write(sentinel, "keep").unwrap();
    }
    let ids = [
        "../x".to_string(),
        outside.to_string_lossy().into_owned(),
        "a/b".to_string(),
    ];
    let records: Vec<games::GameRecord> = ids
        .iter()
        .map(|id| games::GameRecord {
            id: id.clone(),
            game: "Fake Game".into(),
            start: crate::api::GameStart::Rom,
            name: "Bridge".into(),
            title: "Run".into(),
            created_ms: 1,
            played_ms: None,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
            // invited: joined, so the friend's-file call reaches its folder check too.
            joined: Some(ADDRESS.into()),
            // friends:
            friends: None,
            website: false,
            link: None,
            finished: false,
        })
        .collect();
    games::save(&data.join("games.json"), &records).unwrap();
    let before = fs::read(data.join("games.json")).unwrap();

    for id in &ids {
        assert!(flow.app.game_forget(id.clone()).await.is_err(), "{id}");
        let target = dir.join("copy.yaml");
        assert!(
            flow.app
                .game_save_settings(id.clone(), target.to_string_lossy().into_owned())
                .await
                .is_err(),
            "{id}"
        );
        // invited:
        let file = dir.join("AP_1_P1_Bridge.apemerald");
        fs::write(&file, "patch").unwrap();
        let added = flow
            .app
            .game_add_file(id.clone(), file.to_string_lossy().into_owned())
            .await;
        assert!(added.is_err(), "{id}");
    }

    for sentinel in &sentinels {
        assert!(sentinel.exists(), "{}", sentinel.display());
    }
    assert_eq!(fs::read(data.join("games.json")).unwrap(), before);
}

/// Continue never shuffles a remembered game again: its progress lives in the kept game.
#[tokio::test(start_paused = true)]
async fn a_game_whose_files_are_gone_says_so_and_is_not_shuffled_again() {
    let dir = temp_dir("flows-zip-gone");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    launch_when_ready(&flow.app, &saved.id).await;
    flow.app.shutdown();
    fs::remove_file(game_folder(&dir, &saved.id).join("AP_4711.zip")).unwrap();

    let second = flow_app(&dir, Host::works(), Vec::new());
    second.app.game_start(saved.id.clone()).await.unwrap();
    let view = wait_for_start(&second.app, |v| !v.running).await;

    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "This game's files are missing from this computer.".into()
        }
    );
    assert_eq!(shuffle.fix, Some(StartFix::Forget));
    assert!(second.launcher.host_calls("generate").is_empty());
    assert!(second.launcher.host_calls("serve").is_empty());
}

/// How many times a start asked to replace another game on this computer.
fn replace_asks(sink: &Recorder) -> usize {
    lock(&sink.0)
        .iter()
        .filter(|e| matches!(e, Event::Start(v) if matches!(v.ask, Some(StartAsk::Replace { .. }))))
        .count()
}

#[tokio::test(start_paused = true)]
async fn a_failed_start_leaves_nothing_running_to_ask_about() {
    let dir = temp_dir("flows-fail-then-again");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Fails,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;

    // The same game again, then another one.
    flow.app.game_start(saved.id.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;
    flow.app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Ash".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;

    assert_eq!(replace_asks(&flow.sink), 0);
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_start_leaves_nothing_running_to_ask_about() {
    let dir = temp_dir("flows-cancel-then-again");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let saved = flow
        .app
        .game_new(
            "Fake Game".into(),
            Some("fake".into()),
            "Bridge".into(),
            Map::new(), None,
        )
        .await
        .unwrap();
    let shuffling = |v: &StartView| step_of(v, StartStep::Shuffle).state == StepState::Running;
    wait_for_start(&flow.app, shuffling).await;
    flow.app.game_cancel().await;

    flow.app.game_start(saved.id.clone()).await.unwrap();
    wait_for_start(&flow.app, shuffling).await;
    flow.app.game_cancel().await;

    assert_eq!(replace_asks(&flow.sink), 0);
}

/// Whether a text uses Archipelago's words, which the main path never shows.
fn banned(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|w| w[0] == "player" && w[1].starts_with("file"))
        || words.iter().any(|w| {
            [
                "yaml", "room", "rooms", "slot", "slots", "seed", "seeds", "patch", "patches",
                "host", "hosts", "hosting",
            ]
            .contains(w)
        })
}

/// Every cause a failed step shows is in plain words; Archipelago's own wording (from the
/// helper's problems, a join or a launch) never reaches the step.
#[test]
fn a_failed_step_names_its_cause_in_plain_words() {
    let passed_through = [
        "notes.txt isn't a player file.",
        "Ash.yaml has no game.",
        "Couldn't reach the room at 127.0.0.1:38281.",
        "The slot name Bridge is taken.",
        "The patch couldn't be applied.",
        "The host stopped.",
        "Generation failed for seed 4711.",
        // The messages games.rs gives when the patch can't be taken out of the game.
        "pallago couldn't read the shuffled game.",
        "The shuffled game has no file for this title.",
        "pallago couldn't write the game's patch file.",
    ];
    for step in [
        StartStep::Shuffle,
        StartStep::Room,
        StartStep::SetUp,
        StartStep::Launch,
    ] {
        for message in passed_through {
            let cause = super::flows::plain_cause(step, message);
            assert!(!banned(&cause), "{message} became {cause}");
            assert!(!cause.is_empty());
        }
    }
    // A cause that is plain already is kept as it is.
    assert_eq!(
        super::flows::plain_cause(StartStep::Shuffle, "The shuffle broke."),
        "The shuffle broke."
    );
    // And the causes pallago writes itself are plain.
    for own in [
        games::UNREADABLE,
        games::NO_PATCH,
        games::NOT_WRITTEN,
        super::flows::FILES_MISSING,
        // invited:
        "This game is gone from archipelago.gg.",
        "This game has a password. Ask your friend for it.",
        // friends:
        "pallago couldn't read that file. Ask your friend to make it again with \"I don't have a link yet\".",
        "That file holds more than one player. Ask each friend for their own file.",
        "Add a friend's file first.",
        "A friend's file is missing from this computer. Remove them and add their file again.",
        "On archipelago.gg, a community website.",
        "This game has already started, so its players can't change.",
        "It moved to a new address: 127.0.0.1:40001. Send your friends the new one.",
        "This file is for Unknown Game, which pallago doesn't have yet. Add Unknown Game in Community games (under Advanced), then add the file again.",
        "Bridge is already in this game. Each player needs their own name: ask your friend to make the file again with another name.",
    ] {
        assert!(!banned(own), "{own}");
    }
}

// invited: games in a room someone else runs. The room page and its status come from the fake
// web; nothing here reaches archipelago.gg.

/// The fake room page answers with these players, on `port`.
fn room_up(flow: &Flow, players: &str, port: u16) {
    flow.fetch.answer(ROOM_PAGE, 200, "<html>");
    let body = format!(r#"{{"players":{players},"last_port":{port}}}"#);
    flow.fetch.answer(ROOM_STATUS, 200, body);
}

/// The fake tracker always joins as Bridge, so each test's player is Bridge.
const EMERALD_ROOM: &str = r#"[["Bridge","Pokemon Emerald"],["Mara","Fake Game"]]"#;
const FAKE_GAME_ROOM: &str = r#"[["Mara","Pokemon Emerald"],["Bridge","Fake Game"]]"#;
const REFUSED_PASSWORD: &str = r#"[{"cmd":"ConnectionRefused","errors":["InvalidPassword"]}]"#;

/// RetroArch and its core are present, so a ROM game only needs its ROM chosen.
fn rom_ready(dir: &Path) -> Vec<PathBuf> {
    let home = dir.join("home");
    vec![
        PathBuf::from(RETROARCH),
        home.join(".config/retroarch/cores/mgba_libretro.so"),
        home.join(".config/retroarch/cores/mgba_libretro.info"),
    ]
}

/// A friend's patch file on the fake disk; "linked" makes play.py say it names the room.
fn friends_file(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, "patch").unwrap();
    path.to_string_lossy().into_owned()
}

#[tokio::test(start_paused = true)]
async fn a_link_and_a_picked_pc_player_reach_the_tracker_without_hosting() {
    let dir = temp_dir("invited-pc");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    room_up(&flow, FAKE_GAME_ROOM, 38281);

    let found = flow.app.invite_look_up("archipelago.gg/room/abc".into()).await.unwrap();
    assert_eq!(found.players.as_ref().map(Vec::len), Some(2));
    let saved = flow
        .app
        .game_join(found.target, "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    assert!(saved.joined);
    assert_eq!(saved.start, GameStart::Recipe { id: "fake".into() });

    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &saved.id).await;

    let steps: Vec<StartStep> = view.steps.iter().map(|s| s.step).collect();
    assert_eq!(steps, [StartStep::Room, StartStep::SetUp, StartStep::Launch]);
    assert_eq!(view.steps[0].title, "Joining your friend's game");
    assert!(flow.launcher.host_calls("generate").is_empty(), "nothing is shuffled");
    assert!(flow.launcher.host_calls("serve").is_empty(), "nothing is hosted");
    assert_eq!(flow.connector.urls(), ["wss://archipelago.gg:38281"], "the tracker joins once");
    let in_game = view.in_game.unwrap();
    assert_eq!((in_game.server.as_str(), in_game.name.as_str()), ("archipelago.gg:38281", "Bridge"));
    let listed = flow.app.games().await;
    assert!(listed[0].joined && listed[0].played_ms.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_rom_player_from_a_link_asks_for_the_friends_file_then_reaches_the_tracker() {
    let dir = temp_dir("invited-rom");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let app = &flow.app;
    room_up(&flow, EMERALD_ROOM, 38281);
    let good = dir.join("emerald.good.gba");
    fs::write(&good, "rom").unwrap();

    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Pokemon Emerald".into(), None)
        .await
        .unwrap();
    assert_eq!(saved.start, GameStart::Rom);
    let stopped = wait_for_start(app, |v| !v.running).await;
    assert_eq!(step_of(&stopped, StartStep::SetUp).fix, Some(StartFix::ChooseFile));
    assert_eq!(step_of(&stopped, StartStep::Room).state, StepState::Done);

    app.game_add_file(saved.id.clone(), friends_file(&dir, "AP_1_P1_Bridge.apemerald"))
        .await
        .unwrap();
    let checklist = wait_for_start(app, |v| !v.running).await;
    assert_eq!(step_of(&checklist, StartStep::SetUp).fix, Some(StartFix::Checklist));
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.play_choose_rom(good.to_string_lossy().into_owned()).await;
    app.game_start(saved.id.clone()).await.unwrap();
    launch_when_ready(app, &saved.id).await;

    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    assert!(game_folder(&dir, &saved.id).join("AP_1_P1_Bridge.apemerald").exists());
    assert!(flow.launcher.host_calls("generate").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_dropped_friends_file_goes_straight_to_its_game() {
    let dir = temp_dir("invited-file");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let app = &flow.app;
    let good = dir.join("emerald.good.gba");
    fs::write(&good, "rom").unwrap();

    let saved = app
        .game_join_file(friends_file(&dir, "AP_1_P1_Bridge_linked.apemerald"), None)
        .await
        .unwrap();
    assert_eq!((saved.game.as_str(), saved.name.as_str()), ("Pokemon Emerald", "Bridge"));
    assert!(saved.joined);
    let stopped = wait_for_start(app, |v| !v.running).await;
    assert_eq!(step_of(&stopped, StartStep::SetUp).fix, Some(StartFix::Checklist));
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.play_choose_rom(good.to_string_lossy().into_owned()).await;
    app.game_start(saved.id.clone()).await.unwrap();
    launch_when_ready(app, &saved.id).await;
    assert_eq!(flow.connector.urls(), ["wss://archipelago.gg:38281"]);
    assert!(flow.fetch.asked().is_empty(), "an address is joined as it is");

    // A file that names no game to join, or isn't a friend's file at all, is refused up front.
    let unlinked = app.game_join_file(friends_file(&dir, "AP_2_P1_Bridge.apemerald"), None).await;
    assert!(unlinked.unwrap_err().contains("doesn't say where"));
    assert!(app.game_join_file(friends_file(&dir, "notes.txt"), None).await.is_err());
    assert_eq!(app.games().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn continue_on_a_joined_game_wakes_its_link_and_follows_a_new_port() {
    let dir = temp_dir("invited-continue");
    let flow = flow_app_with(
        &dir,
        Host::works(),
        Vec::new(),
        vec![
            FakeTransport::new(&HANDSHAKE, false),
            FakeTransport::new(&HANDSHAKE, false),
        ],
    );
    let app = &flow.app;
    find_recipe(app, &dir).await;
    room_up(&flow, FAKE_GAME_ROOM, 38281);
    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    wait_for_start(app, is_allow).await;
    app.game_answer(true).await;
    launch_when_ready(app, &saved.id).await;
    app.disconnect().await;

    // The room slept and came back on another port.
    room_up(&flow, FAKE_GAME_ROOM, 40123);
    app.game_start(saved.id.clone()).await.unwrap();
    // The game from the first start still runs, so this one stops at Launch; the join is what counts.
    let view = wait_for_start(app, |v| !v.running).await;
    assert_eq!(step_of(&view, StartStep::Room).state, StepState::Done);
    assert_eq!(
        flow.connector.urls(),
        ["wss://archipelago.gg:38281", "wss://archipelago.gg:40123"]
    );
    assert_eq!(view.details.unwrap().address, "archipelago.gg:40123");
    let pages = flow.fetch.asked().iter().filter(|u| *u == ROOM_PAGE).count();
    assert_eq!(pages, 2, "each start opens the page, which wakes the room");
}

#[tokio::test(start_paused = true)]
async fn continue_on_a_joined_game_that_is_gone_offers_to_forget_it() {
    let dir = temp_dir("invited-gone");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let app = &flow.app;
    // No answers: the room page is 404, as for a room archipelago.gg deleted.
    let saved = app
        .game_join(ROOM_PAGE.into(), "Mara".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    let view = wait_for_start(app, |v| !v.running).await;
    let room = step_of(&view, StartStep::Room);
    assert_eq!(
        room.state,
        StepState::Failed {
            message: "This game is gone from archipelago.gg.".into()
        }
    );
    assert_eq!(room.fix, Some(StartFix::Forget));
    assert!(flow.connector.urls().is_empty());
    assert!(matches!(app.host().await.phase, HostPhase::Collecting));
    app.game_forget(saved.id).await.unwrap();
    assert!(app.games().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_joined_game_that_needs_a_password_asks_for_it_then_joins() {
    let dir = temp_dir("invited-password");
    let flow = flow_app_with(
        &dir,
        Host::works(),
        Vec::new(),
        vec![
            FakeTransport::new(&[ROOM_INFO, REFUSED_PASSWORD], false),
            FakeTransport::new(&HANDSHAKE, false),
        ],
    );
    let app = &flow.app;
    find_recipe(app, &dir).await;
    let saved = app
        .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    let view = wait_for_start(app, |v| !v.running).await;
    let room = step_of(&view, StartStep::Room);
    assert_eq!(room.fix, Some(StartFix::Password));
    assert_eq!(
        room.state,
        StepState::Failed {
            message: "This game has a password. Ask your friend for it.".into()
        }
    );

    app.game_set_password(saved.id.clone(), "turnip".into()).await.unwrap();
    wait_for_start(app, is_allow).await;
    app.game_answer(true).await;
    let done = launch_when_ready(app, &saved.id).await;
    assert_eq!(done.in_game.unwrap().password, "turnip");
    let kept = games::load(&dir.join("data").join("games.json"));
    assert_eq!(kept[0].password, "turnip");
}

#[tokio::test(start_paused = true)]
async fn a_bare_address_learns_the_title_from_the_tracker() {
    let dir = temp_dir("invited-address");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let app = &flow.app;
    let saved = app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    let view = wait_for_start(app, |v| !v.running).await;
    assert_eq!(view.game, "Pokemon Emerald");
    assert_eq!(step_of(&view, StartStep::SetUp).title, "Setting up Pokemon Emerald");
    assert_eq!(step_of(&view, StartStep::SetUp).fix, Some(StartFix::ChooseFile));
    let listed = app.games().await;
    assert_eq!((listed[0].id.as_str(), listed[0].game.as_str()), (saved.id.as_str(), "Pokemon Emerald"));
}

#[tokio::test(start_paused = true)]
async fn the_invited_look_up_speaks_plain_words() {
    let dir = temp_dir("invited-look-up");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let app = &flow.app;
    let bare = app.invite_look_up(ADDRESS.into()).await.unwrap();
    assert_eq!((bare.target.as_str(), bare.players), (ADDRESS, None));
    for input in ["   ", "https://archipelago.gg/game/abc", ROOM_PAGE] {
        let message = app.invite_look_up(input.into()).await.unwrap_err();
        assert!(!message.to_lowercase().contains("room"), "{message}");
        assert!(!message.to_lowercase().contains("host"), "{message}");
    }
    assert!(app.game_join("  ".into(), "Bridge".into(), String::new(), None).await.is_err());
    assert!(app.game_join(ADDRESS.into(), " ".into(), String::new(), None).await.is_err());
    assert!(app.game_set_password("000000000000".into(), "x".into()).await.is_err());
    assert!(app.games().await.is_empty());
}

/// A cancel while the start's own tracker join is in flight ends that join: pallago is left
/// out of the game, and nothing connects later behind the player's back.
async fn cancel_mid_join_leaves_the_tracker_idle(app: &App, connector: &FakeConnector) {
    wait_for_start(app, |v| v.details.is_some() && v.running).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!connector.urls().is_empty(), "the join had begun");
    app.game_cancel().await;
    assert_eq!(app.session().await.status, ConnectionStatus::Idle);
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(app.session().await.status, ConnectionStatus::Idle);
    let view = app.game_start_view().await.unwrap();
    assert!(!view.running && !view.done);
}

#[tokio::test(start_paused = true)]
async fn cancel_during_a_joined_games_join_ends_it() {
    let dir = temp_dir("invited-cancel-join");
    // No transports: the friend's game never answers, so the join stays in flight.
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    cancel_mid_join_leaves_the_tracker_idle(&flow.app, &flow.connector).await;
}

#[tokio::test(start_paused = true)]
async fn cancel_during_a_hosted_games_join_ends_it() {
    let dir = temp_dir("invited-cancel-hosted-join");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    cancel_mid_join_leaves_the_tracker_idle(&flow.app, &flow.connector).await;
}

/// The Continue row's count is the session's as soon as the tracker joins, for both kinds.
#[tokio::test(start_paused = true)]
async fn a_start_saves_the_check_count_the_tracker_joins_with() {
    for joined in [false, true] {
        let dir = temp_dir(if joined { "invited-count-joined" } else { "invited-count-hosted" });
        let flow = flow_app(&dir, Host::works(), Vec::new());
        find_recipe(&flow.app, &dir).await;
        if joined {
            flow.app
                .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), None)
                .await
                .unwrap();
        } else {
            flow.app
                .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
                .await
                .unwrap();
        }
        wait_for_start(&flow.app, is_allow).await;
        let session = flow.app.session().await;
        let listed = flow.app.games().await;
        // HANDSHAKE: one location checked of three.
        assert_eq!((listed[0].done, listed[0].total), (1, 3), "joined: {joined}");
        assert_eq!(session.status, ConnectionStatus::Connected);
    }
}

/// A status change for `slot` in the tracker's team, as the server sends it on SetReply.
fn status_frame(slot: i64, value: i64) -> String {
    format!(r#"[{{"cmd":"SetReply","key":"_read_client_status_0_{slot}","value":{value}}}]"#)
}

/// Checks location 11 in the tracker's room: one more of the three.
const ONE_CHECK: &str = r#"[{"cmd":"RoomUpdate","checked_locations":[11]}]"#;
/// Checks locations 11 and 12: every check of the three is done.
const ALL_CHECKS: &str = r#"[{"cmd":"RoomUpdate","checked_locations":[11,12]}]"#;

/// Polls the saved games on the paused clock until the first one satisfies `done`.
async fn wait_for_saved(app: &App, done: impl Fn(&crate::api::SavedGame) -> bool) -> crate::api::SavedGame {
    for _ in 0..2000 {
        if let Some(game) = app.games().await.into_iter().next()
            && done(&game)
        {
            return game;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the saved game never reached the expected state: {:?}", app.games().await);
}

/// Polls the session store on the paused clock until `done` holds, so a frame's effect is seen.
async fn wait_for_store(app: &App, done: impl Fn(&crate::session::SessionState) -> bool) {
    for _ in 0..2000 {
        if done(&lock(&app.inner.store)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the session never reached the expected state");
}

/// Starts a hosted game whose tracker connects through `transports` in turn, and waits for its
/// first check to be saved.
async fn tracked_start(dir: &Path, transports: Vec<Arc<FakeTransport>>) -> Flow {
    let flow = flow_app_with(dir, Host::works(), Vec::new(), transports);
    find_recipe(&flow.app, dir).await;
    flow.app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    wait_for_saved(&flow.app, |g| g.done == 1).await;
    flow
}

/// The goal is the player's client status of 30, not every check done; once reached it stays.
#[tokio::test(start_paused = true)]
async fn the_goal_marks_the_run_finished_and_it_stays_finished() {
    let dir = temp_dir("finished-goal");
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker.clone()]).await;
    tracker.push(&status_frame(1, 30));
    let game = wait_for_saved(&flow.app, |g| g.finished).await;
    assert_eq!((game.done, game.total), (1, 3));
    tracker.push(&status_frame(1, 20));
    tracker.push(ONE_CHECK);
    let game = wait_for_saved(&flow.app, |g| g.done == 2).await;
    assert!(game.finished);
}

/// Every check done, without the goal, is not finished.
#[tokio::test(start_paused = true)]
async fn every_check_done_without_the_goal_is_not_finished() {
    let dir = temp_dir("finished-checks-only");
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker.clone()]).await;
    tracker.push(ALL_CHECKS);
    let game = wait_for_saved(&flow.app, |g| g.done == 3).await;
    assert!(!game.finished);
}

/// Another player's goal in the same room does not finish this player's run.
#[tokio::test(start_paused = true)]
async fn another_players_goal_does_not_finish_the_run() {
    let dir = temp_dir("finished-other-slot");
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker.clone()]).await;
    tracker.push(&status_frame(2, 30));
    tracker.push(ONE_CHECK);
    let game = wait_for_saved(&flow.app, |g| g.done == 2).await;
    assert!(!game.finished);
}

/// A goal reached in another room, after the tracker moved on, does not finish the saved run.
#[tokio::test(start_paused = true)]
async fn a_goal_in_another_room_does_not_finish_the_run() {
    let dir = temp_dir("finished-other-room");
    let other = FakeTransport::new(&HANDSHAKE, false);
    other.push(&status_frame(1, 30));
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker, other]).await;
    flow.app.disconnect().await;
    flow.app.join("archipelago.gg:38999".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| {
        s.room == "archipelago.gg:38999" && s.client_status.get(&1) == Some(&30)
    })
    .await;
    // A few more ticks for the session change that follows the goal to be handled.
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let game = wait_for_saved(&flow.app, |g| g.done == 1).await;
    assert!(!game.finished);
}

/// Another player's goal in the same room, after the tracker reconnects as that player, does not
/// finish the saved run: the run is the one whose name the room gives the slot.
#[tokio::test(start_paused = true)]
async fn another_player_in_the_same_room_does_not_finish_the_run() {
    let dir = temp_dir("finished-other-player");
    // The same room's Connected packet, for slot 2 named Mara instead of slot 1 named Bridge.
    let mara = HANDSHAKE[2]
        .replace("\"slot\":1", "\"slot\":2")
        .replace("\"alias\":\"Bridge\"", "\"alias\":\"Mara\"")
        .replace("\"name\":\"Bridge\"", "\"name\":\"Mara\"")
        .replace("\"slot_info\":{\"1\"", "\"slot_info\":{\"2\"");
    let other = FakeTransport::new(&[HANDSHAKE[0], HANDSHAKE[1], &mara], false);
    other.push(&status_frame(2, 30));
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker, other]).await;
    flow.app.disconnect().await;
    // The address the run was started on: the same room, only another player in it.
    flow.app.join("127.0.0.1:38281".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| {
        s.slot_name == "Mara" && s.client_status.get(&2) == Some(&30)
    })
    .await;
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let game = wait_for_saved(&flow.app, |g| g.done == 1).await;
    assert_eq!((game.done, game.total), (1, 3));
    assert!(!game.finished);
}

/// The game folders on disk, by id.
fn game_folders(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir.join("data").join("games")) else {
        return Vec::new();
    };
    let mut ids: Vec<String> =
        entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    ids.sort();
    ids
}

/// A join that is refused or fails half way leaves no remembered game and no folder.
#[tokio::test(start_paused = true)]
async fn a_refused_or_failed_join_leaves_nothing_behind() {
    let dir = temp_dir("invited-refused");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let app = &flow.app;
    find_recipe(app, &dir).await;

    // The friend's file cannot be copied: nothing is kept.
    let unreadable = dir.join("AP_3_P1_Bridge_linked.apemerald");
    fs::create_dir_all(&unreadable).unwrap();
    let copied = app.game_join_file(unreadable.to_string_lossy().into_owned(), None).await;
    assert!(copied.is_err());
    assert!(app.games().await.is_empty());
    assert!(game_folders(&dir).is_empty(), "{:?}", game_folders(&dir));

    // Another join starts while the friend's file is still being read: the file's start is
    // refused after its record and folder were made.
    let file = friends_file(&dir, "AP_1_P1_Bridge_slow.apemerald");
    let by_file = tokio::spawn({
        let app = app.clone();
        async move { app.game_join_file(file, None).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let started = app
        .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    let refused = by_file.await.unwrap().unwrap_err();
    assert_eq!(refused, "pallago is already starting a game.");
    let listed = app.games().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, started.id);
    assert!(game_folders(&dir).iter().all(|id| *id == started.id), "{:?}", game_folders(&dir));
}

/// A friend's file is held to the same player-name rule as a typed name.
#[tokio::test(start_paused = true)]
async fn a_friends_file_with_a_name_pallago_refuses_is_refused() {
    let dir = temp_dir("invited-reserved-name");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let message = flow
        .app
        .game_join_file(friends_file(&dir, "AP_1_P1_reserved_linked.apemerald"), None)
        .await
        .unwrap_err();
    assert!(message.contains("is reserved"), "{message}");
    assert!(flow.app.games().await.is_empty());
    assert!(game_folders(&dir).is_empty());
}

// friends: a game set up for friends. The friends' files are written to the fake disk, and
// host.py's answers come from `HostLauncher`.

/// A friend's settings file on the fake disk, as host.py reads its name and game.
fn friend_yaml(dir: &Path, file: &str, name: &str, game: &str) -> String {
    let path = dir.join(file);
    fs::write(&path, format!("name: {name}\ngame: {game}\n")).unwrap();
    path.to_string_lossy().into_owned()
}

/// The names of the files in a folder, sorted.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The kept friend files in a game's folder.
fn kept_friend_files(folder: &Path) -> Vec<String> {
    names_in(folder)
        .into_iter()
        .filter(|n| n.starts_with("friend-"))
        .collect()
}

/// A friends game with no friends yet, on the PC recipe that `find_recipe` makes ready.
async fn new_friends_game(app: &App) -> String {
    app.friends_new(
        "Fake Game".into(),
        Some("fake".into()),
        "Bridge".into(),
        Map::new(),
        None,
    )
    .await
    .unwrap()
    .id
}

#[tokio::test(start_paused = true)]
async fn a_friends_list_survives_a_restart() {
    let dir = temp_dir("friends-restart");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Sam.yaml", "Sam", "Fake Game"))
        .await
        .unwrap();
    flow.app.shutdown();

    let second = flow_app(&dir, Host::works(), Vec::new());
    let listed = second.app.games().await;
    assert_eq!(listed.len(), 1);
    let names: Vec<&str> = listed[0]
        .friends
        .as_ref()
        .unwrap()
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["Mara", "Sam"]);
    assert!(listed[0].collecting && !listed[0].starting);
    let folder = game_folder(&dir, &id);
    assert_eq!(kept_friend_files(&folder).len(), 2);
    assert!(names_in(&folder).iter().all(|n| !n.starts_with(".incoming-")));
}

#[tokio::test(start_paused = true)]
async fn a_file_for_a_game_pallago_lacks_is_refused_naming_it() {
    let dir = temp_dir("friends-unknown-game");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let file = friend_yaml(&dir, "Ash.yaml", "Ash", "Unknown Game");
    let message = flow.app.friends_add(id.clone(), file).await.unwrap_err();
    assert!(
        message.contains("Unknown Game") && message.contains("Community games"),
        "{message}"
    );
    assert!(flow.app.games().await[0].friends.as_ref().unwrap().is_empty());
    assert_eq!(names_in(&game_folder(&dir, &id)), ["player.yaml"]);
}

#[tokio::test(start_paused = true)]
async fn a_duplicate_name_is_refused() {
    let dir = temp_dir("friends-duplicate");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    // The player is Bridge: a friend with that name, in other case, is refused.
    let same = friend_yaml(&dir, "same.yaml", "bridge", "Fake Game");
    let message = flow.app.friends_add(id.clone(), same).await.unwrap_err();
    assert!(message.contains("is already in this game"), "{message}");

    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let again = friend_yaml(&dir, "Mara2.yaml", "MARA", "Fake Game");
    let message = flow.app.friends_add(id.clone(), again).await.unwrap_err();
    assert!(message.contains("is already in this game"), "{message}");
    let listed = flow.app.games().await;
    assert_eq!(listed[0].friends.as_ref().unwrap().len(), 1);
    assert_eq!(kept_friend_files(&game_folder(&dir, &id)).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_or_two_player_file_is_refused_in_plain_words() {
    let dir = temp_dir("friends-refused");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let broken = dir.join("broken.yaml");
    fs::write(&broken, "broken").unwrap();
    let two = dir.join("two.yaml");
    fs::write(&two, "two players\nname: Mara\ngame: Fake Game\n").unwrap();

    let unreadable = flow
        .app
        .friends_add(id.clone(), broken.to_string_lossy().into_owned())
        .await
        .unwrap_err();
    assert!(unreadable.starts_with("pallago couldn't read that file."), "{unreadable}");
    let many = flow
        .app
        .friends_add(id.clone(), two.to_string_lossy().into_owned())
        .await
        .unwrap_err();
    assert_eq!(
        many,
        "That file holds more than one player. Ask each friend for their own file."
    );
    for message in [&unreadable, &many] {
        assert!(!banned(message), "{message}");
    }
    assert!(flow.app.games().await[0].friends.as_ref().unwrap().is_empty());
    assert_eq!(names_in(&game_folder(&dir, &id)), ["player.yaml"]);
}

#[tokio::test(start_paused = true)]
async fn remove_takes_a_friend_out_and_deletes_their_file() {
    let dir = temp_dir("friends-remove");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let folder = game_folder(&dir, &id);
    assert_eq!(kept_friend_files(&folder).len(), 1);

    let after = flow.app.friends_remove(id.clone(), "Mara".into()).await.unwrap();
    assert!(after.friends.unwrap().is_empty());
    assert!(kept_friend_files(&folder).is_empty());
    // A name nobody has is not an error, and changes nothing.
    let unchanged = flow.app.friends_remove(id.clone(), "Nobody".into()).await;
    assert!(unchanged.is_ok());
}

#[tokio::test(start_paused = true)]
async fn starting_on_this_computer_shuffles_everyone_and_reaches_the_tracker() {
    let dir = temp_dir("friends-this-computer");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Sam.yaml", "Sam", "Fake Game"))
        .await
        .unwrap();

    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &id).await;

    let generate = flow.launcher.host_calls("generate");
    assert_eq!(generate.len(), 1);
    // [host.py, generate, --out, folder, then the files]. host.rs passes them sorted, so the
    // player's file is not necessarily first.
    let files = &generate[0][4..];
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files.iter().any(|f| f.ends_with("player.yaml")), "{files:?}");
    assert!(view.invite.is_some());
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    assert!(!flow.app.games().await[0].collecting);

    let refused = flow
        .app
        .friends_add(id.clone(), friend_yaml(&dir, "Tom.yaml", "Tom", "Fake Game"))
        .await
        .unwrap_err();
    assert_eq!(
        refused,
        "This game has already started, so its players can't change."
    );
}

#[tokio::test(start_paused = true)]
async fn starting_on_archipelago_gg_uploads_then_shows_the_link() {
    let dir = temp_dir("friends-website");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();

    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &id).await;

    assert_eq!(flow.launcher.host_calls("upload").len(), 1);
    assert!(flow.launcher.host_calls("serve").is_empty());
    assert_eq!(view.invite.as_deref(), Some(ROOM_PAGE));
    let stored = games::load(&dir.join("data").join("games.json"));
    assert_eq!(stored[0].link.as_deref(), Some(ROOM_PAGE));
    assert!(matches!(flow.app.host().await.phase, HostPhase::Collecting));
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
    let room = step_of(&view, StartStep::Room);
    assert!(room.detail.contains("archipelago.gg"), "{}", room.detail);
}

#[tokio::test(start_paused = true)]
async fn a_failed_shuffle_keeps_the_list() {
    let dir = temp_dir("friends-failed-shuffle");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Fails,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    for file in ["Mara.yaml", "Sam.yaml"] {
        let name = file.trim_end_matches(".yaml");
        flow.app
            .friends_add(id.clone(), friend_yaml(&dir, file, name, "Fake Game"))
            .await
            .unwrap();
    }

    flow.app.friends_start(id.clone(), false).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "The shuffle broke.".into()
        }
    );
    assert_eq!(shuffle.fix, Some(StartFix::Retry));
    let listed = flow.app.games().await;
    assert!(listed[0].collecting);
    assert_eq!(listed[0].friends.as_ref().unwrap().len(), 2);
    assert_eq!(kept_friend_files(&game_folder(&dir, &id)).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn continue_on_this_computer_after_a_restart_says_the_new_address() {
    let dir = temp_dir("friends-moved-port");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &id).await;
    flow.app.shutdown();

    let second = flow_app(
        &dir,
        Host {
            port: 40001,
            ..Host::works()
        },
        Vec::new(),
    );
    second.app.game_start(id.clone()).await.unwrap();
    let view = launch_when_ready(&second.app, &id).await;

    assert!(second.launcher.host_calls("generate").is_empty(), "nothing is shuffled again");
    let room = step_of(&view, StartStep::Room);
    assert!(room.detail.contains("127.0.0.1:40001"), "{}", room.detail);
    assert!(room.detail.contains("Send your friends"), "{}", room.detail);
    assert_eq!(view.invite.as_deref(), Some("127.0.0.1:40001"));
}

#[tokio::test(start_paused = true)]
async fn continue_on_archipelago_gg_wakes_the_link_without_hosting() {
    let dir = temp_dir("friends-continue-website");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &id).await;
    flow.app.shutdown();

    // The room slept and came back on another port.
    let second = flow_app_with(
        &dir,
        Host::works(),
        Vec::new(),
        vec![FakeTransport::new(&HANDSHAKE, false)],
    );
    room_up(&second, FAKE_GAME_ROOM, 40123);
    second.app.game_start(id.clone()).await.unwrap();
    let view = launch_when_ready(&second.app, &id).await;

    assert!(second.launcher.host_calls("generate").is_empty());
    assert!(second.launcher.host_calls("upload").is_empty());
    assert!(second.launcher.host_calls("serve").is_empty());
    assert_eq!(second.connector.urls(), ["wss://archipelago.gg:40123"]);
    assert_eq!(view.invite.as_deref(), Some(ROOM_PAGE));
}

#[tokio::test(start_paused = true)]
async fn continue_on_a_gone_link_offers_to_forget() {
    let dir = temp_dir("friends-gone-link");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &id).await;
    flow.app.shutdown();

    // No answers for the room: archipelago.gg no longer has it.
    let second = flow_app(&dir, Host::works(), Vec::new());
    second.app.game_start(id.clone()).await.unwrap();
    let view = wait_for_start(&second.app, |v| !v.running).await;
    let room = step_of(&view, StartStep::Room);
    assert_eq!(
        room.state,
        StepState::Failed {
            message: "This game is gone from archipelago.gg.".into()
        }
    );
    assert_eq!(room.fix, Some(StartFix::Forget));

    second.app.game_forget(id.clone()).await.unwrap();
    assert!(second.app.games().await.is_empty());
    assert!(!game_folder(&dir, &id).exists());
}

#[tokio::test(start_paused = true)]
async fn cancel_during_each_step_leaves_no_half_open_join_and_nothing_behind() {
    // This computer, cancelled while shuffling.
    let dir = temp_dir("friends-cancel-shuffle");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Shuffle).state == StepState::Running).await;
    flow.app.game_cancel().await;
    assert!(!flow.app.game_start_view().await.unwrap().running);
    assert!(matches!(flow.app.host().await.phase, HostPhase::Collecting));
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Idle);
    let listed = flow.app.games().await;
    assert!(listed[0].collecting);
    assert_eq!(listed[0].friends.as_ref().unwrap().len(), 1);
    assert_eq!(game_folders(&dir), std::slice::from_ref(&id));

    // archipelago.gg, cancelled while the room is being opened.
    let dir = temp_dir("friends-cancel-upload");
    let flow = flow_app(
        &dir,
        Host {
            upload: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Room).state == StepState::Running).await;
    flow.app.game_cancel().await;
    assert!(matches!(flow.app.host().await.phase, HostPhase::Collecting));
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Idle);
    assert!(flow.app.games().await[0].collecting);
    assert_eq!(game_folders(&dir), std::slice::from_ref(&id));

    // A join in flight is ended by a cancel, on both routes.
    for website in [false, true] {
        let dir = temp_dir(if website { "friends-cancel-join-web" } else { "friends-cancel-join" });
        let flow = flow_app_with(&dir, Host::works(), Vec::new(), Vec::new());
        find_recipe(&flow.app, &dir).await;
        let id = new_friends_game(&flow.app).await;
        flow.app
            .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
            .await
            .unwrap();
        flow.app.friends_start(id, website).await.unwrap();
        cancel_mid_join_leaves_the_tracker_idle(&flow.app, &flow.connector).await;
    }
}

#[tokio::test(start_paused = true)]
async fn collecting_works_while_another_game_runs_here_and_start_asks_first() {
    let dir = temp_dir("friends-replace");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let yaml = dir.join("other.yaml");
    fs::write(&yaml, "name: Ash\ngame: Pokemon Emerald\n").unwrap();
    flow.app
        .host_add(vec![yaml.to_string_lossy().into_owned()])
        .await;
    flow.app
        .host_create(HostRoute::ThisComputer {
            password: String::new(),
        })
        .await;
    wait_for_host(&flow.app, |h| matches!(h.phase, HostPhase::Hosted { .. })).await;

    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    assert!(matches!(flow.app.host().await.phase, HostPhase::Hosted { .. }));

    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, |v| {
        matches!(v.ask, Some(StartAsk::Replace { .. }))
    })
    .await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert!(matches!(flow.app.host().await.phase, HostPhase::Hosted { .. }));
}

#[tokio::test(start_paused = true)]
async fn a_removed_friend_is_not_shuffled_in() {
    let dir = temp_dir("friends-removed");
    let flow = flow_app(
        &dir,
        Host {
            upload: Answer::Fails,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Sam.yaml", "Sam", "Fake Game"))
        .await
        .unwrap();

    // The room fails, so the game stays collecting and its shuffle is stale.
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;
    flow.app.friends_remove(id.clone(), "Sam".into()).await.unwrap();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;

    let generates = flow.launcher.host_calls("generate");
    assert_eq!(generates.len(), 2);
    let files = &generates[1][4..];
    let kept = games::load(&dir.join("data").join("games.json"));
    let mara = kept[0].friends.as_ref().unwrap()[0].file.clone();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.iter().any(|f| f.ends_with(&mara)), "{files:?}");
    let folder = game_folder(&dir, &id);
    let zips = names_in(&folder).into_iter().filter(|n| n.ends_with(".zip")).count();
    assert_eq!(zips, 1, "{:?}", names_in(&folder));
}

#[tokio::test(start_paused = true)]
async fn a_hand_edited_friend_file_name_never_leaves_the_folder() {
    let dir = temp_dir("friends-hand-edited");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    // A file outside the game's folder, named by the edited record.
    fs::write(dir.join("data").join("outside.yaml"), "name: Eve\ngame: Fake Game\n").unwrap();
    let path = dir.join("data").join("games.json");
    let mut list = games::load(&path);
    list[0].friends.as_mut().unwrap()[0].file = "../../outside.yaml".into();
    games::save(&path, &list).unwrap();

    flow.app.friends_start(id.clone(), false).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "A friend's file is missing from this computer. Remove them and add their file again.".into()
        }
    );
    // Back to Invite, which shows who is missing.
    assert_eq!(shuffle.fix, Some(StartFix::Invite));
    let friends = flow.app.games().await[0].friends.clone().unwrap();
    assert!(friends[0].missing, "{friends:?}");
    assert!(flow.launcher.host_calls("generate").is_empty());
    assert!(
        flow.launcher
            .host_calls("inspect")
            .iter()
            .all(|args| !args.iter().any(|a| a.contains("outside"))),
        "the file outside the folder was read"
    );
}

/// While a game's own start runs, its friends can be neither added nor removed; nothing changes.
#[tokio::test(start_paused = true)]
async fn friends_cannot_change_while_the_game_is_starting() {
    let dir = temp_dir("friends-starting-refused");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Shuffle).state == StepState::Running).await;

    let added = flow
        .app
        .friends_add(id.clone(), friend_yaml(&dir, "Sam.yaml", "Sam", "Fake Game"))
        .await
        .unwrap_err();
    assert_eq!(added, "That game is starting. Stop it first.");
    let removed = flow
        .app
        .friends_remove(id.clone(), "Mara".into())
        .await
        .unwrap_err();
    assert_eq!(removed, "That game is starting. Stop it first.");

    let listed = flow.app.games().await;
    let names: Vec<&str> = listed[0]
        .friends
        .as_ref()
        .unwrap()
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["Mara"]);
    assert_eq!(kept_friend_files(&game_folder(&dir, &id)).len(), 1);

    flow.app.game_cancel().await;
}

/// A friend's file that host.py answers a second late, as `slow`; a start or forget can come meanwhile.
fn slow_friend(dir: &Path, file: &str, name: &str) -> String {
    let path = dir.join(file);
    fs::write(&path, format!("slow\nname: {name}\ngame: Fake Game\n")).unwrap();
    path.to_string_lossy().into_owned()
}

/// An add whose inspect is still reading when a start begins is refused, and nothing is kept.
#[tokio::test(start_paused = true)]
async fn a_friend_read_while_its_game_starts_is_refused_and_kept_nowhere() {
    let dir = temp_dir("friends-add-races-start");
    let flow = flow_app(
        &dir,
        Host {
            generate: Answer::Silent,
            ..Host::works()
        },
        Vec::new(),
    );
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let app = flow.app.clone();
    let file = slow_friend(&dir, "Sam.yaml", "Sam");
    let add = tokio::spawn({
        let (app, id) = (app.clone(), id.clone());
        async move { app.friends_add(id, file).await }
    });
    // The add has begun reading Sam's file; the game starts meanwhile.
    tokio::time::sleep(Duration::from_millis(10)).await;
    app.friends_start(id.clone(), false).await.unwrap();

    let refused = add.await.unwrap().unwrap_err();
    assert_eq!(refused, "That game is starting. Stop it first.");
    let listed = app.games().await;
    let names: Vec<&str> = listed[0]
        .friends
        .as_ref()
        .unwrap()
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["Mara"]);
    assert_eq!(kept_friend_files(&game_folder(&dir, &id)).len(), 1);
    app.game_cancel().await;
}

/// A helper that never answers for a friend's file does not hold the add: after a minute it is
/// stopped and the file is refused as unreadable.
#[tokio::test(start_paused = true)]
async fn a_friend_file_that_never_reads_is_given_up_after_a_minute() {
    let dir = temp_dir("friends-inspect-timeout");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let file = dir.join("Ash.yaml");
    fs::write(&file, "silent\nname: Ash\ngame: Fake Game\n").unwrap();
    let app = flow.app.clone();
    let add = tokio::spawn({
        let (app, id) = (app.clone(), id.clone());
        let path = file.to_string_lossy().into_owned();
        async move { app.friends_add(id, path).await }
    });
    tokio::time::sleep(Duration::from_secs(61)).await;

    let message = add.await.unwrap().unwrap_err();
    assert!(message.starts_with("pallago couldn't read that file."), "{message}");
    assert!(app.games().await[0].friends.as_ref().unwrap().is_empty());
    assert_eq!(names_in(&game_folder(&dir, &id)), ["player.yaml"]);
}

/// A game forgotten while a friend's file is being read leaves no folder behind.
#[tokio::test(start_paused = true)]
async fn forgetting_a_game_during_a_friends_add_leaves_no_folder() {
    let dir = temp_dir("friends-forget-during-add");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let app = flow.app.clone();
    let file = slow_friend(&dir, "Sam.yaml", "Sam");
    let add = tokio::spawn({
        let (app, id) = (app.clone(), id.clone());
        async move { app.friends_add(id, file).await }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    app.game_forget(id.clone()).await.unwrap();

    assert!(add.await.unwrap().is_err());
    assert!(!game_folder(&dir, &id).exists());
    assert!(app.games().await.is_empty());
}

// friends: review fixes.

/// Two names Archipelago would save under the same file name ("Bridge?" and "Bridge", "A B" and
/// "A_B") are refused, so no player can be handed another's file.
#[tokio::test(start_paused = true)]
async fn a_name_that_gives_the_same_file_name_as_another_is_refused() {
    let dir = temp_dir("friends-same-file-name");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let close = friend_yaml(&dir, "close.yaml", "Bridge?", "Fake Game");
    let message = flow.app.friends_add(id.clone(), close).await.unwrap_err();
    assert!(message.contains("is too close to Bridge"), "{message}");
    assert!(!banned(&message), "{message}");

    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "ab.yaml", "A B", "Fake Game"))
        .await
        .unwrap();
    let under = friend_yaml(&dir, "a_b.yaml", "a_b", "Fake Game");
    let message = flow.app.friends_add(id.clone(), under).await.unwrap_err();
    assert!(message.contains("is too close to A B"), "{message}");
    assert_eq!(flow.app.games().await[0].friends.as_ref().unwrap().len(), 1);
    assert_eq!(kept_friend_files(&game_folder(&dir, &id)).len(), 1);
}

/// A friend whose kept file went missing is shown as missing and can be added again.
#[tokio::test(start_paused = true)]
async fn a_friend_whose_file_is_gone_is_marked_and_can_be_added_again() {
    let dir = temp_dir("friends-missing-readd");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let folder = game_folder(&dir, &id);
    for file in kept_friend_files(&folder) {
        fs::remove_file(folder.join(file)).unwrap();
    }
    assert!(flow.app.games().await[0].friends.as_ref().unwrap()[0].missing);

    let again = flow
        .app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara2.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let friends = again.friends.unwrap();
    assert_eq!(friends.len(), 1);
    assert!(!friends[0].missing);
    assert_eq!(kept_friend_files(&folder).len(), 1);
}

/// A shuffled game's file that games.json places outside the game's folder is never deleted; the
/// record just forgets it.
#[tokio::test(start_paused = true)]
async fn a_stale_shuffle_outside_the_folder_is_left_alone() {
    let dir = temp_dir("friends-stale-outside");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    let outside = dir.join("outside.zip");
    let path = dir.join("data").join("games.json");
    let point_outside = || {
        fs::write(&outside, "keep me").unwrap();
        let mut list = games::load(&path);
        list[0].website = true;
        list[0].zip = Some(outside.clone());
        games::save(&path, &list).unwrap();
    };

    // A change to the list drops the stale shuffle.
    point_outside();
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    assert!(outside.exists());
    assert_eq!(games::load(&path)[0].zip, None);

    // So does a start on archipelago.gg.
    point_outside();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    launch_when_ready(&flow.app, &id).await;
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep me");
    assert_ne!(games::load(&path)[0].zip.as_deref(), Some(outside.as_path()));
}

// rom-warning: a game that host.py's inspect says can't be shuffled without its base ROM.
const ROM_GAME: &str = "Super Mario World";
// rom-warning: one that needs its ROM too, but isn't among the Library's ROM games.
const UNLISTED_ROM_GAME: &str = "Unlisted Rom Game";

#[tokio::test(start_paused = true)]
async fn a_friend_whose_game_needs_a_rom_is_marked_until_the_library_finds_it() {
    let dir = temp_dir("friends-needs-rom");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    // The Library knows Super Mario World's ROM but has found none yet.
    lock(&flow.app.inner.library).games = Some(vec![crate::library::RomGame {
        game: ROM_GAME.into(),
        hashes: vec!["abc".into()],
        patch_file_endings: vec![".smc".into()],
        rom_file_ending: ".sfc".into(),
        description: String::new(),
        parts: vec![],
    }]);
    let id = new_friends_game(&flow.app).await;
    for (name, game) in [("Mara", ROM_GAME), ("Link", UNLISTED_ROM_GAME), ("Sam", "Fake Game")] {
        flow.app
            .friends_add(id.clone(), friend_yaml(&dir, &format!("{name}.yaml"), name, game))
            .await
            .unwrap();
    }
    let marks = |friends: Vec<crate::api::Friend>| -> Vec<(String, bool, bool)> {
        friends
            .into_iter()
            .map(|f| (f.name, f.needs_rom, f.rom_addable))
            .collect()
    };
    let listed = || async { marks(flow.app.games().await.remove(0).friends.unwrap()) };
    // A ROM folder can help Mara; Link's game is one the Library has no ROM for, so no folder can.
    assert_eq!(
        listed().await,
        [
            ("Mara".to_string(), true, true),
            ("Link".to_string(), true, false),
            ("Sam".to_string(), false, false),
        ]
    );

    // The Library finds the ROM (a ROM folder was added): Mara's mark goes, Link's stays.
    let rom = dir.join("smw.sfc");
    fs::write(&rom, "rom").unwrap();
    flow.app.inner.update_settings(|s| {
        s.roms
            .insert(crate::library::rom_key("abc"), rom.to_string_lossy().into_owned());
    });
    assert_eq!(
        listed().await,
        [
            ("Mara".to_string(), false, true),
            ("Link".to_string(), true, false),
            ("Sam".to_string(), false, false),
        ]
    );
}

/// On this computer, each friend whose game needs a file gets it pulled out of the shuffle and
/// listed by name, inside the game's folder.
#[tokio::test(start_paused = true)]
async fn starting_on_this_computer_lists_the_files_friends_need() {
    let dir = temp_dir("friends-files");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    for name in ["Mara", "Sam"] {
        flow.app
            .friends_add(id.clone(), friend_yaml(&dir, &format!("{name}.yaml"), name, "Fake Game"))
            .await
            .unwrap();
    }
    flow.app.friends_start(id.clone(), false).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &id).await;

    assert_eq!(view.friend_files.len(), 1, "{:?}", view.friend_files);
    let file = &view.friend_files[0];
    assert_eq!(file.name, "Mara");
    let path = PathBuf::from(&file.path);
    assert_eq!(path.parent(), Some(game_folder(&dir, &id).as_path()));
    assert_eq!(fs::read(&path).unwrap(), b"mara");
}

/// On archipelago.gg, friends get their files from the link: none are listed here.
#[tokio::test(start_paused = true)]
async fn starting_on_archipelago_gg_lists_no_files() {
    let dir = temp_dir("friends-files-website");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    flow.app.friends_start(id.clone(), true).await.unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = launch_when_ready(&flow.app, &id).await;
    assert!(view.friend_files.is_empty());
}

/// A ROM game on archipelago.gg whose shuffled game is gone from this computer says so before
/// joining, and offers to forget it.
#[tokio::test(start_paused = true)]
async fn a_website_game_whose_files_are_gone_says_so_and_offers_forget() {
    let dir = temp_dir("friends-website-files-gone");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let id = new_friends_game(&flow.app).await;
    let path = dir.join("data").join("games.json");
    let mut list = games::load(&path);
    list[0].start = GameStart::Rom;
    list[0].website = true;
    list[0].link = Some(ROOM_PAGE.into());
    list[0].zip = Some(game_folder(&dir, &id).join("AP_4711.zip"));
    games::save(&path, &list).unwrap();

    flow.app.game_start(id.clone()).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "This game's files are missing from this computer.".into()
        }
    );
    assert_eq!(shuffle.fix, Some(StartFix::Forget));
    assert!(flow.connector.urls().is_empty(), "nothing was joined");
}

/// A kept friend file that went bad after it was added fails the shuffle in plain words, never
/// host.py's own.
#[tokio::test(start_paused = true)]
async fn a_friend_file_gone_bad_before_start_fails_in_plain_words() {
    let dir = temp_dir("friends-gone-bad");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = new_friends_game(&flow.app).await;
    flow.app
        .friends_add(id.clone(), friend_yaml(&dir, "Mara.yaml", "Mara", "Fake Game"))
        .await
        .unwrap();
    let folder = game_folder(&dir, &id);
    for file in kept_friend_files(&folder) {
        fs::write(folder.join(file), "broken").unwrap();
    }

    flow.app.friends_start(id.clone(), false).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let shuffle = step_of(&view, StartStep::Shuffle);
    assert_eq!(
        shuffle.state,
        StepState::Failed {
            message: "pallago couldn't shuffle this game.".into()
        }
    );
}

// run titles:
fn is_generated_title(title: &str) -> bool {
    title.split(' ').count() == 2 && title.split(' ').all(|w| w.chars().next().is_some_and(char::is_uppercase))
}

#[tokio::test(start_paused = true)]
async fn every_way_to_make_a_game_stores_the_given_title_or_a_generated_one() {
    let dir = temp_dir("titles-create");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let app = &flow.app;
    find_recipe(app, &dir).await;

    let given = app
        .friends_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), Some("  Our run ".into()))
        .await
        .unwrap();
    assert_eq!(given.title, "Our run");
    let made = app
        .friends_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), Some("  ".into()))
        .await
        .unwrap();
    assert!(is_generated_title(&made.title), "{}", made.title);
    let too_long = app
        .friends_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), Some("x".repeat(41)))
        .await;
    assert!(too_long.unwrap_err().contains("40"));
    assert_eq!(app.games().await.len(), 2, "a refused title saves nothing");

    let new = app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), Some("Solo".into()))
        .await
        .unwrap();
    assert_eq!(new.title, "Solo");
    app.game_cancel().await;

    let joined = app
        .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), Some("Joined".into()))
        .await;
    // A game is already starting (or was); either way a refusal is not a title problem.
    if let Ok(joined) = joined {
        assert_eq!(joined.title, "Joined");
    }
}

#[tokio::test(start_paused = true)]
async fn a_join_by_address_or_file_without_a_title_gets_a_generated_one() {
    let dir = temp_dir("titles-join");
    let flow = flow_app(&dir, Host::works(), rom_ready(&dir));
    let by_file = flow
        .app
        .game_join_file(friends_file(&dir, "AP_1_P1_Bridge_linked.apemerald"), None)
        .await
        .unwrap();
    assert!(is_generated_title(&by_file.title), "{}", by_file.title);
    flow.app.game_cancel().await;

    let dir = temp_dir("titles-join-address");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let by_address = flow
        .app
        .game_join(ADDRESS.into(), "Bridge".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    assert!(is_generated_title(&by_address.title), "{}", by_address.title);
}

#[tokio::test(start_paused = true)]
async fn a_game_can_be_renamed_and_keeps_the_name() {
    let dir = temp_dir("titles-rename");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    let id = new_friends_game(&flow.app).await;
    let renamed = flow.app.game_rename(id.clone(), "  Friday run ".into()).await.unwrap();
    assert_eq!(renamed.title, "Friday run");
    assert!(flow.app.game_rename(id.clone(), "x".repeat(41)).await.unwrap_err().contains("40"));
    assert!(flow.app.game_rename("000000000000".into(), "A".into()).await.is_err());
    assert_eq!(flow.app.games().await[0].title, "Friday run", "a refusal changes nothing");
    let regenerated = flow.app.game_rename(id, "   ".into()).await.unwrap();
    assert!(is_generated_title(&regenerated.title), "{}", regenerated.title);
    flow.app.shutdown();
    let second = flow_app(&dir, Host::works(), Vec::new());
    assert_eq!(second.app.games().await[0].title, regenerated.title);
}

#[tokio::test(start_paused = true)]
async fn old_games_without_a_title_are_named_once_and_keep_it() {
    let dir = temp_dir("titles-old");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    new_friends_game(&flow.app).await;
    new_friends_game(&flow.app).await;
    flow.app.shutdown();
    // An old file: no title on any record.
    let path = dir.join("data").join("games.json");
    let mut text = fs::read_to_string(&path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    for record in value.as_array_mut().unwrap() {
        record.as_object_mut().unwrap().remove("title");
    }
    text = serde_json::to_string(&value).unwrap();
    fs::write(&path, text).unwrap();

    let second = flow_app(&dir, Host::works(), Vec::new());
    let first: Vec<String> = second.app.games().await.into_iter().map(|g| g.title).collect();
    assert!(first.iter().all(|t| is_generated_title(t)), "{first:?}");
    assert_ne!(first[0], first[1]);
    assert!(!fs::read_to_string(&path).unwrap().contains("\"title\": \"\""));
    second.app.shutdown();
    let third = flow_app(&dir, Host::works(), Vec::new());
    let again: Vec<String> = third.app.games().await.into_iter().map(|g| g.title).collect();
    assert_eq!(first, again);
}

// finished-rom: a Final Fantasy room (the fake tracker is Bridge), and the NES core a start needs.
const FF_ROOM: &str = r#"[["Bridge","Final Fantasy"],["Mara","Fake Game"]]"#;

fn nes_ready(dir: &Path) -> Vec<PathBuf> {
    let home = dir.join("home");
    vec![
        PathBuf::from(RETROARCH),
        home.join(".config/retroarch/cores/fceumm_libretro.so"),
        home.join(".config/retroarch/cores/fceumm_libretro.info"),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_website_game_joined_without_its_rom_asks_for_the_rom_from_the_site() {
    let dir = temp_dir("flows-ff-joined");
    let flow = flow_app(&dir, Host::works(), nes_ready(&dir));
    let app = &flow.app;
    room_up(&flow, FF_ROOM, 38281);
    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Final Fantasy".into(), None)
        .await
        .unwrap();

    let stopped = wait_for_start(app, |v| !v.running).await;
    let set_up = step_of(&stopped, StartStep::SetUp);
    assert_eq!(set_up.fix, Some(StartFix::ChooseFile));
    assert_eq!(
        set_up.state,
        StepState::Failed {
            message: "Choose your Final Fantasy ROM from finalfantasyrandomizer.com: the .nes file the website gave you with your settings file.".into()
        }
    );
    assert_eq!(stopped.site.as_ref().map(|s| s.site_name.as_str()), Some("finalfantasyrandomizer.com"));
    assert!(flow.launcher.play_calls("patch").is_empty());
    assert_eq!(app.games().await[0].id, saved.id);
}

#[tokio::test(start_paused = true)]
async fn a_website_rom_added_to_a_joined_game_starts_without_a_patch() {
    let dir = temp_dir("flows-ff-added");
    let flow = flow_app(&dir, Host::works(), nes_ready(&dir));
    let app = &flow.app;
    room_up(&flow, FF_ROOM, 38281);
    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Final Fantasy".into(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| !v.running).await;

    let rom = dir.join("ff.good.nes");
    fs::write(&rom, "rom").unwrap();
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.game_add_file(saved.id.clone(), rom.to_string_lossy().into_owned())
        .await
        .unwrap();
    let view = launch_when_ready(app, &saved.id).await;

    assert!(view.done);
    assert_eq!(step_of(&view, StartStep::SetUp).state, StepState::Done);
    assert!(flow.launcher.play_calls("patch").is_empty(), "pallago never patches a ROM the website made");
    assert_eq!(flow.connector.urls().len(), 1, "the tracker joins once");
}

#[tokio::test(start_paused = true)]
async fn a_website_rom_made_for_another_player_is_refused_by_name() {
    // The directory name has "ash" in it, so the scripted helper reads this ROM as Ash's.
    let dir = temp_dir("flows-ff-ash");
    let flow = flow_app(&dir, Host::works(), nes_ready(&dir));
    let app = &flow.app;
    room_up(&flow, FF_ROOM, 38281);
    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Final Fantasy".into(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| !v.running).await;

    let rom = dir.join("ff.good.nes");
    fs::write(&rom, "rom").unwrap();
    app.game_add_file(saved.id.clone(), rom.to_string_lossy().into_owned())
        .await
        .unwrap();
    let stopped = wait_for_start(app, |v| !v.running).await;
    assert_eq!(
        step_of(&stopped, StartStep::SetUp).state,
        StepState::Failed {
            message: "That ROM was made for Ash, but you're Bridge in this game.".into()
        }
    );
    assert_eq!(step_of(&stopped, StartStep::SetUp).fix, Some(StartFix::ChooseFile));
}

// finished-rom: the Starting screen's "Choose file…" takes any file; a zip or another file gets this row's words.
#[tokio::test(start_paused = true)]
async fn a_zip_or_other_file_for_a_website_game_says_what_to_choose() {
    let dir = temp_dir("flows-ff-zip");
    let flow = flow_app(&dir, Host::works(), nes_ready(&dir));
    let app = &flow.app;
    room_up(&flow, FF_ROOM, 38281);
    let saved = app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Final Fantasy".into(), None)
        .await
        .unwrap();
    wait_for_start(app, |v| !v.running).await;

    for (file, message) in [
        ("ff.zip", "Unzip it first, then choose the .nes file inside."),
        ("ff.txt", "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com."),
    ] {
        let path = dir.join(file);
        fs::write(&path, "x").unwrap();
        app.game_add_file(saved.id.clone(), path.to_string_lossy().into_owned())
            .await
            .unwrap();
        let stopped = wait_for_start(app, |v| !v.running).await;
        let set_up = step_of(&stopped, StartStep::SetUp);
        assert_eq!(set_up.state, StepState::Failed { message: message.into() }, "{file}");
        assert_eq!(set_up.fix, Some(StartFix::ChooseFile));
    }
    assert!(flow.launcher.play_calls("info").is_empty(), "neither file reaches the patch reader");
}

#[tokio::test(start_paused = true)]
async fn a_game_made_on_the_website_keeps_its_settings_file_and_its_rom() {
    let dir = temp_dir("flows-ff-site");
    let flow = flow_app(&dir, Host::works(), nes_ready(&dir));
    let app = &flow.app;
    let rom = dir.join("ff.good.nes");
    fs::write(&rom, "rom").unwrap();
    app.play_choose_retroarch(RETROARCH.into()).await;
    let text = "name: Bridge\ngame: Final Fantasy\n";
    let settings = dir.join("ff-settings.yaml");
    fs::write(&settings, text).unwrap();
    let rom_path = rom.to_string_lossy().into_owned();

    let saved = app
        .game_new_from_site(
            "Final Fantasy".into(),
            rom_path.clone(),
            settings.to_string_lossy().into_owned(),
            false,
            None,
        )
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(game_folder(&dir, &saved.id).join("player.yaml")).unwrap(), text);
    assert_eq!(
        lock(&app.inner.settings).roms.get("finished.Final Fantasy.Bridge"),
        Some(&rom_path)
    );
    let view = launch_when_ready(app, &saved.id).await;
    assert!(view.done);
    assert!(flow.launcher.play_calls("patch").is_empty());

    // A file that isn't a settings file: the helper's words, and no game made.
    let bad = dir.join("bad-settings.yaml");
    fs::write(&bad, text).unwrap();
    let error = app
        .game_new_from_site(
            "Final Fantasy".into(),
            rom_path,
            bad.to_string_lossy().into_owned(),
            false,
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(error, "That isn't a settings file from finalfantasyrandomizer.com.");
    assert_eq!(app.games().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_mystic_quest_game_waits_for_its_rom_from_the_website() {
    let dir = temp_dir("flows-mq");
    let home = dir.join("home");
    let present = vec![
        PathBuf::from(RETROARCH),
        home.join(".config/retroarch/cores/bsnes_mercury_performance_libretro.so"),
    ];
    let flow = flow_app(&dir, Host { mystic: true, ..Host::works() }, present);
    let app = &flow.app;
    let saved = app
        .game_new("Final Fantasy Mystic Quest".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap();

    let stopped = wait_for_start(app, |v| !v.running).await;
    assert_eq!(step_of(&stopped, StartStep::SetUp).fix, Some(StartFix::Checklist));
    let row = app
        .inner
        .play_view()
        .unwrap()
        .checklist
        .into_iter()
        .find(|item| item.row == crate::api::ChecklistRow::Rom)
        .unwrap();
    assert_eq!(row.title, "Your Final Fantasy Mystic Quest ROM from ap.ffmqrando.net");
    assert!(!row.done);
    assert!(flow.launcher.play_calls("patch").is_empty());

    let good = dir.join("mq.good.sfc");
    fs::write(&good, "rom").unwrap();
    app.play_choose_rom(good.to_string_lossy().into_owned()).await;
    assert!(app.inner.play_view().unwrap().checklist.iter().any(|item| item.row == crate::api::ChecklistRow::Rom && item.done));
    // The ROM is checked by `play.py rom <patch> <rom>` against this game's own .apmq, which is what
    // lets the helper refuse a ROM made from another game's file.
    let checks = flow.launcher.play_calls("rom");
    let check = checks.last().unwrap();
    assert!(check[2].ends_with(".apmq"), "{check:?}");
    assert_eq!(check[3], good.to_string_lossy());
    assert_eq!(saved.game, "Final Fantasy Mystic Quest");
}

/// The ids of the saved runs the tracker is connected to now.
async fn live_runs(app: &App) -> Vec<String> {
    app.games().await.into_iter().filter(|g| g.live).map(|g| g.id).collect()
}

/// The run the tracker is connected to is live, and only that one; leaving its room ends it.
#[tokio::test(start_paused = true)]
async fn only_the_tracked_run_is_live() {
    let dir = temp_dir("live-only");
    let flow = tracked_start(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    let tracked = flow.app.games().await.remove(0).id;
    let other = new_friends_game(&flow.app).await;
    assert_eq!(live_runs(&flow.app).await, vec![tracked.clone()]);
    assert_ne!(tracked, other);
    flow.app.disconnect().await;
    assert!(live_runs(&flow.app).await.is_empty());
}

/// A reconnecting tracker is still in its run's room, so the run stays live.
#[tokio::test(start_paused = true)]
async fn a_run_stays_live_while_the_tracker_reconnects() {
    let dir = temp_dir("live-reconnecting");
    let tracker = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![tracker.clone()]).await;
    tracker.close();
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Reconnecting).await;
    assert_eq!(live_runs(&flow.app).await.len(), 1);
}

/// Another player in the run's room, under another name, does not make the run live.
#[tokio::test(start_paused = true)]
async fn another_player_in_the_same_room_is_not_live() {
    let dir = temp_dir("live-other-player");
    let mara = HANDSHAKE[2]
        .replace("\"slot\":1", "\"slot\":2")
        .replace("\"alias\":\"Bridge\"", "\"alias\":\"Mara\"")
        .replace("\"name\":\"Bridge\"", "\"name\":\"Mara\"")
        .replace("\"slot_info\":{\"1\"", "\"slot_info\":{\"2\"");
    let other = FakeTransport::new(&[HANDSHAKE[0], HANDSHAKE[1], &mara], false);
    let flow = tracked_start(&dir, vec![FakeTransport::new(&HANDSHAKE, false), other]).await;
    flow.app.disconnect().await;
    flow.app.join("127.0.0.1:38281".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| {
        s.slot_name == "Mara" && s.status == ConnectionStatus::Connected
    })
    .await;
    assert!(live_runs(&flow.app).await.is_empty());
}

/// Connected to another room, the run is not live.
#[tokio::test(start_paused = true)]
async fn a_run_is_not_live_in_another_room() {
    let dir = temp_dir("live-other-room");
    let other = FakeTransport::new(&HANDSHAKE, false);
    let flow = tracked_start(&dir, vec![FakeTransport::new(&HANDSHAKE, false), other]).await;
    flow.app.disconnect().await;
    flow.app.join("archipelago.gg:38999".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| {
        s.room == "archipelago.gg:38999" && s.status == ConnectionStatus::Connected
    })
    .await;
    assert!(live_runs(&flow.app).await.is_empty());
}

/// Run A: a game hosted on this computer, played through and connected to its room (live).
async fn live_hosted_run(dir: &Path, transports: Vec<Arc<FakeTransport>>) -> (Flow, String) {
    live_hosted_run_on(dir, Host::works(), transports).await
}

async fn live_hosted_run_on(
    dir: &Path,
    host: Host,
    transports: Vec<Arc<FakeTransport>>,
) -> (Flow, String) {
    let flow = flow_app_with(dir, host, Vec::new(), transports);
    find_recipe(&flow.app, dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let id = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    launch_when_ready(&flow.app, &id).await;
    wait_for_saved(&flow.app, |g| g.done == 1).await;
    (flow, id)
}

async fn title_of(app: &App, id: &str) -> String {
    app.games().await.into_iter().find(|g| g.id == id).unwrap().title
}

/// The Leave questions the screens were sent, one per time a question opened.
fn leave_asks(sink: &Recorder) -> Vec<String> {
    let mut asks = Vec::new();
    let mut open = false;
    for event in lock(&sink.0).iter() {
        let Event::Start(view) = event else { continue };
        match &view.ask {
            Some(StartAsk::Leave { message }) => {
                if !open {
                    asks.push(message.clone());
                }
                open = true;
            }
            _ => open = false,
        }
    }
    asks
}

/// The position of the first recorded event at or after `from` that `matches`.
fn event_from(sink: &Recorder, from: usize, matches: impl Fn(&Event) -> bool) -> Option<usize> {
    lock(&sink.0).iter().enumerate().skip(from).find(|(_, e)| matches(e)).map(|(i, _)| i)
}

fn leave_opened(e: &Event) -> bool {
    matches!(e, Event::Start(v) if matches!(v.ask, Some(StartAsk::Leave { .. })))
}

/// Starting another game while this one is live asks first; "no" changes nothing at all.
#[tokio::test(start_paused = true)]
async fn a_start_asks_before_leaving_a_live_game_and_no_changes_nothing() {
    let dir = temp_dir("leave-no");
    let (flow, a) = live_hosted_run(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    let a_title = title_of(&flow.app, &a).await;
    let before = flow.app.session().await;
    let urls = flow.connector.urls();
    let b = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(false).await;
    let stopped = wait_for_start(&flow.app, |v| !v.running).await;
    assert!(stopped.ask.is_none());
    assert_eq!(
        leave_asks(&flow.sink),
        vec![format!("You're playing {a_title}, which runs on this computer. Leave it, stop it and start {}?", b.title)]
    );
    assert_eq!(replace_asks(&flow.sink), 0);
    let session = flow.app.session().await;
    assert_eq!(session.status, ConnectionStatus::Connected);
    assert_eq!(session.room, before.room);
    assert_eq!(flow.connector.urls(), urls);
    assert!(matches!(flow.app.host().await.phase, HostPhase::Hosted { .. }));
    assert_eq!(live_runs(&flow.app).await, vec![a]);
}

/// Yes to a hosted live game: the tracker leaves before the old room stops, and the new game is live.
#[tokio::test(start_paused = true)]
async fn a_yes_stops_the_hosted_live_game_after_the_tracker_leaves_it() {
    let dir = temp_dir("leave-hosted-yes");
    let transports = vec![FakeTransport::new(&HANDSHAKE, false), FakeTransport::new(&HANDSHAKE, false)];
    let (flow, a) = live_hosted_run(&dir, transports).await;
    let a_title = title_of(&flow.app, &a).await;
    let b = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    let asked = event_from(&flow.sink, 0, leave_opened).unwrap();
    flow.app.game_answer(true).await;
    // Not launched: the fake game A launched is still running.
    wait_for_start(&flow.app, |v| v.ready && !v.running).await;
    assert_eq!(
        leave_asks(&flow.sink),
        vec![format!("You're playing {a_title}, which runs on this computer. Leave it, stop it and start {}?", b.title)]
    );
    assert_eq!(replace_asks(&flow.sink), 0);
    let idle = event_from(&flow.sink, asked, |e| {
        matches!(e, Event::Session(s) if s.status == ConnectionStatus::Idle)
    })
    .unwrap();
    let stopped = event_from(&flow.sink, asked, |e| {
        matches!(e, Event::Host(h) if !matches!(h.phase, HostPhase::Hosted { .. }))
    })
    .unwrap();
    assert!(idle < stopped, "the tracker left the room before it stopped");
    assert_eq!(live_runs(&flow.app).await, vec![b.id]);
}

/// Yes to a live game that is only joined: the old connection stays until the new join connects,
/// and a game hosted here stays hosted.
#[tokio::test(start_paused = true)]
async fn a_yes_joins_another_game_and_keeps_the_hosted_room_up() {
    let dir = temp_dir("leave-joined-yes");
    let transports = vec![FakeTransport::new(&HANDSHAKE, false), FakeTransport::new(&HANDSHAKE, false)];
    let (flow, a) = live_hosted_run(&dir, transports).await;
    let a_title = title_of(&flow.app, &a).await;
    let room = match flow.app.host().await.phase {
        HostPhase::Hosted { game } => game.join_address,
        other => panic!("not hosted: {other:?}"),
    };
    let b = flow
        .app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    let asked = event_from(&flow.sink, 0, leave_opened).unwrap();
    flow.app.game_answer(true).await;
    wait_for_store(&flow.app, |s| s.room == ADDRESS && s.status == ConnectionStatus::Connected).await;
    assert_eq!(live_runs(&flow.app).await, vec![b.id.clone()]);
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(
        leave_asks(&flow.sink),
        vec![format!("You're playing {a_title}. Leave it and start {}?", b.title)]
    );
    assert_eq!(replace_asks(&flow.sink), 0);
    assert!(event_from(&flow.sink, asked, |e| {
        matches!(e, Event::Session(s) if s.status == ConnectionStatus::Idle)
    })
    .is_none());
    assert!(matches!(
        flow.app.host().await.phase,
        HostPhase::Hosted { game } if game.join_address == room
    ));
}

/// The live game is named by the session when no saved run is live (an unsaved join).
#[tokio::test(start_paused = true)]
async fn a_start_names_the_game_of_an_unsaved_live_connection() {
    let dir = temp_dir("leave-unsaved");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![FakeTransport::new(&HANDSHAKE, false)]);
    find_recipe(&flow.app, &dir).await;
    flow.app.join("127.0.0.1:38281".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    let b = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(
        leave_asks(&flow.sink),
        vec![format!("You're playing Pokemon Emerald. Leave it and start {}?", b.title)]
    );
    assert_eq!(flow.connector.urls().len(), 1);
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Connected);
}

/// A yes to a joined game whose room is gone fails before its join: the live game stays connected.
#[tokio::test(start_paused = true)]
async fn a_start_that_fails_before_its_join_keeps_the_live_connection() {
    let dir = temp_dir("leave-fails-before-join");
    let (flow, a) = live_hosted_run(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    let room = flow.app.session().await.room;
    // No answer for the room page: archipelago.gg says the game is gone.
    flow.app
        .game_join(ROOM_PAGE.into(), "Mara".into(), "Fake Game".into(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(true).await;
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(
        step_of(&view, StartStep::Room).state,
        StepState::Failed { message: "This game is gone from archipelago.gg.".into() }
    );
    let session = flow.app.session().await;
    assert_eq!((session.status, session.room), (ConnectionStatus::Connected, room));
    assert_eq!(live_runs(&flow.app).await, vec![a]);
    assert!(matches!(flow.app.host().await.phase, HostPhase::Hosted { .. }));
}

/// Retrying the live game itself asks nothing.
#[tokio::test(start_paused = true)]
async fn starting_the_live_game_again_asks_nothing() {
    let dir = temp_dir("leave-retry");
    let (flow, a) = live_hosted_run(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    flow.app.game_start(a.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| v.ready && !v.running).await;
    assert!(leave_asks(&flow.sink).is_empty());
    assert_eq!(live_runs(&flow.app).await, vec![a]);
}

/// Cancelling while the question is open leaves the live connection and the hosted room alone.
#[tokio::test(start_paused = true)]
async fn cancelling_the_leave_question_changes_nothing() {
    let dir = temp_dir("leave-cancel");
    let (flow, a) = live_hosted_run(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    let urls = flow.connector.urls();
    flow.app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_cancel().await;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Connected);
    assert_eq!(flow.connector.urls(), urls);
    assert!(matches!(flow.app.host().await.phase, HostPhase::Hosted { .. }));
    assert_eq!(live_runs(&flow.app).await, vec![a]);
}

/// Forgetting the live game disconnects the tracker and removes the game.
#[tokio::test(start_paused = true)]
async fn forgetting_the_live_game_disconnects_it() {
    let dir = temp_dir("leave-forget");
    let (flow, a) = live_hosted_run(&dir, vec![FakeTransport::new(&HANDSHAKE, false)]).await;
    flow.app.game_forget(a).await.unwrap();
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Idle);
    assert!(flow.app.games().await.is_empty());
}

/// An older join that times out after a newer connection took over leaves that connection up.
#[tokio::test(start_paused = true)]
async fn an_older_join_timing_out_does_not_hang_up_a_newer_connection() {
    let dir = temp_dir("join-superseded");
    // The older join's connection never answers; the newer one does.
    let silent = FakeTransport::new(&[], false);
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![silent, FakeTransport::new(&HANDSHAKE, false)]);
    find_recipe(&flow.app, &dir).await;
    flow.app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| v.details.is_some() && v.running).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    flow.app.disconnect().await;
    flow.app.join("127.0.0.1:38281".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| {
        s.status == ConnectionStatus::Connected && s.room == "127.0.0.1:38281"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    let session = flow.app.session().await;
    assert_eq!(session.status, ConnectionStatus::Connected);
    assert_eq!(session.room, "127.0.0.1:38281");
}

/// An old connection still up when a join begins is not the join's success: the start's join
/// finishes only once the tracker is in the new room.
#[tokio::test(start_paused = true)]
async fn a_start_is_done_only_once_the_tracker_is_in_its_room() {
    let dir = temp_dir("join-old-connection");
    let old = FakeTransport::new(&HANDSHAKE, false);
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![old, FakeTransport::new(&HANDSHAKE, false)]);
    find_recipe(&flow.app, &dir).await;
    flow.app.join("archipelago.gg:38999".into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    flow.app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Room).state == StepState::Done).await;
    assert_eq!(flow.app.session().await.room, ADDRESS);
}

/// Joined by hand, then continued from its saved run (joined by link): the tracker is already
/// in that room, so nothing is asked and nothing new is connected.
#[tokio::test(start_paused = true)]
async fn continuing_a_run_joined_by_hand_by_link_asks_nothing() {
    let dir = temp_dir("leave-by-hand-link");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![FakeTransport::new(&HANDSHAKE, false)]);
    room_up(&flow, EMERALD_ROOM, 38281);
    flow.app.join(ADDRESS.into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    let saved = flow
        .app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Pokemon Emerald".into(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;
    assert!(leave_asks(&flow.sink).is_empty());
    assert_eq!(flow.connector.urls().len(), 1);
    assert_eq!(live_runs(&flow.app).await, vec![saved.id]);
}

/// The same, by a bare address: the saved run has no game name yet, so only the room counts.
#[tokio::test(start_paused = true)]
async fn continuing_a_run_joined_by_hand_by_address_asks_nothing() {
    let dir = temp_dir("leave-by-hand-address");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![FakeTransport::new(&HANDSHAKE, false)]);
    flow.app.join(ADDRESS.into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    let saved = flow
        .app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| !v.running).await;
    assert!(leave_asks(&flow.sink).is_empty());
    assert_eq!(flow.connector.urls().len(), 1);
    assert_eq!(live_runs(&flow.app).await, vec![saved.id]);
}

/// The same player name in another room is a different connection: the start asks.
#[tokio::test(start_paused = true)]
async fn a_same_named_player_in_another_room_is_asked_about() {
    let dir = temp_dir("leave-other-room-same-name");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![FakeTransport::new(&HANDSHAKE, false)]);
    flow.app.join(ADDRESS.into(), "Bridge".into(), None).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    flow.app
        .game_join("archipelago.gg:38999".into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(leave_asks(&flow.sink).len(), 1);
    assert_eq!(flow.connector.urls().len(), 1);
}

/// A start begun while idle asks once when the player joins another game by hand during its
/// shuffle; "no" leaves that connection alone.
#[tokio::test(start_paused = true)]
async fn a_join_by_hand_during_a_shuffle_is_asked_about_once() {
    let dir = temp_dir("leave-during-shuffle");
    let host = Host { generate: Answer::Late, ..Host::works() };
    let flow = flow_app_with(&dir, host, Vec::new(), vec![FakeTransport::new(&HANDSHAKE, false)]);
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    flow.app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Shuffle).state == StepState::Running).await;
    flow.app.join("archipelago.gg:38999".into(), "Bridge".into(), None).await;
    wait_for_start(&flow.app, |v| matches!(v.ask, Some(StartAsk::Leave { .. }))).await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(leave_asks(&flow.sink).len(), 1);
    let session = flow.app.session().await;
    assert_eq!((session.status, session.room.as_str()), (ConnectionStatus::Connected, "archipelago.gg:38999"));
    assert_eq!(flow.connector.urls().len(), 1);
}

// ---------- Another connection taking over ----------

/// The room of the game joined by hand in these tests.
const ELSEWHERE: &str = "archipelago.gg:38999";

fn answers() -> Arc<FakeTransport> {
    FakeTransport::new(&HANDSHAKE, false)
}

/// Joins `address` by hand as Bridge and waits until the tracker is connected there.
async fn join_by_hand(app: &App, address: &str) {
    app.join(address.into(), "Bridge".into(), None).await;
    wait_for_store(app, |s| s.room == address && s.status == ConnectionStatus::Connected).await;
}

fn asks_to_leave(v: &StartView) -> bool {
    matches!(v.ask, Some(StartAsk::Leave { .. }))
}

/// A run whose join is in flight when the player joins another game by hand: the run's Room step
/// fails at once and can be retried, whatever the other room answers.
async fn replaced_join(name: &str, after_ms: u64, other: Arc<FakeTransport>) -> Flow {
    let dir = temp_dir(name);
    let silent = FakeTransport::new(&[], false);
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![silent, other]);
    flow.app
        .game_join(ADDRESS.into(), "Bridge".into(), String::new(), None)
        .await
        .unwrap();
    wait_for_store(&flow.app, |s| s.room == ADDRESS && s.status == ConnectionStatus::Connecting).await;
    tokio::time::sleep(Duration::from_millis(after_ms)).await;
    let began = tokio::time::Instant::now();
    flow.app.join(ELSEWHERE.into(), "Bridge".into(), None).await;
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    assert!(began.elapsed() < Duration::from_secs(1), "it ends at once");
    let room = step_of(&view, StartStep::Room);
    assert_eq!(
        room.state,
        StepState::Failed { message: "The tracker joined another game instead. Try again.".into() }
    );
    assert_eq!(room.fix, Some(StartFix::Retry));
    flow
}

#[tokio::test(start_paused = true)]
async fn another_rooms_connection_is_not_a_joins_success() {
    // Before the join's first look at the session, and after it has seen its own room.
    for after_ms in [0, 250] {
        let flow = replaced_join(&format!("join-replaced-{after_ms}"), after_ms, answers()).await;
        let session = flow.app.session().await;
        assert_eq!((session.status, session.room.as_str()), (ConnectionStatus::Connected, ELSEWHERE));
        let run = flow.app.games().await.remove(0);
        assert_eq!(run.game, "", "the other game's title is not saved to this run");
        assert!(!run.live);
    }
}

#[tokio::test(start_paused = true)]
async fn another_rooms_refusal_is_not_a_joins_refusal() {
    let refuses = FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, REFUSED], false);
    let flow = replaced_join("join-replaced-refused", 250, refuses).await;
    assert_eq!(flow.app.session().await.room, ELSEWHERE);
}

/// Run A is ready, then the player joins another game by hand. Launch game asks; Stay changes
/// nothing and can be pressed again; Leave starts the game and brings the tracker back to A.
async fn launch_asks_first(flow: &Flow, id: &str, started: impl Fn() -> bool) {
    let app = &flow.app;
    wait_for_start(app, |v| v.ready).await;
    let room = app.session().await.room;
    join_by_hand(app, ELSEWHERE).await;

    app.game_launch(id.to_string()).await.unwrap();
    wait_for_start(app, asks_to_leave).await;
    app.game_answer(false).await;
    let stayed = wait_for_start(app, |v| !v.running).await;
    assert!(stayed.ready && !stayed.done && stayed.ask.is_none());
    assert_eq!(step_of(&stayed, StartStep::Launch).state, StepState::Waiting);
    assert!(!started(), "no game starts");
    let session = app.session().await;
    assert_eq!((session.status, session.room.as_str()), (ConnectionStatus::Connected, ELSEWHERE));
    assert_eq!(flow.connector.urls().len(), 2);

    app.game_launch(id.to_string()).await.unwrap();
    wait_for_start(app, asks_to_leave).await;
    app.game_answer(true).await;
    wait_for_start(app, |v| v.done).await;
    wait_for_store(app, |s| s.room == room && s.status == ConnectionStatus::Connected).await;
    assert!(started());
    let title = title_of(app, id).await;
    assert_eq!(
        leave_asks(&flow.sink),
        vec![format!("You're playing Pokemon Emerald. Leave it and start {title}?"); 2]
    );
    assert_eq!(live_runs(app).await, vec![id.to_string()]);
}

#[tokio::test(start_paused = true)]
async fn launching_a_pc_game_asks_before_leaving_another_game() {
    let dir = temp_dir("launch-asks-pc");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers(), answers(), answers()]);
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let id = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    launch_asks_first(&flow, &id, || *lock(&flow.spawns) > 0).await;
}

#[tokio::test(start_paused = true)]
async fn launching_a_rom_game_asks_before_leaving_another_game() {
    let dir = temp_dir("launch-asks-rom");
    remember_rom(&dir, "Pokemon Emerald");
    let flow = flow_app_with(&dir, Host::works(), rom_ready(&dir), vec![answers(), answers(), answers()]);
    flow.app.play_choose_retroarch(RETROARCH.into()).await;
    let id = flow
        .app
        .game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    launch_asks_first(&flow, &id, || !flow.launcher.play_calls("client").is_empty()).await;
}

/// With no connection to leave, Launch game asks nothing.
#[tokio::test(start_paused = true)]
async fn launching_after_a_disconnect_asks_nothing() {
    let dir = temp_dir("launch-idle");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers(), answers()]);
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    let id = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    wait_for_start(&flow.app, |v| v.ready).await;
    flow.app.disconnect().await;
    launch_when_ready(&flow.app, &id).await;
    assert!(leave_asks(&flow.sink).is_empty());
}

/// A yes about one game is not a yes about a game joined after it: the start asks again.
#[tokio::test(start_paused = true)]
async fn a_yes_covers_only_the_connection_it_was_asked_about() {
    let dir = temp_dir("leave-yes-once");
    let host = Host { generate: Answer::Late, ..Host::works() };
    let (flow, _) = live_hosted_run_on(&dir, host, vec![answers(), answers()]).await;
    let b = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, asks_to_leave).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| step_of(v, StartStep::Shuffle).state == StepState::Running).await;
    join_by_hand(&flow.app, ELSEWHERE).await;
    wait_for_start(&flow.app, asks_to_leave).await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    let asks = leave_asks(&flow.sink);
    assert_eq!(asks.len(), 2);
    assert_eq!(asks[1], format!("You're playing Pokemon Emerald. Leave it and start {}?", b.title));
    let session = flow.app.session().await;
    assert_eq!((session.status, session.room.as_str()), (ConnectionStatus::Connected, ELSEWHERE));
}

/// A player who set an alias is still the run's player: the server sends "Alias (Name)" for them.
#[tokio::test(start_paused = true)]
async fn a_player_with_an_alias_is_still_the_runs_player() {
    let dir = temp_dir("live-alias");
    let connected = HANDSHAKE[2].replace("\"alias\":\"Bridge\"", "\"alias\":\"Cool (Bridge)\"");
    let tracker = FakeTransport::new(&[HANDSHAKE[0], HANDSHAKE[1], &connected], false);
    // Waits for the first check to be saved, so the progress reaches the run.
    let flow = tracked_start(&dir, vec![tracker.clone()]).await;
    assert_eq!(flow.app.session().await.slot_name, "Bridge");
    let runs = live_runs(&flow.app).await;
    assert_eq!(runs.len(), 1);
    tracker.push(&status_frame(1, 30));
    wait_for_saved(&flow.app, |g| g.finished).await;
}

/// This computer's address and the player's name are often used again: another game there is not
/// the run, so it gets none of its progress and forgetting the run leaves that game connected.
#[tokio::test(start_paused = true)]
async fn another_game_at_the_same_address_is_not_the_run() {
    let dir = temp_dir("live-other-seed");
    let info = HANDSHAKE[0].replace("\"seed_name\":\"S\"", "\"seed_name\":\"T\"");
    let other = FakeTransport::new(&[&info, HANDSHAKE[1], HANDSHAKE[2]], false);
    other.push(&status_frame(1, 30));
    other.push(ONE_CHECK);
    let flow = tracked_start(&dir, vec![answers(), other]).await;
    wait_for_start(&flow.app, |v| v.ask.is_some()).await;
    flow.app.game_answer(false).await;
    wait_for_start(&flow.app, |v| !v.running).await;
    flow.app.disconnect().await;
    join_by_hand(&flow.app, "127.0.0.1:38281").await;
    wait_for_store(&flow.app, |s| s.done_count() == 2 && s.client_status.get(&1) == Some(&30)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let run = flow.app.games().await.remove(0);
    assert!(!run.live && !run.finished);
    assert_eq!(run.done, 1);
    flow.app.game_forget(run.id).await.unwrap();
    assert_eq!(flow.app.session().await.status, ConnectionStatus::Connected);
}

/// Reconnecting to the same game keeps the run live and its progress saved.
#[tokio::test(start_paused = true)]
async fn a_run_is_live_again_after_a_reconnect() {
    let dir = temp_dir("live-reconnected");
    let (first, second) = (answers(), answers());
    let flow = tracked_start(&dir, vec![first.clone(), second.clone()]).await;
    first.close();
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Reconnecting).await;
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    assert_eq!(live_runs(&flow.app).await.len(), 1);
    second.push(ONE_CHECK);
    wait_for_saved(&flow.app, |g| g.done == 2).await;
}

/// The Recipe screen given the link of the game the tracker is in keeps the connection.
#[tokio::test(start_paused = true)]
async fn playing_a_recipe_by_the_link_of_the_connected_game_keeps_the_connection() {
    for (name, link) in [("full", ROOM_PAGE), ("short", "archipelago.gg/room/abc")] {
        let dir = temp_dir(&format!("recipe-link-{name}"));
        let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers(), answers()]);
        find_recipe(&flow.app, &dir).await;
        flow.app.recipe_install("fake".into()).await.unwrap();
        room_up(&flow, EMERALD_ROOM, 38281);
        join_by_hand(&flow.app, ADDRESS).await;
        flow.app
            .recipe_play("fake".into(), link.into(), "Bridge".into(), String::new())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(flow.connector.urls().len(), 1, "{link}");
    }
}

/// The live run's link now leads to another port: continuing it follows the link and asks nothing.
#[tokio::test(start_paused = true)]
async fn continuing_the_live_run_on_a_new_port_asks_nothing() {
    let dir = temp_dir("live-new-port");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers(), answers()]);
    room_up(&flow, EMERALD_ROOM, 38281);
    let id = flow
        .app
        .game_join(ROOM_PAGE.into(), "Bridge".into(), "Pokemon Emerald".into(), None)
        .await
        .unwrap()
        .id;
    wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(live_runs(&flow.app).await, vec![id.clone()]);
    room_up(&flow, EMERALD_ROOM, 38999);
    flow.app.game_start(id.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| !v.running || v.ask.is_some()).await;
    assert!(leave_asks(&flow.sink).is_empty());
    assert_eq!(flow.app.session().await.room, ELSEWHERE);
    assert_eq!(live_runs(&flow.app).await, vec![id]);
}

/// From a link, the tracker joins the address it leads to, and the link is what is remembered.
#[tokio::test(start_paused = true)]
async fn playing_a_recipe_by_link_remembers_the_link() {
    let dir = temp_dir("recipe-link-idle");
    let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers()]);
    find_recipe(&flow.app, &dir).await;
    flow.app.recipe_install("fake".into()).await.unwrap();
    room_up(&flow, EMERALD_ROOM, 38281);
    flow.app
        .recipe_play("fake".into(), ROOM_PAGE.into(), "Bridge".into(), String::new())
        .await
        .unwrap();
    wait_for_store(&flow.app, |s| s.room == ADDRESS && s.status == ConnectionStatus::Connected).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(flow.app.recent_rooms().await[0].target, ROOM_PAGE);
}

/// A recipe that joins a new game starts the tracker's filter over; one that finds the tracker
/// already in its game leaves the filter alone.
#[tokio::test(start_paused = true)]
async fn playing_a_recipe_starts_the_filter_over_only_for_a_new_join() {
    for (name, connected_to, kept) in [("same", ADDRESS, true), ("new", ELSEWHERE, false)] {
        let dir = temp_dir(&format!("recipe-filter-{name}"));
        let flow = flow_app_with(&dir, Host::works(), Vec::new(), vec![answers(), answers()]);
        find_recipe(&flow.app, &dir).await;
        flow.app.recipe_install("fake".into()).await.unwrap();
        join_by_hand(&flow.app, connected_to).await;
        flow.app.set_tracker_filter(TrackerFilter::All).await;
        flow.app
            .recipe_play("fake".into(), ADDRESS.into(), "Bridge".into(), String::new())
            .await
            .unwrap();
        wait_for_store(&flow.app, |s| s.room == ADDRESS && s.status == ConnectionStatus::Connected).await;
        assert_eq!(*lock(&flow.app.inner.filter), kept.then_some(TrackerFilter::All), "{name}");
    }
}

const CHAT_FRAME: &str = r#"[{"cmd":"PrintJSON","type":"Chat","team":0,"slot":2,"message":"hi","data":[{"text":"Mara: hi"}]}]"#;
const ITEM_FRAME: &str = r#"[{"cmd":"PrintJSON","type":"ItemSend","receiving":1,"item":{"item":5,"location":10,"player":2,"flags":1},"data":[{"type":"player_id","text":"2"},{"text":" sent "}]}]"#;

/// A ROM flow: the RetroArch and core it needs are there, and the good ROM is in the data folder.
fn rom_flow(dir: &Path, transports: Vec<Arc<FakeTransport>>) -> Flow {
    let core = dir.join("home/.config/retroarch/cores/mgba_libretro.so");
    let info = dir.join("home/.config/retroarch/cores/mgba_libretro.info");
    fs::write(dir.join("emerald.good.gba"), "rom").unwrap();
    flow_app_with(dir, Host::works(), vec![PathBuf::from(RETROARCH), core, info], transports)
}

/// Sets up a new ROM run named `name` and waits until it is ready to launch.
async fn rom_run_ready(flow: &Flow, dir: &Path, name: &str) -> String {
    let app = &flow.app;
    let id = app
        .game_new("Pokemon Emerald".into(), None, name.into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    wait_for_start(app, |v| !v.running).await;
    app.play_choose_retroarch(RETROARCH.into()).await;
    app.play_choose_rom(dir.join("emerald.good.gba").to_string_lossy().into_owned()).await;
    app.game_start(id.clone()).await.unwrap();
    wait_for_start(app, |v| v.ready).await;
    id
}

/// Ends the RetroArch the run opened, as when the player quits it.
fn close_retroarch(flow: &Flow) {
    let configs = flow.launcher.scripted.configs();
    let index = configs
        .iter()
        .rposition(|c| c.arguments.iter().any(|a| a == "--appendconfig"))
        .expect("RetroArch was launched");
    flow.launcher.scripted.channels()[index].finish();
}

/// The saved run `id` as the screens list it.
async fn run_of(app: &App, id: &str) -> crate::api::SavedGame {
    app.games().await.into_iter().find(|g| g.id == id).unwrap()
}

/// A PC game set up and ready to launch, named `name` in its room.
async fn pc_run_ready(flow: &Flow, name: &str) -> String {
    let saved = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), name.into(), Map::new(), None)
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.ready).await;
    saved.id
}

/// Ends the first PC game still open.
fn end_game(flow: &Flow) {
    let end = lock(&flow.ends).remove(0);
    let _ = end.send(());
}

#[tokio::test(start_paused = true)]
async fn a_rom_run_is_running_from_launch_until_retro_arch_closes() {
    let dir = temp_dir("running-rom");
    let flow = rom_flow(&dir, vec![answers(), answers(), answers()]);
    let id = rom_run_ready(&flow, &dir, "Bridge").await;
    assert!(!run_of(&flow.app, &id).await.running);

    launch_when_ready(&flow.app, &id).await;
    assert!(run_of(&flow.app, &id).await.running);

    close_retroarch(&flow);
    wait_for_saved(&flow.app, |g| !g.running).await;
}

/// Run A's RetroArch stays open while run B is set up and launched: A is running, then B is.
#[tokio::test(start_paused = true)]
async fn a_rom_run_keeps_running_while_another_rom_run_is_set_up() {
    let dir = temp_dir("running-two-roms");
    let flow = rom_flow(&dir, vec![answers(), answers(), answers()]);
    let app = &flow.app;
    let a = rom_run_ready(&flow, &dir, "Bridge").await;
    launch_when_ready(app, &a).await;

    let b = app
        .game_new("Pokemon Emerald".into(), None, "Mara".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    wait_for_start(app, asks_to_leave).await;
    app.game_answer(true).await;
    wait_for_start(app, |v| v.ready).await;
    assert!(run_of(app, &a).await.running);
    assert!(!run_of(app, &b).await.running);

    app.game_launch(b.clone()).await.unwrap();
    wait_for_start(app, asks_to_leave).await;
    app.game_answer(true).await;
    wait_for_start(app, |v| v.done).await;
    assert!(run_of(app, &b).await.running);
    assert!(!run_of(app, &a).await.running);
}

#[tokio::test(start_paused = true)]
async fn a_pc_run_is_running_from_launch_until_its_game_ends() {
    let dir = temp_dir("running-pc");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = pc_run_ready(&flow, "Bridge").await;
    assert!(!run_of(&flow.app, &id).await.running);

    launch_when_ready(&flow.app, &id).await;
    assert!(run_of(&flow.app, &id).await.running);

    end_game(&flow);
    wait_for_saved(&flow.app, |g| !g.running).await;
}

/// A PC run whose game is still open is not running once the tracker disconnects.
#[tokio::test(start_paused = true)]
async fn a_pc_run_is_not_running_after_its_tracker_disconnects() {
    let dir = temp_dir("running-pc-disconnect");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = pc_run_ready(&flow, "Bridge").await;
    launch_when_ready(&flow.app, &id).await;
    assert!(run_of(&flow.app, &id).await.running);

    flow.app.disconnect().await;
    assert!(!run_of(&flow.app, &id).await.running);
}

/// While the first run of a recipe is open and live, a second run of the same recipe is not running.
#[tokio::test(start_paused = true)]
async fn another_run_of_a_pc_recipe_is_not_running_while_the_first_is_open() {
    let dir = temp_dir("running-pc-other");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let first = pc_run_ready(&flow, "Bridge").await;
    launch_when_ready(&flow.app, &first).await;
    assert!(run_of(&flow.app, &first).await.running);

    let second = new_friends_game(&flow.app).await;
    assert_ne!(first, second);
    assert!(run_of(&flow.app, &first).await.running);
    assert!(!run_of(&flow.app, &second).await.running);
}

/// A ROM run whose game is open is not launched again: the start view stays as it was.
#[tokio::test(start_paused = true)]
async fn a_rom_run_whose_game_is_open_is_not_launched_again() {
    let dir = temp_dir("launch-open-rom");
    let flow = rom_flow(&dir, vec![answers(), answers(), answers()]);
    let id = rom_run_ready(&flow, &dir, "Bridge").await;
    launch_when_ready(&flow.app, &id).await;

    flow.app.game_start(id.clone()).await.unwrap();
    let ready = wait_for_start(&flow.app, |v| v.ready).await;
    let events = lock(&flow.sink.0).len();
    let launches = flow.launcher.scripted.launches();
    let error = flow.app.game_launch(id.clone()).await.unwrap_err();
    assert_eq!(error, "The game is already running.");
    assert_eq!(flow.app.game_start_view().await, Some(ready));
    assert!(lock(&flow.sink.0)[events..].iter().all(|e| !matches!(e, Event::Start(_))));
    assert_eq!(flow.launcher.scripted.launches(), launches, "nothing new is launched");
    let index = flow.launcher.scripted.configs().iter().rposition(|c| c.arguments.iter().any(|a| a == "--appendconfig")).unwrap();
    assert!(!flow.launcher.scripted.channels()[index].is_stopped(), "RetroArch is not asked to quit");
}

/// A PC run whose game is open: its launch fails in words and no second game starts.
#[tokio::test(start_paused = true)]
async fn a_pc_run_whose_game_is_open_is_not_launched_again() {
    let dir = temp_dir("launch-open-pc");
    let flow = flow_app(&dir, Host::works(), Vec::new());
    find_recipe(&flow.app, &dir).await;
    let id = pc_run_ready(&flow, "Bridge").await;
    launch_when_ready(&flow.app, &id).await;

    flow.app.game_start(id.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| v.ready).await;
    flow.app.game_launch(id.clone()).await.unwrap();
    let view = wait_for_start(&flow.app, |v| !v.running).await;
    assert_eq!(
        step_of(&view, StartStep::Launch).state,
        StepState::Failed { message: "The game is running. Close it first.".into() }
    );
    assert_eq!(*lock(&flow.spawns), 1);

    end_game(&flow);
    wait_for_saved(&flow.app, |g| !g.running).await;
    launch_when_ready(&flow.app, &id).await;
    assert_eq!(*lock(&flow.spawns), 2);
}

/// A ROM launch that fails can be tried again with Launch game.
#[tokio::test(start_paused = true)]
async fn a_failed_rom_launch_can_be_retried() {
    let dir = temp_dir("launch-retry-rom");
    let flow = rom_flow(&dir, vec![answers(), answers(), answers()]);
    let id = rom_run_ready(&flow, &dir, "Bridge").await;
    flow.launcher.scripted.fail_on(flow.launcher.scripted.launches());
    flow.app.game_launch(id.clone()).await.unwrap();
    let failed = wait_for_start(&flow.app, |v| !v.running).await;
    assert!(matches!(step_of(&failed, StartStep::Launch).state, StepState::Failed { .. }));
    assert!(!run_of(&flow.app, &id).await.running);
    // A failed launch leaves the launch count where it was, so the same launch would fail again:
    // an index no launch reaches clears the failure.
    flow.launcher.scripted.fail_on(usize::MAX);

    launch_when_ready(&flow.app, &id).await;
    assert!(run_of(&flow.app, &id).await.running);
}

/// The live run started again after its game closed: the same connection, the same session.
#[tokio::test(start_paused = true)]
async fn restarting_the_live_rom_run_keeps_its_connection_and_session() {
    let dir = temp_dir("live-restart-rom");
    let tracker = answers();
    let flow = rom_flow(&dir, vec![tracker.clone(), answers(), answers()]);
    let id = rom_run_ready(&flow, &dir, "Bridge").await;
    launch_when_ready(&flow.app, &id).await;
    tracker.push(CHAT_FRAME);
    tracker.push(ITEM_FRAME);
    tokio::time::sleep(Duration::from_millis(50)).await;
    close_retroarch(&flow);
    wait_for_saved(&flow.app, |g| !g.running).await;
    assert_restart_keeps_connection(&flow, &id).await;
}

/// The live PC run started again after its game closed: the same connection, the same session.
#[tokio::test(start_paused = true)]
async fn restarting_the_live_pc_run_keeps_its_connection_and_session() {
    let dir = temp_dir("live-restart-pc");
    let tracker = answers();
    let (flow, id) = live_hosted_run(&dir, vec![tracker.clone(), answers()]).await;
    tracker.push(CHAT_FRAME);
    tracker.push(ITEM_FRAME);
    tokio::time::sleep(Duration::from_millis(50)).await;
    end_game(&flow);
    wait_for_saved(&flow.app, |g| !g.running).await;
    assert_restart_keeps_connection(&flow, &id).await;
}

/// Starts the live run `id` again and launches it, then checks the tracker never left the room.
async fn assert_restart_keeps_connection(flow: &Flow, id: &str) {
    let app = &flow.app;
    let before = app.session().await;
    assert!(!before.chat.is_empty() && !before.activity.is_empty(), "the session has chat and items to compare");
    let urls = flow.connector.urls().len();
    let events = lock(&flow.sink.0).len();
    app.game_start(id.to_string()).await.unwrap();
    wait_for_start(app, |v| v.ready).await;
    app.game_launch(id.to_string()).await.unwrap();
    wait_for_start(app, |v| v.done).await;

    assert_eq!(flow.connector.urls().len(), urls, "the tracker does not join again");
    let statuses: Vec<ConnectionStatus> = lock(&flow.sink.0)[events..]
        .iter()
        .filter_map(|e| match e {
            Event::Session(view) => Some(view.status.clone()),
            _ => None,
        })
        .collect();
    assert!(statuses.iter().all(|s| *s == ConnectionStatus::Connected), "{statuses:?}");
    let after = app.session().await;
    assert_eq!((after.activity, after.chat), (before.activity, before.chat));
    assert_eq!(live_runs(app).await, vec![id.to_string()]);
}

/// Starting the live run while its tracker reconnects keeps the run live, with no question.
#[tokio::test(start_paused = true)]
async fn restarting_the_live_run_while_the_tracker_reconnects_keeps_it_live() {
    let dir = temp_dir("live-start-reconnecting");
    let tracker = answers();
    let (flow, id) = live_hosted_run(&dir, vec![tracker.clone(), answers(), answers()]).await;
    tracker.close();
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Reconnecting).await;
    flow.app.game_start(id.clone()).await.unwrap();
    wait_for_start(&flow.app, |v| v.ready || v.ask.is_some()).await;
    assert!(leave_asks(&flow.sink).is_empty());
    assert_eq!(live_runs(&flow.app).await, vec![id.clone()]);
    wait_for_store(&flow.app, |s| s.status == ConnectionStatus::Connected).await;
    assert_eq!(live_runs(&flow.app).await, vec![id]);
}

/// Another run at the same address and player learns its own multiworld: it is the live one,
/// and the run that was live before is not.
#[tokio::test(start_paused = true)]
async fn another_run_at_the_same_address_learns_its_own_multiworld() {
    let dir = temp_dir("live-other-run-seed");
    let info = HANDSHAKE[0].replace("\"seed_name\":\"S\"", "\"seed_name\":\"T\"");
    let other = FakeTransport::new(&[&info, HANDSHAKE[1], HANDSHAKE[2]], false);
    let (flow, first) = live_hosted_run(&dir, vec![answers(), other, answers()]).await;
    let second = flow
        .app
        .game_new("Fake Game".into(), Some("fake".into()), "Bridge".into(), Map::new(), None)
        .await
        .unwrap()
        .id;
    wait_for_start(&flow.app, asks_to_leave).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.ready).await;
    wait_for_store(&flow.app, |s| s.seed_name == "T" && s.status == ConnectionStatus::Connected).await;
    assert_eq!(live_runs(&flow.app).await, vec![second.clone()]);
    assert!(!run_of(&flow.app, &first).await.live);
}
