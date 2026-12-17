// recipes: the app's recipe commands, end to end against a fake game folder in a temp dir,
// the fake installer and a fake game start.

use crate::api::{RecipeRowKind, RecipeStatus};
use crate::recipe_setup::LaunchSpec;
use crate::recipe_setup::tests::{FakeInstaller, mod_zip, recipe_text, tool_zip};

struct Game {
    started: Arc<Mutex<Vec<LaunchSpec>>>,
    /// Dropping one ends that game.
    running: Arc<Mutex<Vec<tokio::sync::oneshot::Sender<()>>>>,
}

/// An app with the test recipe, a catalog whose Fake Game world is `world`, and the fakes.
fn recipe_app(dir: &Path, world: &str, installer: &Arc<FakeInstaller>) -> (App, Arc<Recorder>, Game) {
    let mut parts = Parts::new(dir);
    let reply = json!({"version": "0.6.9", "games": ["Fake Game"], "installed": [],
        "world_versions": {"Fake Game": world}, "descriptions": {"Fake Game": "A fake game."}});
    parts.catalog = Some(Arc::new(move |_, _| {
        let reply = reply.to_string().into_bytes();
        Box::pin(async move { Ok(reply) })
    }));
    for (name, bytes) in [("tool", tool_zip()), ("mod", mod_zip())] {
        let url = format!("https://github.com/o/r/releases/download/1/{name}.zip");
        parts.fetch.answer(&url, 200, bytes);
    }
    parts.recipes = vec![recipe_text(|_| {})];
    parts.recipe_runner = installer.clone();
    let game = Game {
        started: Arc::new(Mutex::new(Vec::new())),
        running: Arc::new(Mutex::new(Vec::new())),
    };
    let (started, running) = (game.started.clone(), game.running.clone());
    parts.recipe_spawn = Arc::new(move |spec: &LaunchSpec| {
        lock(&started).push(spec.clone());
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        lock(&running).push(end);
        Ok(Box::pin(async move {
            let _ = ended.await;
        }) as BoxFuture<'static, ()>)
    });
    let sink = Recorder::new();
    let app = new_app(&dir.join("data"), Some(make_helper(dir)), &sink, &parts);
    (app, sink, game)
}

fn fake_game(dir: &Path) -> PathBuf {
    let game = dir.join("Fake Game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("Game.dll"), "game").unwrap();
    fs::write(game.join("Game.deps.json"), "{\"deps\": 1}").unwrap();
    fs::write(game.join("Launcher"), "#!original launcher").unwrap();
    game
}

fn rows(view: &RecipeView) -> Vec<(RecipeRowKind, bool)> {
    view.rows.iter().map(|r| (r.kind, r.done)).collect()
}

#[tokio::test]
async fn a_recipe_game_is_found_set_up_played_and_removed() {
    let dir = temp_dir("app-recipe");
    let game = fake_game(&dir);
    let before = crate::recipe_setup::fingerprint(&game);
    let installer = Arc::new(FakeInstaller::new(false));
    let (app, sink, started) = recipe_app(&dir, "7.4.25", &installer);

    // Not on Steam: the player chooses its folder, and a folder without the game is refused.
    let list = app.recipes().await;
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].game.as_str(), &list[0].status), ("Fake Game", &RecipeStatus::NotFound));
    // game-info: the title and description come from the catalog (no override for this game).
    assert_eq!((list[0].title.as_str(), list[0].description.as_str()), ("Fake Game", "A fake game."));
    let error = app
        .recipe_choose_folder("fake".into(), dir.to_string_lossy().into())
        .await
        .unwrap_err();
    assert!(error.contains("doesn't hold Fake Game"), "{error}");
    let view = app
        .recipe_choose_folder("fake".into(), game.to_string_lossy().into())
        .await
        .unwrap();
    assert_eq!(view.status, RecipeStatus::Found);
    assert_eq!(
        rows(&view),
        [
            (RecipeRowKind::Folder, true),
            (RecipeRowKind::Loader, false),
            (RecipeRowKind::Mod, false)
        ]
    );
    assert!(!view.set_up);

    // The plan downloads and checks, and names the program; nothing is written yet.
    let plan = app.recipe_prepare("fake".into()).await.unwrap();
    assert_eq!(plan.runs.len(), 1);
    assert_eq!(plan.runs[0].program, "setup");
    assert!(plan.add.contains(&"Mods/Archi/manifest.json".to_string()));
    assert!(plan.notes.is_empty());
    assert_eq!(crate::recipe_setup::fingerprint(&game), before);
    assert!(installer.calls().is_empty());

    let view = app.recipe_install("fake".into()).await.unwrap();
    assert_eq!(view.status, RecipeStatus::Ready, "{:?}", view.error);
    assert!(rows(&view).iter().all(|(_, done)| *done));
    assert!(view.set_up);
    assert_eq!(app.recipes().await[0].status, RecipeStatus::Ready);

    // Play needs a room; it writes the room file, starts the game and follows the slot.
    let error = app
        .recipe_play("fake".into(), " ".into(), "Me".into(), String::new())
        .await
        .unwrap_err();
    assert!(error.contains("address"), "{error}");
    let view = app
        .recipe_play("fake".into(), "localhost:38281".into(), "Me".into(), String::new())
        .await
        .unwrap();
    assert!(view.running);
    let spec = lock(&started.started)[0].clone();
    assert_eq!(spec.program, game.join("Loader"));
    assert_eq!(spec.args, ["--name", "Me"]);
    assert_eq!(
        fs::read_to_string(game.join("Mods/Archi/room.txt")).unwrap(),
        "localhost:38281 Me"
    );
    assert!(
        app.recipe_play("fake".into(), "localhost:38281".into(), "Me".into(), String::new())
            .await
            .is_err(),
        "one game at a time"
    );
    lock(&started.running).clear();
    for _ in 0..50 {
        if !app.recipe_open("fake".into()).await.unwrap().running {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(!app.recipe_open("fake".into()).await.unwrap().running);
    assert!(lock(&sink.0).iter().any(|e| matches!(e, Event::Recipe(v) if v.running)));

    // Remove undoes Pallago's files, runs the uninstaller and reports what it left.
    let removal = app.recipe_remove("fake".into()).await.unwrap();
    assert!(removal.removed.contains(&"Mods/Archi/manifest.json".to_string()));
    assert_eq!(removal.problem, None);
    let left: Vec<&str> = removal.left.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(left[0], "Mods/");
    assert!(!removal.matches);
    assert_eq!(installer.calls().last().unwrap().args[0], "--uninstall");
    let view = app.recipe_open("fake".into()).await.unwrap();
    assert_eq!(view.status, RecipeStatus::Found);
    assert!(!view.set_up);
    assert_eq!(view.leftovers, left, "the offer to delete them stands");

    // The offer outlives the app.
    drop(app);
    let (app, _sink, _game) = recipe_app(&dir, "7.4.25", &installer);
    let view = app.recipe_open("fake".into()).await.unwrap();
    assert_eq!(view.leftovers, left);
    let deleted = app.recipe_delete_leftovers("fake".into()).await.unwrap();
    assert!(deleted.matches);
    assert_eq!((deleted.left, deleted.problem), (vec![], None));
    assert_eq!(crate::recipe_setup::fingerprint(&game), before);
    let view = app.recipe_open("fake".into()).await.unwrap();
    assert!(view.leftovers.is_empty());
    assert!(app.recipe_delete_leftovers("fake".into()).await.is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn keeping_the_leftovers_forgets_the_offer() {
    let dir = temp_dir("app-recipe-keep");
    let game = fake_game(&dir);
    let installer = Arc::new(FakeInstaller::new(false));
    let (app, _sink, _game) = recipe_app(&dir, "7.4.25", &installer);
    app.recipe_choose_folder("fake".into(), game.to_string_lossy().into())
        .await
        .unwrap();
    app.recipe_install("fake".into()).await.unwrap();
    app.recipe_remove("fake".into()).await.unwrap();
    let left = crate::recipe_setup::fingerprint(&game);
    let view = app.recipe_keep_leftovers("fake".into()).await.unwrap();
    assert!(view.leftovers.is_empty());
    assert_eq!(view.busy, None);
    assert_eq!(crate::recipe_setup::fingerprint(&game), left);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn play_fills_in_the_room_joined_or_hosted_for_the_game() {
    use crate::api::{HostPhase, HostPlayer, HostView, HostedGame, RecentRoom};
    use crate::app::recipes::suggest_room;
    let player = |name: &str, game: &str| HostPlayer {
        id: name.into(),
        file: String::new(),
        name: name.into(),
        game: game.into(),
    };
    let hosted = |on_this_computer: bool| HostView {
        players: vec![player("Ash", "Pokemon Emerald"), player("Farmer", "Fake Game")],
        problems: vec![],
        phase: HostPhase::Hosted {
            game: HostedGame {
                link: String::new(),
                address: "192.168.1.5:38281".into(),
                join_address: if on_this_computer {
                    "127.0.0.1:38281".into()
                } else {
                    "archipelago.gg:51234".into()
                },
                password: Some("pw".into()),
                on_this_computer,
            },
        },
        busy: false,
    };
    let idle = HostView {
        players: vec![player("Farmer", "Fake Game")],
        problems: vec![],
        phase: HostPhase::Collecting,
        busy: false,
    };
    let recent = [RecentRoom {
        target: "old.example:1".into(),
        name: "Old".into(),
        game: "Fake Game".into(),
    }];
    let room = |a: &str, s: &str, p: &str| (a.to_string(), s.to_string(), p.to_string());
    assert_eq!(
        suggest_room("Fake Game", None, &hosted(true), &recent),
        room("localhost:38281", "Farmer", "pw")
    );
    assert_eq!(
        suggest_room("Fake Game", None, &hosted(false), &[]),
        room("archipelago.gg:51234", "Farmer", "pw")
    );
    let joined = Some(("Fake Game".into(), "x.example:2".into(), "Me".into(), "s3".into()));
    assert_eq!(
        suggest_room("Fake Game", joined, &hosted(true), &recent),
        room("x.example:2", "Me", "s3")
    );
    let other = Some(("Pokemon Emerald".into(), "x.example:2".into(), "Me".into(), String::new()));
    assert_eq!(
        suggest_room("Fake Game", other, &idle, &recent),
        room("old.example:1", "Old", "")
    );
    assert_eq!(suggest_room("Other", None, &hosted(true), &[]), room("", "", ""));
}

#[tokio::test]
async fn a_recipe_for_another_world_version_is_not_offered() {
    let dir = temp_dir("app-recipe-mismatch");
    let game = fake_game(&dir);
    let installer = Arc::new(FakeInstaller::new(false));
    let (app, _sink, _game) = recipe_app(&dir, "8.0.1", &installer);
    let view = app
        .recipe_choose_folder("fake".into(), game.to_string_lossy().into())
        .await
        .unwrap();
    let RecipeStatus::Mismatch { message } = &view.status else {
        panic!("{:?}", view.status)
    };
    assert!(message.contains("7.*") && message.contains("8.0.1"), "{message}");
    assert!(view.rows.is_empty());
    let error = app.recipe_prepare("fake".into()).await.unwrap_err();
    assert_eq!(&error, message);
    assert!(app.recipe_install("fake".into()).await.is_err());
    assert!(installer.calls().is_empty());
    assert!(app.recipe_open("nope".into()).await.is_err());
    fs::remove_dir_all(&dir).unwrap();
}

// runfix-setup:
#[tokio::test]
async fn setting_up_and_removing_send_their_stages() {
    let dir = temp_dir("app-recipe-progress");
    let game = fake_game(&dir);
    let installer = Arc::new(FakeInstaller::new(false));
    let (app, sink, _started) = recipe_app(&dir, "7.4.25", &installer);
    app.recipe_choose_folder("fake".into(), game.to_string_lossy().into())
        .await
        .unwrap();
    app.recipe_prepare("fake".into()).await.unwrap();
    let view = app.recipe_install("fake".into()).await.unwrap();
    assert!(!view.joined, "pallago isn't in a Fake Game game");
    assert_eq!(view.progress, None, "nothing is running now");
    let stages = |sink: &Recorder| -> Vec<(String, u64, u64)> {
        lock(&sink.0)
            .iter()
            .filter_map(|e| match e {
                Event::RecipeProgress { id, progress } if id == "fake" => {
                    Some((progress.stage.clone(), progress.done, progress.total))
                }
                _ => None,
            })
            .collect()
    };
    let sent = stages(&sink);
    assert!(sent.iter().any(|(s, _, total)| s.starts_with("Downloading") && *total > 0), "{sent:?}");
    assert!(sent.iter().any(|(s, _, total)| s == "Running the installer" && *total == 0));
    // Only when the stage or its whole percent changes.
    assert!(sent.windows(2).all(|w| w[0] != w[1]), "{sent:?}");
    lock(&sink.0).clear();
    app.recipe_remove("fake".into()).await.unwrap();
    assert!(stages(&sink).iter().any(|(s, _, _)| s == "Running the uninstaller"));
    fs::remove_dir_all(&dir).unwrap();
}
