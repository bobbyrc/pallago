// flows: the games pallago remembers and the start that runs them, end to end against fake
// processes, a fake game folder and the fake installer. Included into app.rs's tests.

use crate::api::{
    HostPhase, HostRoute, StartAsk, StartFix, StartStep, StartStepView, StartView, StepState,
};
use crate::games;
use crate::recipe_setup::LaunchSpec;
use crate::recipe_setup::tests::{FakeInstaller, mod_zip, recipe_text, tool_zip};
use crate::seams::{HelperChannel, HelperConfig, Launched, Launcher};
use std::io::{self, Cursor};

/// What host.py's generate and serve answer in a test.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Works,
    Fails,
    /// Never answers: the run waits until it is cancelled.
    Silent,
}

#[derive(Clone, Copy)]
struct Host {
    generate: Answer,
    serve: Answer,
    /// The port the room reports it serves on.
    port: u16,
    /// The game's own launch fails.
    spawn_fails: bool,
}

impl Host {
    fn works() -> Host {
        Host {
            generate: Answer::Works,
            serve: Answer::Works,
            port: 38281,
            spawn_fails: false,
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

fn game_zip() -> Vec<u8> {
    let entries: [(&str, &[u8]); 2] = [
        ("AP_4711.archipelago", b"config"),
        ("AP_4711_P1_Bridge.apemerald", b"patch"),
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
                    fs::write(&zip, game_zip())?;
                    let line = json!({"event": "generated", "path": zip}).to_string();
                    Ok(answer_with(&[line]))
                }
                Answer::Fails => Ok(answer_with(&[
                    json!({"event": "error", "message": "The shuffle broke."}).to_string(),
                ])),
                Answer::Silent => Ok(open_channel(&[])),
            },
            "serve" => Ok(match self.host.serve {
                Answer::Works => {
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
            _ => self.scripted.launch(config),
        }
    }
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
}

fn flow_app(dir: &Path, host: Host, present: Vec<PathBuf>) -> Flow {
    let home = dir.join("home");
    let mut parts = Parts::new(&home);
    parts.present = present;
    parts.catalog = Some(flows_catalog());
    parts.connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
    for (name, bytes) in [("tool", tool_zip()), ("mod", mod_zip())] {
        let url = format!("https://github.com/o/r/releases/download/1/{name}.zip");
        parts.fetch.answer(&url, 200, bytes);
    }
    parts.recipes = vec![recipe_text(|v| {
        v["connect"] = json!({"how": "manual", "note": "Type them in."});
    })];
    parts.recipe_runner = Arc::new(FakeInstaller::new(false));
    parts.recipe_spawn = Arc::new(move |_: &LaunchSpec| {
        if host.spawn_fails {
            return Err(io::Error::other("boom"));
        }
        Ok(Box::pin(std::future::pending::<()>()) as BoxFuture<'static, ()>)
    });
    let launcher = Arc::new(HostLauncher {
        scripted: scripted_launcher(),
        calls: Mutex::new(Vec::new()),
        host,
    });
    let connector = parts.connector.clone();
    let sink = Recorder::new();
    let mut deps = parts.deps();
    deps.launcher = launcher.clone();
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
    panic!("the start never reached the expected state");
}

fn step_of(view: &StartView, which: StartStep) -> &StartStepView {
    view.steps.iter().find(|s| s.step == which).unwrap()
}

fn states(view: &StartView) -> Vec<StepState> {
    view.steps.iter().map(|s| s.state.clone()).collect()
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
            Map::new(),
        )
        .await
        .unwrap();
    assert!(saved.starting);

    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    let view = wait_for_start(&flow.app, |v| v.done).await;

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
        .game_new("Pokemon Emerald".into(), None, "Bridge".into(), Map::new())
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
    let view = wait_for_start(app, |v| v.done).await;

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
            Map::new(),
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
            Map::new(),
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
            Map::new(),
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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;

    let view = wait_for_start(&flow.app, |v| !v.running).await;
    let launch = step_of(&view, StartStep::Launch);
    assert!(
        matches!(&launch.state, StepState::Failed { message } if message.contains("couldn't start")),
        "{:?}",
        launch.state
    );
    assert_eq!(launch.fix, Some(StartFix::Retry));
    assert_eq!(
        states(&view)[..3],
        [StepState::Done, StepState::Done, StepState::Done]
    );
    assert!(!view.done);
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
            Map::new(),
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
            Map::new(),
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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.done).await;
    flow.app.shutdown();

    let second = flow_app(&dir, Host::works(), Vec::new());
    let listed = second.app.games().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, saved.id);
    second.app.game_start(saved.id.clone()).await.unwrap();
    let view = wait_for_start(&second.app, |v| v.done).await;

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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, is_allow).await;
    flow.app.game_answer(true).await;
    wait_for_start(&flow.app, |v| v.done).await;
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
    let view = wait_for_start(&second.app, |v| v.done).await;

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
            Map::new(),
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
    let view = wait_for_start(&flow.app, |v| v.done).await;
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
            Map::new(),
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
    let view = wait_for_start(&flow.app, |v| v.done).await;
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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| v.done).await;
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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| v.done).await;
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
            Map::new(),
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
            Map::new(),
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
            created_ms: 1,
            played_ms: None,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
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
            Map::new(),
        )
        .await
        .unwrap();
    wait_for_start(&flow.app, |v| v.done).await;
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
            Map::new(),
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
            Map::new(),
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
            Map::new(),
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

/// Every cause a failed step shows is in plain words; Archipelago's own wording (from the
/// helper's problems, a join or a launch) never reaches the step.
#[test]
fn a_failed_step_names_its_cause_in_plain_words() {
    let banned = |text: &str| {
        let lower = text.to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        words.windows(2).any(|w| w[0] == "player" && w[1].starts_with("file"))
            || words.iter().any(|w| {
                [
                    "yaml", "room", "rooms", "slot", "slots", "seed", "seeds", "patch",
                    "patches", "host", "hosts", "hosting",
                ]
                .contains(w)
            })
    };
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
    ] {
        assert!(!banned(own), "{own}");
    }
}
