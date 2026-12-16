use super::*;
use crate::recipe::{parse, tests::SHA};
use crate::seams::{FetchError, Os};
use crate::testing::{FakeFetch, temp_dir};
use std::sync::Mutex;
use zip::write::SimpleFileOptions;

// runfix-setup: most tests don't watch progress; these keep their calls as they were.
async fn install(
    recipe: &Recipe,
    hash: &str,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
) -> Result<Removal, String> {
    super::install(recipe, hash, folders, downloads, runner, &|_| {}).await
}

async fn remove(
    recipe: &Recipe,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
) -> Removal {
    super::remove(recipe, folders, downloads, runner, &|_| {}).await
}

async fn fetch_downloads(
    fetch: &dyn Fetch,
    recipe: &Recipe,
    names: &BTreeSet<String>,
    cache: &Path,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    super::fetch_downloads(fetch, recipe, names, cache, &|_| {}).await
}

/// A zip of (name, bytes, unix mode).
fn zip_of(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, bytes, mode) in entries {
        let options = SimpleFileOptions::default().unix_permissions(*mode);
        out.start_file(*name, options).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

const MANIFEST: &[u8] = b"\xef\xbb\xbf{ \"Name\": \"Archi\", \"Version\": \"7.4.28\" }";

pub(crate) fn tool_zip() -> Vec<u8> {
    let inner = zip_of(&[
        ("setup", b"#!fake installer", 0o755),
        ("lib.dll", b"lib", 0o644),
    ]);
    zip_of(&[
        ("Tool 1.0/internal/install.dat", &inner, 0o644),
        ("Tool 1.0/readme.txt", b"hi", 0o644),
    ])
}

pub(crate) fn mod_zip() -> Vec<u8> {
    zip_of(&[
        ("Archi/manifest.json", MANIFEST, 0o644),
        ("Archi/Archi.dll", b"mod code", 0o644),
        ("Archi/assets/a.png", b"png", 0o644),
    ])
}

/// A recipe shaped like Stardew's, with a copy, two writes and a loader version check.
pub(crate) fn recipe_text(edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let d = |name: &str, bytes: &[u8]| {
        serde_json::json!({ "url": format!("https://github.com/o/r/releases/download/1/{name}.zip"),
            "size": bytes.len(), "sha256": sha256_hex(bytes) })
    };
    let mut v = serde_json::json!({
        "format": 1, "id": "fake", "game": "Fake Game", "world": "7.*",
        "find": { "marker": "Game.dll" },
        "loader": { "version_file": "game:Loader.dll", "minimum": "2.0" },
        "downloads": { "tool": d("tool", &tool_zip()), "mod": d("mod", &mod_zip()) },
        "steps": [
            { "do": "unpack", "part": "loader", "from": "tool", "inner": "Tool 1.0/internal/install.dat", "into": "data:tool" },
            { "do": "run", "part": "loader", "program": "data:tool/setup", "args": ["--install", "--game-path", "{game}"] },
            { "do": "unpack", "part": "mod", "from": "mod", "into": "game:Mods" },
            { "do": "copy", "part": "mod", "source": "game:Game.deps.json", "to": "game:Mods/Archi/deps.json" },
            { "do": "write", "part": "mod", "to": "game:Mods/Archi/config.json", "text": "{{\"data\": \"x\"}}" },
            { "do": "write", "part": "mod", "to": "game:Mods/Archi/room.txt", "text": "{address} {slot}" }
        ],
        "undo_run": { "program": "data:tool/setup", "args": ["--uninstall", "--game-path", "{game}"] },
        "protect": ["Launcher", "steam_appid.txt"],
        "launch": { "program": "game:Loader", "args": ["--name", "{slot}"] },
        "connect": { "how": "file" }
    });
    edit(&mut v);
    v.to_string()
}

fn recipe() -> (Recipe, String) {
    let text = recipe_text(|_| {});
    (
        parse(&text, Os::Linux).unwrap(),
        sha256_hex(text.as_bytes()),
    )
}

fn downloads() -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([
        ("tool".to_string(), tool_zip()),
        ("mod".to_string(), mod_zip()),
    ])
}

/// A fake game folder in a temp dir, with Pallago's folders beside it.
fn setup(name: &str) -> (PathBuf, Folders) {
    let home = temp_dir(name);
    let game = home.join("Fake Game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("Game.dll"), "game").unwrap();
    fs::write(game.join("Game.deps.json"), "{\"deps\": 1}").unwrap();
    fs::write(game.join("Launcher"), "#!original launcher").unwrap();
    fs::write(game.join("steam_appid.txt"), "480").unwrap();
    let folders = Folders {
        game,
        data: home.join("data/recipes/fake"),
        cache: home.join("data/cache/recipes"),
        logs: home.join("data/logs/recipes/fake"),
    };
    (home, folders)
}

/// The fake loader installer, behaving as SMAPI 4.5.2's did on the real macOS run: --install
/// replaces the launcher (keeping it as Launcher-original), rewrites steam_appid.txt, and adds
/// Loader, Loader.dll and Mods/ with its bundled mods; --uninstall puts the launcher back,
/// deletes steam_appid.txt and leaves Mods/ as it is, unless `tidy`. A failing --install has
/// already rewritten steam_appid.txt.
pub(crate) struct FakeInstaller {
    calls: Mutex<Vec<RunSpec>>,
    tidy: bool,
    /// A file --install creates that --uninstall leaves.
    leave: Option<&'static str>,
    exit: i32,
    /// --uninstall's exit code.
    undo_exit: i32,
}

impl FakeInstaller {
    pub(crate) fn new(tidy: bool) -> FakeInstaller {
        FakeInstaller {
            calls: Mutex::new(Vec::new()),
            tidy,
            leave: None,
            exit: 0,
            undo_exit: 0,
        }
    }

    pub(crate) fn calls(&self) -> Vec<RunSpec> {
        self.calls.lock().unwrap().clone()
    }
}

impl Runner for FakeInstaller {
    fn run(&self, spec: RunSpec) -> BoxFuture<'_, io::Result<RunResult>> {
        self.calls.lock().unwrap().push(spec.clone());
        let game = PathBuf::from(&spec.args[2]);
        if spec.args[0] == "--install" {
            fs::write(game.join("steam_appid.txt"), "413150").unwrap();
        }
        if spec.args[0] == "--install" && self.exit == 0 {
            fs::write(game.join("Loader"), "loader").unwrap();
            fs::write(game.join("Loader.dll"), product_version_dll("4.5.2+abc")).unwrap();
            for bundled in ["ConsoleCommands", "SaveBackup"] {
                fs::create_dir_all(game.join("Mods").join(bundled)).unwrap();
                fs::write(game.join("Mods").join(bundled).join("x.dll"), bundled).unwrap();
            }
            fs::rename(game.join("Launcher"), game.join("Launcher-original")).unwrap();
            fs::write(game.join("Launcher"), "#!loader script").unwrap();
            if let Some(leave) = self.leave {
                fs::write(game.join(leave), "the installer's").unwrap();
            }
        } else if spec.args[0] == "--uninstall" {
            let _ = fs::remove_file(game.join("Loader"));
            let _ = fs::remove_file(game.join("Loader.dll"));
            let _ = fs::rename(game.join("Launcher-original"), game.join("Launcher"));
            let _ = fs::remove_file(game.join("steam_appid.txt"));
            if self.tidy {
                for bundled in ["ConsoleCommands", "SaveBackup"] {
                    let _ = fs::remove_dir_all(game.join("Mods").join(bundled));
                }
                let _ = fs::remove_dir(game.join("Mods"));
            }
        }
        let code = if spec.args[0] == "--install" {
            self.exit
        } else {
            self.undo_exit
        };
        Box::pin(async move {
            Ok(RunResult {
                code: Some(code),
                timed_out: false,
                output: b"fake output".to_vec(),
            })
        })
    }
}

/// Bytes with a .NET-style version resource's ProductVersion string.
fn product_version_dll(version: &str) -> Vec<u8> {
    let mut bytes = b"MZ\x90\x00 some code ".to_vec();
    for part in ["ProductVersion\0", "\0", version, "\0"] {
        bytes.extend(part.encode_utf16().flat_map(u16::to_le_bytes));
    }
    bytes.extend_from_slice(b"more");
    bytes
}

#[tokio::test]
async fn preview_lists_pallagos_files_and_the_programs_that_will_run() {
    let (home, folders) = setup("recipe-preview");
    let (recipe, _) = recipe();
    fs::create_dir_all(folders.game.join("Mods/Archi")).unwrap();
    fs::remove_dir(folders.game.join("Mods/Archi")).unwrap();
    let preview = preview(&recipe, &folders, &downloads()).unwrap();
    assert_eq!(
        preview.add,
        [
            "Mods/Archi/manifest.json",
            "Mods/Archi/Archi.dll",
            "Mods/Archi/assets/a.png",
            "Mods/Archi/deps.json",
            "Mods/Archi/config.json",
            "Mods/Archi/room.txt"
        ]
    );
    assert!(preview.replace.is_empty());
    assert_eq!(preview.runs.len(), 1);
    assert_eq!(preview.runs[0].program, "setup");
    assert_eq!(
        preview.runs[0].release,
        "https://github.com/o/r/releases/download/1/tool.zip"
    );
    assert_eq!(
        preview.runs[0].args,
        ["--install", "--game-path", &folders.game.to_string_lossy()]
    );
    assert_eq!(preview.existing_loader, None);
    assert!(!folders.data.exists(), "a preview writes nothing");
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn install_then_remove_leaves_the_folder_byte_identical() {
    let (home, folders) = setup("recipe-round-trip");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(true);

    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    let game = &folders.game;
    assert_eq!(
        fs::read(game.join("Mods/Archi/Archi.dll")).unwrap(),
        b"mod code"
    );
    assert_eq!(
        fs::read(game.join("Mods/Archi/deps.json")).unwrap(),
        b"{\"deps\": 1}"
    );
    assert_eq!(
        fs::read(game.join("Mods/Archi/config.json")).unwrap(),
        b"{\"data\": \"x\"}"
    );
    assert!(
        !game.join("Mods/Archi/room.txt").exists(),
        "room details wait for Play"
    );
    assert_eq!(fs::read(game.join("Launcher")).unwrap(), b"#!loader script");
    // The installer ran from the unpacked download, in its folder, with the game folder.
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, folders.data.join("tool/setup"));
    assert_eq!(calls[0].dir, folders.data.join("tool"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&calls[0].program)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "the archive's executable bit is kept");
    }
    assert!(
        fs::read_to_string(folders.logs.join("step-2.log"))
            .unwrap()
            .contains("fake output")
    );
    let checked = check(&recipe, &hash, &folders);
    assert!(checked.complete && checked.mod_ready);
    assert_eq!(checked.loader, Loader::Ours);

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(removal.left, []);
    assert_eq!(removal.problem, None);
    assert_eq!(removal.removed.len(), 5);
    assert_eq!(runner.calls()[1].args[0], "--uninstall");
    assert_eq!(fingerprint(&folders.game), before);
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn remove_names_what_the_uninstaller_left_behind() {
    let (home, folders) = setup("recipe-left-over");
    let (recipe, hash) = recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    let left: Vec<(&str, &str)> = removal
        .left
        .iter()
        .map(|l| (l.path.as_str(), l.why.as_str()))
        .collect();
    let over = "left over from setup";
    assert_eq!(
        left,
        [
            ("Mods/", over),
            ("Mods/ConsoleCommands/", over),
            ("Mods/ConsoleCommands/x.dll", over),
            ("Mods/SaveBackup/", over),
            ("Mods/SaveBackup/x.dll", over)
        ]
    );
    assert!(!removal.matches);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn remove_leaves_a_file_the_player_changed_and_restores_replaced_ones() {
    let (home, folders) = setup("recipe-changed");
    let (recipe, hash) = recipe();
    // The player already has a config file where the recipe writes one: it is replaced.
    fs::create_dir_all(folders.game.join("Mods/Archi")).unwrap();
    fs::write(folders.game.join("Mods/Archi/config.json"), "mine").unwrap();
    let runner = FakeInstaller::new(true);
    // An Archi folder already there would be kept; this one has no manifest, so it is the
    // player's: it is kept, and the recipe's files for it are left out.
    let preview = preview(&recipe, &folders, &downloads()).unwrap();
    assert_eq!(preview.kept.len(), 1);
    assert!(!preview.kept[0].matches());
    fs::remove_dir_all(folders.game.join("Mods")).unwrap();

    // So use a recipe whose write lands beside the mod instead.
    let text = recipe_text(|v| v["steps"][4]["to"] = "game:settings.txt".into());
    let recipe = parse(&text, Os::Linux).unwrap();
    fs::write(folders.game.join("settings.txt"), "mine").unwrap();
    let before = fingerprint(&folders.game);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    assert_eq!(
        fs::read(folders.game.join("settings.txt")).unwrap(),
        b"{\"data\": \"x\"}"
    );
    fs::write(
        folders.game.join("Mods/Archi/Archi.dll"),
        "edited by the player",
    )
    .unwrap();

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(
        fs::read(folders.game.join("settings.txt")).unwrap(),
        b"mine"
    );
    assert!(removal.restored.contains(&"settings.txt".to_string()));
    assert_eq!(
        fs::read(folders.game.join("Mods/Archi/Archi.dll")).unwrap(),
        b"edited by the player"
    );
    assert!(removal.left.contains(&Left {
        path: "Mods/Archi/Archi.dll".into(),
        why: "changed since pallago added it".into()
    }));
    assert_eq!(
        removal
            .left
            .iter()
            .filter(|l| l.path == "Mods/Archi/Archi.dll")
            .count(),
        1,
        "each path is named once, with the most specific reason"
    );
    let _ = before;
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn the_journal_is_written_before_the_files_it_lists() {
    let (home, folders) = setup("recipe-journal-first");
    let mut journal = Journal::default();
    // "blocked" is a file, so "blocked/x" can't be written: the second write fails.
    fs::write(folders.game.join("blocked"), "a file").unwrap();
    let files = [
        Planned {
            place: Place {
                root: Root::Game,
                path: "first.txt".into(),
            },
            content: Content::Bytes(b"1".to_vec(), None),
        },
        Planned {
            place: Place {
                root: Root::Game,
                path: "blocked/x".into(),
            },
            content: Content::Bytes(b"2".to_vec(), None),
        },
    ];
    assert!(write_files(&files, Part::Mod, &folders, &mut journal, &|_| {}).is_err());
    let saved = load_journal(&folders.data).unwrap();
    let listed: Vec<&str> = saved.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        listed,
        ["first.txt", "blocked/x"],
        "both were recorded before either was written"
    );
    assert!(folders.game.join("first.txt").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn remove_after_a_crash_mid_setup_puts_everything_back() {
    let (home, folders) = setup("recipe-crash");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    // Setup got as far as recording two files: one added and half written, one replaced and
    // overwritten with half its new bytes. Then the app died.
    let backup = folders.data.join("backup/1");
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::copy(folders.game.join("Game.deps.json"), &backup).unwrap();
    let journal = Journal {
        recipe: hash.clone(),
        game: folders.game.clone(),
        complete: false,
        files: vec![
            Written {
                path: "Mods/new.dll".into(),
                part: Part::Mod,
                sha256: Some(sha256_hex(b"whole new file")),
                original: None,
            },
            Written {
                path: "Game.deps.json".into(),
                part: Part::Mod,
                sha256: Some(sha256_hex(b"whole replacement")),
                original: Some(Original {
                    sha256: sha_file(&folders.game.join("Game.deps.json")).unwrap(),
                    backup: "backup/1".into(),
                }),
            },
        ],
        dirs: vec!["Mods".into()],
        ..Journal::default()
    };
    save_journal(&folders.data, &journal).unwrap();
    fs::create_dir_all(folders.game.join("Mods")).unwrap();
    fs::write(folders.game.join("Mods/new.dll"), "whole n").unwrap();
    fs::write(folders.game.join("Game.deps.json"), "whole repl").unwrap();
    assert!(!check(&recipe, &hash, &folders).complete);

    let removal = remove(&recipe, &folders, &downloads(), &FakeInstaller::new(true)).await;
    assert_eq!(removal.left, []);
    assert_eq!(fingerprint(&folders.game), before);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn setting_up_twice_removes_the_first_setup() {
    let (home, folders) = setup("recipe-twice");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(true);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    let first = fingerprint(&folders.game);
    let preview = preview(&recipe, &folders, &downloads()).unwrap();
    assert!(
        preview.replace.is_empty(),
        "Pallago's own files count as added again: {preview:?}"
    );
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    assert_eq!(fingerprint(&folders.game), first);
    let args: Vec<String> = runner.calls().iter().map(|c| c.args[0].clone()).collect();
    assert_eq!(args, ["--install", "--uninstall", "--install"]);
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(removal.left, []);
    assert_eq!(fingerprint(&folders.game), before);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_failing_installer_is_undone_and_its_log_kept() {
    let (home, folders) = setup("recipe-run-fails");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller {
        exit: 3,
        ..FakeInstaller::new(true)
    };
    let error = install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap_err();
    assert!(error.contains("setup failed (exit code 3)"), "{error}");
    assert!(error.contains("put the game folder back"), "{error}");
    assert_eq!(fingerprint(&folders.game), before);
    assert!(folders.logs.join("step-2.log").exists());
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn an_installer_that_exits_0_without_installing_is_a_failure() {
    let (home, folders) = setup("recipe-run-silent");
    let text = recipe_text(|v| v["steps"][1]["args"][0] = "--nothing".into());
    let recipe = parse(&text, Os::Linux).unwrap();
    let error = install(
        &recipe,
        "h",
        &folders,
        &downloads(),
        &FakeInstaller::new(true),
    )
    .await
    .unwrap_err();
    assert!(error.contains("didn't install the mod loader"), "{error}");
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_changed_program_is_not_run() {
    let (home, folders) = setup("recipe-run-changed");
    let (recipe, _) = recipe();
    let mut journal = Journal::default();
    fs::create_dir_all(folders.data.join("tool")).unwrap();
    fs::write(folders.data.join("tool/setup"), "tampered").unwrap();
    journal
        .data
        .insert("tool/setup".into(), sha256_hex(b"#!fake installer"));
    let Action::Run(run) = &recipe.steps[1].action else {
        panic!()
    };
    let runner = FakeInstaller::new(true);
    let error = run_program(run, &folders, &journal, &runner, "x")
        .await
        .unwrap_err();
    assert!(error.contains("isn't the file pallago unpacked"), "{error}");
    assert!(runner.calls().is_empty());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn the_players_own_loader_is_used_and_never_uninstalled() {
    let (home, folders) = setup("recipe-their-loader");
    let (recipe, hash) = recipe();
    fs::write(folders.game.join("Loader"), "their loader").unwrap();
    fs::write(
        folders.game.join("Loader.dll"),
        product_version_dll("4.1.0"),
    )
    .unwrap();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(true);
    let preview = preview(&recipe, &folders, &downloads()).unwrap();
    assert!(preview.runs.is_empty());
    assert_eq!(
        preview.existing_loader,
        Some(Loader::Theirs {
            version: Some("4.1.0".into()),
            ok: true
        })
    );
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    assert!(runner.calls().is_empty());
    assert!(
        !folders.data.join("tool").exists(),
        "the loader's download isn't even unpacked"
    );
    assert!(check(&recipe, &hash, &folders).complete);
    remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(runner.calls().is_empty());
    assert_eq!(fingerprint(&folders.game), before);
    // Too old for the mod: not ready, and still untouched.
    fs::write(
        folders.game.join("Loader.dll"),
        product_version_dll("1.9.9"),
    )
    .unwrap();
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    let checked = check(&recipe, &hash, &folders);
    assert_eq!(
        checked.loader,
        Loader::Theirs {
            version: Some("1.9.9".into()),
            ok: false
        }
    );
    assert!(!checked.complete);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_mod_folder_already_there_is_kept_and_counts_when_its_version_matches() {
    let (home, folders) = setup("recipe-their-mod");
    let (_, hash) = recipe();
    fs::create_dir_all(folders.game.join("Mods/Archi")).unwrap();
    fs::write(folders.game.join("Mods/Archi/manifest.json"), MANIFEST).unwrap();
    fs::write(folders.game.join("Mods/Archi/Archi.dll"), "their build").unwrap();
    let runner = FakeInstaller::new(true);
    let text = recipe_text(|v| {
        let steps = v["steps"].as_array_mut().unwrap();
        steps.truncate(3);
    });
    let recipe = parse(&text, Os::Linux).unwrap();
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    assert_eq!(
        fs::read(folders.game.join("Mods/Archi/Archi.dll")).unwrap(),
        b"their build"
    );
    let checked = check(&recipe, &hash, &folders);
    assert!(checked.mod_ready);
    assert_eq!(
        checked.journal.unwrap().kept[0].version.as_deref(),
        Some("7.4.28")
    );
    // Another version: kept, but not ready.
    fs::write(
        folders.game.join("Mods/Archi/manifest.json"),
        "{\"Version\": \"7.4.20\"}",
    )
    .unwrap();
    assert!(!check(&recipe, &hash, &folders).mod_ready);
    remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(
        fs::read(folders.game.join("Mods/Archi/Archi.dll")).unwrap(),
        b"their build"
    );
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn archive_entries_that_escape_are_refused_and_nothing_is_written() {
    for bad in [
        "../evil.dll",
        "/evil.dll",
        "a/../../evil.dll",
        "a\\..\\evil.dll",
        "C:/evil.dll",
    ] {
        let (home, folders) = setup("recipe-escape");
        let evil = zip_of(&[("Archi/ok.dll", b"ok", 0o644), (bad, b"evil", 0o644)]);
        let text = recipe_text(|v| {
            v["downloads"]["mod"]["size"] = evil.len().into();
            v["downloads"]["mod"]["sha256"] = sha256_hex(&evil).into();
        });
        let recipe = parse(&text, Os::Linux).unwrap();
        let before = fingerprint(&folders.game);
        let downloads = BTreeMap::from([("tool".into(), tool_zip()), ("mod".into(), evil)]);
        assert!(preview(&recipe, &folders, &downloads).is_err(), "{bad}");
        let error = install(
            &recipe,
            "h",
            &folders,
            &downloads,
            &FakeInstaller::new(true),
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("isn't the archive pallago expected"),
            "{bad}: {error}"
        );
        assert_eq!(fingerprint(&folders.game), before, "{bad}");
        assert!(!home.join("evil.dll").exists());
        fs::remove_dir_all(&home).unwrap();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn links_are_neither_followed_nor_created() {
    let (home, folders) = setup("recipe-links");
    let (recipe, hash) = recipe();
    // An archive entry that is a link.
    let mut out = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    out.add_symlink("Archi/link", "/etc/passwd", SimpleFileOptions::default())
        .unwrap();
    let linked = out.finish().unwrap().into_inner();
    assert!(
        archive_files(&linked, None)
            .err()
            .unwrap()
            .contains("is a link")
    );
    // A link in the game folder where the mod goes.
    let outside = home.join("outside");
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, folders.game.join("Mods")).unwrap();
    let error = install(
        &recipe,
        &hash,
        &folders,
        &downloads(),
        &FakeInstaller::new(true),
    )
    .await
    .unwrap_err();
    assert!(error.contains("is a link"), "{error}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_loader_a_game_update_removed_needs_setting_up_again() {
    let (home, folders) = setup("recipe-drift");
    let (recipe, hash) = recipe();
    install(
        &recipe,
        &hash,
        &folders,
        &downloads(),
        &FakeInstaller::new(true),
    )
    .await
    .unwrap();
    assert!(check(&recipe, &hash, &folders).complete);
    fs::remove_file(folders.game.join("Loader")).unwrap();
    let checked = check(&recipe, &hash, &folders);
    assert_eq!(checked.loader, Loader::Missing);
    assert!(!checked.complete);
    fs::write(folders.game.join("Loader"), "loader").unwrap();
    fs::remove_file(folders.game.join("Mods/Archi/Archi.dll")).unwrap();
    let checked = check(&recipe, &hash, &folders);
    assert!(!checked.complete && !checked.mod_ready);
    // A newer recipe asks for setup again too.
    fs::write(folders.game.join("Mods/Archi/Archi.dll"), "mod code").unwrap();
    assert!(check(&recipe, &hash, &folders).complete);
    assert!(!check(&recipe, "another recipe", &folders).complete);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn play_writes_the_room_file_first_recorded_then_removed() {
    let (home, folders) = setup("recipe-launch");
    let (recipe, hash) = recipe();
    install(
        &recipe,
        &hash,
        &folders,
        &downloads(),
        &FakeInstaller::new(true),
    )
    .await
    .unwrap();
    let room = Room {
        address: "archipelago.gg:38281".into(),
        slot: "Farmer".into(),
        password: String::new(),
    };
    let spec = prepare_launch(&recipe, &folders, &room).unwrap();
    assert_eq!(spec.program, folders.game.join("Loader"));
    assert_eq!(spec.args, ["--name", "Farmer"]);
    assert_eq!(
        fs::read_to_string(folders.game.join("Mods/Archi/room.txt")).unwrap(),
        "archipelago.gg:38281 Farmer"
    );
    let removal = remove(&recipe, &folders, &downloads(), &FakeInstaller::new(true)).await;
    assert!(removal.removed.contains(&"Mods/Archi/room.txt".to_string()));
    assert!(!folders.game.join("Mods").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn downloads_are_checked_and_cached() {
    let (home, folders) = setup("recipe-downloads");
    let (recipe, _) = recipe();
    let fetch = FakeFetch::new();
    let url = recipe.downloads["mod"].url.clone();
    let names = BTreeSet::from(["mod".to_string()]);
    // Wrong bytes, then the wrong size, then offline.
    fetch.answer(&url, 200, b"not the mod".to_vec());
    let error = fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
        .await
        .unwrap_err();
    assert!(error.contains("doesn't match the recipe"), "{error}");
    let mut longer = mod_zip();
    longer.push(0);
    fetch.answer(&url, 200, longer);
    assert!(
        fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
            .await
            .is_err()
    );
    fetch.fail(&url, FetchError::Offline);
    let error = fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
        .await
        .unwrap_err();
    assert!(
        error.contains("Couldn't reach the download server"),
        "{error}"
    );
    // The right bytes are kept by their SHA-256 and not fetched again.
    fetch.answer(&url, 200, mod_zip());
    let got = fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
        .await
        .unwrap();
    assert_eq!(got["mod"], mod_zip());
    let asked = fetch.asked().len();
    fetch.fail(&url, FetchError::Offline);
    assert!(
        fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
            .await
            .is_ok()
    );
    assert_eq!(fetch.asked().len(), asked);
    // A damaged cache file is fetched again.
    fs::write(
        folders.cache.join(&recipe.downloads["mod"].sha256),
        "damaged",
    )
    .unwrap();
    assert!(
        fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache)
            .await
            .is_err()
    );
    let _ = SHA;
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn product_versions_are_read_from_the_version_resource() {
    assert_eq!(
        product_version(&product_version_dll("4.5.2+821167e")),
        Some("4.5.2".into())
    );
    assert_eq!(product_version(b"no resource"), None);
    assert_eq!(product_version(&product_version_dll("")), None);
}

#[tokio::test]
async fn a_room_file_the_player_made_before_play_is_left_alone() {
    let (home, folders) = setup("recipe-room-theirs");
    let (recipe, hash) = recipe();
    let runner = FakeInstaller::new(true);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    // Recorded at setup, but not written until Play: this one is the player's.
    fs::write(folders.game.join("Mods/Archi/room.txt"), "mine").unwrap();
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(
        removal
            .left
            .iter()
            .any(|l| l.path == "Mods/Archi/room.txt" && l.why == "changed since pallago added it"),
        "{removal:?}"
    );
    assert_eq!(
        fs::read_to_string(folders.game.join("Mods/Archi/room.txt")).unwrap(),
        "mine"
    );
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_failing_uninstaller_keeps_the_record_so_remove_can_be_tried_again() {
    let (home, folders) = setup("recipe-undo-fails");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    install(
        &recipe,
        &hash,
        &folders,
        &downloads(),
        &FakeInstaller::new(true),
    )
    .await
    .unwrap();
    let failing = FakeInstaller {
        undo_exit: 3,
        ..FakeInstaller::new(true)
    };
    let removal = remove(&recipe, &folders, &downloads(), &failing).await;
    assert!(removal.problem.as_deref().unwrap().contains("exit code 3"));
    assert!(folders.data.join("journal.json").exists());
    // Setting up again over it stops, rather than taking the old loader for the player's.
    let error = install(&recipe, &hash, &folders, &downloads(), &failing)
        .await
        .unwrap_err();
    assert!(
        error.contains("couldn't remove its earlier setup"),
        "{error}"
    );
    let removal = remove(&recipe, &folders, &downloads(), &FakeInstaller::new(true)).await;
    assert_eq!((removal.problem, removal.left), (None, vec![]));
    assert!(!folders.data.exists());
    assert_eq!(fingerprint(&folders.game), before);
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn an_unreadable_journal_changes_nothing() {
    let (home, folders) = setup("recipe-journal-unreadable");
    let (recipe, hash) = recipe();
    let runner = FakeInstaller::new(true);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    let set_up = fingerprint(&folders.game);
    fs::write(folders.data.join("journal.json"), "{ not json").unwrap();
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(
        removal
            .problem
            .as_deref()
            .unwrap()
            .contains("can't read its record")
    );
    assert!(
        install(&recipe, &hash, &folders, &downloads(), &runner)
            .await
            .is_err()
    );
    assert_eq!(fingerprint(&folders.game), set_up);
    assert!(folders.data.join("backup").exists() || folders.data.join("journal.json").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn protected_files_are_kept_before_the_installer_and_put_back_exactly() {
    let (home, folders) = setup("recipe-protect");
    let text = recipe_text(|v| {
        v["protect"] = serde_json::json!(["Launcher", "steam_appid.txt", "installer.log"])
    });
    let recipe = parse(&text, Os::Linux).unwrap();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller {
        leave: Some("installer.log"),
        ..FakeInstaller::new(true)
    };
    install(&recipe, "h", &folders, &downloads(), &runner)
        .await
        .unwrap();
    let game = &folders.game;
    assert_eq!(fs::read(game.join("steam_appid.txt")).unwrap(), b"413150");
    let journal = load_journal(&folders.data).unwrap();
    let protected: Vec<(&str, bool)> = journal
        .protected
        .iter()
        .map(|p| (p.path.as_str(), p.sha256.is_some()))
        .collect();
    assert_eq!(
        protected,
        [
            ("Launcher", true),
            ("steam_appid.txt", true),
            ("installer.log", false)
        ]
    );

    // The uninstaller deletes steam_appid.txt and leaves installer.log.
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!((removal.left, removal.problem), (vec![], None));
    assert!(removal.matches);
    assert!(removal.restored.contains(&"steam_appid.txt".to_string()));
    assert!(removal.removed.contains(&"installer.log".to_string()));
    assert_eq!(fs::read(game.join("steam_appid.txt")).unwrap(), b"480");
    assert_eq!(fingerprint(game), before);
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn without_protect_the_comparison_names_what_the_uninstaller_deleted() {
    let (home, folders) = setup("recipe-unprotected");
    let text = recipe_text(|v| v["protect"] = serde_json::json!([]));
    let recipe = parse(&text, Os::Linux).unwrap();
    let runner = FakeInstaller::new(true);
    install(&recipe, "h", &folders, &downloads(), &runner)
        .await
        .unwrap();
    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(
        removal.left,
        [Left {
            path: "steam_appid.txt".into(),
            why: "missing since setup".into()
        }]
    );
    assert!(!removal.matches);
    assert!(
        pending_leftovers(&folders.data).is_none(),
        "nothing to delete"
    );
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

/// What the game itself writes while it runs: the mod's config and SMAPI's save backup.
fn play_for_a_while(game: &Path) {
    fs::write(
        game.join("Mods/Archi/settings.json"),
        "{\"written\": \"by the mod\"}",
    )
    .unwrap();
    fs::create_dir_all(game.join("save-backups")).unwrap();
    fs::write(
        game.join("save-backups/2026-12-13 - SMAPI 4.5.2.zip"),
        "the player's saves",
    )
    .unwrap();
}

#[tokio::test]
async fn remove_then_delete_these_too_leaves_the_folder_byte_identical() {
    let (home, folders) = setup("recipe-delete-leftovers");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(removal.problem, None);
    assert!(!removal.matches);
    let named: Vec<&str> = removal.left.iter().map(|l| l.path.as_str()).collect();
    for path in [
        "Mods/",
        "Mods/Archi/",
        "Mods/Archi/settings.json",
        "Mods/SaveBackup/x.dll",
        "save-backups/2026-12-13 - SMAPI 4.5.2.zip",
    ] {
        assert!(named.contains(&path), "{path} in {named:?}");
    }
    // The record outlives the app: it is a file, the only one left in the data folder.
    let names: Vec<String> = fs::read_dir(&folders.data)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["leftovers.json"]);
    let pending = pending_leftovers(&folders.data).unwrap();
    assert_eq!(pending.game, folders.game);
    assert_eq!(pending.paths.len(), removal.left.len());
    assert!(!check(&recipe, &hash, &folders).complete);

    let deleted = delete_leftovers(&folders.data).unwrap();
    assert_eq!((deleted.left, deleted.problem), (vec![], None));
    assert!(deleted.matches);
    assert_eq!(deleted.removed.len(), pending.paths.len());
    assert_eq!(fingerprint(&folders.game), before);
    assert!(!folders.data.exists());
    assert!(pending_leftovers(&folders.data).is_none());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn keeping_the_leftovers_or_setting_up_again_drops_only_the_record() {
    let (home, folders) = setup("recipe-keep-leftovers");
    let (recipe, hash) = recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);
    remove(&recipe, &folders, &downloads(), &runner).await;
    let left = fingerprint(&folders.game);
    keep_leftovers(&folders.data);
    assert!(pending_leftovers(&folders.data).is_none());
    assert!(!folders.data.exists());
    assert_eq!(fingerprint(&folders.game), left);
    assert!(delete_leftovers(&folders.data).is_err());

    // Remove again leaves a new record; setting up again is the answer to it.
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    fs::write(folders.game.join("Mods/Archi/new.json"), "{}").unwrap();
    remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(pending_leftovers(&folders.data).is_some());
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    assert!(pending_leftovers(&folders.data).is_none());
    assert!(!folders.data.join("leftovers.json").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn delete_these_too_never_touches_what_was_there_before_or_outside() {
    let (home, folders) = setup("recipe-leftovers-safe");
    let game = &folders.game;
    let before = fingerprint(game);
    let outside = home.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "not the game's").unwrap();
    fs::create_dir_all(game.join("Mods")).unwrap();
    fs::write(game.join("Mods/x"), "left over").unwrap();
    fs::write(game.join("Mods/y"), "left over too").unwrap();
    // Only the Unix-only link case below adds to it.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut paths: Vec<String> = [
        "Mods/",
        "Mods/x",
        // Changed after Remove: someone's now.
        "Mods/y",
        // Was there before: never deleted, whatever the record says.
        "Game.deps.json",
        // The same name in another case: one file on a case-insensitive disk.
        "game.DLL",
        "../outside/keep.txt",
        "",
    ]
    .map(String::from)
    .to_vec();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, game.join("link")).unwrap();
        paths.extend(["link".to_string(), "link/keep.txt".to_string()]);
    }
    save_record(
        &folders.data,
        LEFTOVERS,
        &Leftovers {
            game: game.clone(),
            before: before.clone(),
            seen: fingerprint(game),
            paths,
        },
    )
    .unwrap();
    // Added after Remove, so not in the list the player confirmed.
    fs::write(game.join("Mods/mine.txt"), "made later").unwrap();
    fs::write(game.join("Mods/y"), "the player's now").unwrap();
    fs::write(game.join("Game.deps.json"), "changed after Remove").unwrap();

    let deleted = delete_leftovers(&folders.data).unwrap();
    assert_eq!(deleted.removed, ["Mods/x"]);
    assert!(!deleted.matches);
    assert_eq!(fs::read(game.join("Game.dll")).unwrap(), b"game");
    assert_eq!(
        fs::read(game.join("Game.deps.json")).unwrap(),
        b"changed after Remove"
    );
    assert_eq!(fs::read(game.join("Mods/mine.txt")).unwrap(), b"made later");
    assert_eq!(fs::read(game.join("Mods/y")).unwrap(), b"the player's now");
    assert_eq!(
        fs::read(outside.join("keep.txt")).unwrap(),
        b"not the game's"
    );
    let named: Vec<&str> = deleted.left.iter().map(|l| l.path.as_str()).collect();
    assert!(named.contains(&"Mods/mine.txt") && named.contains(&"Game.deps.json"));
    assert!(
        !folders.data.exists(),
        "the player decided, so the record goes"
    );
    fs::remove_dir_all(&home).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_leftover_that_cant_be_deleted_stays_on_offer() {
    use std::os::unix::fs::PermissionsExt;
    let (home, folders) = setup("recipe-leftovers-retry");
    let (recipe, hash) = recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);
    remove(&recipe, &folders, &downloads(), &runner).await;
    let stuck = folders.game.join("save-backups");
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o555)).unwrap();
    let deleted = delete_leftovers(&folders.data).unwrap();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!deleted.matches);
    let pending = pending_leftovers(&folders.data).unwrap();
    assert_eq!(
        pending.paths,
        ["save-backups/", "save-backups/2026-12-13 - SMAPI 4.5.2.zip"]
    );
    let deleted = delete_leftovers(&folders.data).unwrap();
    assert!(deleted.matches);
    assert_eq!(fingerprint(&folders.game), before);
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

// runfix-setup:
// ---------- Folders a recipe owns: what setup caused there goes with Remove ----------

/// The sample recipe, owning the loader's bundled mods, the mod's folder and the save backups.
fn owning_recipe() -> (Recipe, String) {
    let text = recipe_text(|v| {
        v["owns"] = serde_json::json!({
            "folders": ["Mods/ConsoleCommands", "Mods/SaveBackup", "Mods/Archi", "save-backups"],
            "note": "save-backups holds copies of your saves."
        })
    });
    (
        parse(&text, Os::Linux).unwrap(),
        sha256_hex(text.as_bytes()),
    )
}

#[tokio::test]
async fn remove_deletes_what_setup_caused_in_owned_folders_without_asking() {
    let (home, folders) = setup("recipe-owned-deleted");
    let (recipe, hash) = owning_recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!((removal.left, removal.problem), (vec![], None));
    assert!(removal.matches);
    for path in [
        "Mods/Archi/settings.json",
        "Mods/SaveBackup/x.dll",
        "Mods/ConsoleCommands/x.dll",
        "save-backups/2026-12-13 - SMAPI 4.5.2.zip",
    ] {
        assert!(removal.removed.iter().any(|r| r == path), "{path}");
    }
    assert_eq!(fingerprint(&folders.game), before);
    assert!(
        !folders.game.join("Mods").exists(),
        "an emptied parent goes"
    );
    assert!(pending_leftovers(&folders.data).is_none());
    assert!(!folders.data.exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn an_owned_path_there_before_setup_is_kept_and_so_is_its_folder() {
    let (home, folders) = setup("recipe-owned-kept");
    fs::create_dir_all(folders.game.join("save-backups")).unwrap();
    fs::write(folders.game.join("save-backups/old.zip"), "older backups").unwrap();
    fs::create_dir_all(folders.game.join("Mods/SaveBackup")).unwrap();
    fs::write(
        folders.game.join("Mods/SaveBackup/mine.json"),
        "the player's",
    )
    .unwrap();
    let (recipe, hash) = owning_recipe();
    let before = fingerprint(&folders.game);
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(removal.matches, "{:?}", removal.left);
    assert_eq!(fingerprint(&folders.game), before);
    assert_eq!(
        fs::read_to_string(folders.game.join("save-backups/old.zip")).unwrap(),
        "older backups"
    );
    assert!(folders.game.join("Mods/SaveBackup/mine.json").is_file());
    assert!(!folders.game.join("Mods/SaveBackup/x.dll").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn something_new_outside_owned_folders_still_waits_for_the_player() {
    let (home, folders) = setup("recipe-owned-asks");
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);
    fs::create_dir_all(folders.game.join("Mods/Other")).unwrap();
    fs::write(folders.game.join("Mods/Other/mod.dll"), "another mod").unwrap();
    fs::write(folders.game.join("notes.txt"), "the player's").unwrap();

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(!removal.matches);
    let pending = pending_leftovers(&folders.data).unwrap();
    assert_eq!(
        pending.paths,
        ["Mods/", "Mods/Other/", "Mods/Other/mod.dll", "notes.txt"]
    );
    assert!(folders.game.join("Mods/Other/mod.dll").is_file());
    assert!(!folders.game.join("save-backups").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_in_an_owned_folder_is_not_followed() {
    let (home, folders) = setup("recipe-owned-link");
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("keep.txt"), "not the game's").unwrap();
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);
    std::os::unix::fs::symlink(&elsewhere, folders.game.join("save-backups/link")).unwrap();

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(!removal.matches);
    assert_eq!(
        fs::read_to_string(elsewhere.join("keep.txt")).unwrap(),
        "not the game's"
    );
    let link = folders.game.join("save-backups/link");
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        !folders
            .game
            .join("save-backups/2026-12-13 - SMAPI 4.5.2.zip")
            .exists()
    );
    let pending = pending_leftovers(&folders.data).unwrap();
    assert_eq!(pending.paths, ["save-backups/", "save-backups/link"]);
    fs::remove_dir_all(&home).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn an_owned_folder_that_is_a_link_is_not_followed() {
    let (home, folders) = setup("recipe-owned-folder-link");
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("keep.txt"), "not the game's").unwrap();
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    std::os::unix::fs::symlink(&elsewhere, folders.game.join("save-backups")).unwrap();

    remove(&recipe, &folders, &downloads(), &runner).await;
    assert!(elsewhere.join("keep.txt").is_file());
    let pending = pending_leftovers(&folders.data).unwrap();
    assert!(
        pending.paths.contains(&"save-backups".to_string()),
        "{:?}",
        pending.paths
    );
    fs::remove_dir_all(&home).unwrap();
}

// runfix-setup:
// ---------- Progress ----------

/// Every report, in order.
fn heard() -> (
    Arc<Mutex<Vec<RecipeProgress>>>,
    impl Fn(RecipeProgress) + Send + Sync,
) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    (log, move |p| sink.lock().unwrap().push(p))
}

/// Each stage once, in the order it first ran.
fn stages(log: &[RecipeProgress]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in log {
        if out.last() != Some(&p.stage) {
            out.push(p.stage.clone());
        }
    }
    out
}

#[tokio::test]
async fn setup_and_remove_report_each_stage_measured_where_they_can() {
    let (home, folders) = setup("recipe-progress");
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    let (log, report) = heard();
    super::install(&recipe, &hash, &folders, &downloads(), &runner, &report)
        .await
        .unwrap();
    let setup_log = log.lock().unwrap().clone();
    assert_eq!(
        stages(&setup_log),
        [
            "Checking the game folder",
            "Copying files",
            "Running the installer",
            "Copying files"
        ]
    );
    let copying: Vec<&RecipeProgress> = setup_log
        .iter()
        .filter(|p| p.stage == "Copying files")
        .collect();
    assert!(copying.iter().all(|p| p.total > 0 && p.done < p.total));
    assert!(
        setup_log
            .iter()
            .filter(|p| p.stage != "Copying files")
            .all(|p| p.total == 0),
        "a program running and a folder being checked aren't measured"
    );

    play_for_a_while(&folders.game);
    log.lock().unwrap().clear();
    super::remove(&recipe, &folders, &downloads(), &runner, &report).await;
    let remove_log = log.lock().unwrap().clone();
    assert_eq!(
        stages(&remove_log),
        [
            "Removing pallago's files",
            "Running the uninstaller",
            "Checking the game folder",
            "Removing what the game and mod loader added"
        ]
    );
    let owned: Vec<u64> = remove_log
        .iter()
        .filter(|p| p.stage.starts_with("Removing what"))
        .map(|p| p.done)
        .collect();
    assert_eq!(owned, (0..owned.len() as u64).collect::<Vec<_>>());
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_download_reports_its_bytes_as_they_arrive() {
    let (home, folders) = setup("recipe-progress-download");
    let (recipe, _) = recipe();
    let fetch = FakeFetch::new();
    let tool = tool_zip();
    fetch.answer(&recipe.downloads["tool"].url, 200, tool.clone());
    fetch.in_chunks(100);
    let (log, report) = heard();
    let names = BTreeSet::from(["tool".to_string()]);
    super::fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache, &report)
        .await
        .unwrap();
    let size = tool.len() as u64;
    let done: Vec<u64> = log.lock().unwrap().iter().map(|p| p.done).collect();
    let mut want = vec![0];
    want.extend((100..size).step_by(100));
    want.push(size);
    assert_eq!(done, want);
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .all(|p| p.total == size && p.stage == "Downloading tool.zip")
    );
    // From the cache next time: nothing to show.
    log.lock().unwrap().clear();
    super::fetch_downloads(fetch.as_ref(), &recipe, &names, &folders.cache, &report)
        .await
        .unwrap();
    assert!(log.lock().unwrap().is_empty());
    fs::remove_dir_all(&home).unwrap();
}

// runfix-setup: from the defect review.
#[tokio::test]
async fn a_file_pallago_wrote_and_the_player_changed_stays_even_in_an_owned_folder() {
    let (home, folders) = setup("recipe-owned-changed");
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    fs::write(
        folders.game.join("Mods/Archi/config.json"),
        "the player's edit",
    )
    .unwrap();

    let removal = remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(
        fs::read_to_string(folders.game.join("Mods/Archi/config.json")).unwrap(),
        "the player's edit"
    );
    assert!(
        !removal
            .removed
            .iter()
            .any(|r| r == "Mods/Archi/config.json")
    );
    assert!(
        removal.left.iter().any(
            |l| l.path == "Mods/Archi/config.json" && l.why == "changed since pallago added it"
        )
    );
    fs::remove_dir_all(&home).unwrap();
}

// runfix-setup: silent deletion never rests on an incomplete record of the folder before setup.
/// The owned, new paths Remove left for the player in `owning_recipe`'s run with play.
const OWNED_NEW: [&str; 2] = [
    "Mods/SaveBackup/x.dll",
    "save-backups/2026-12-13 - SMAPI 4.5.2.zip",
];

#[cfg(unix)]
#[tokio::test]
async fn a_folder_setup_couldnt_read_means_nothing_new_goes_without_asking() {
    use std::os::unix::fs::PermissionsExt;
    let (home, folders) = setup("recipe-owned-unreadable");
    let locked = folders.game.join("save-backups/locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("old.zip"), "the player's backup").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        // Running as root: permissions don't stop the walk, so there is nothing to test.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&home).unwrap();
        return;
    }
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    let installed = install(&recipe, &hash, &folders, &downloads(), &runner).await;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    installed.unwrap();
    play_for_a_while(&folders.game);

    remove(&recipe, &folders, &downloads(), &runner).await;
    assert_eq!(
        fs::read_to_string(locked.join("old.zip")).unwrap(),
        "the player's backup"
    );
    let pending = pending_leftovers(&folders.data).unwrap();
    assert!(
        pending
            .paths
            .contains(&"save-backups/locked/old.zip".to_string()),
        "{:?}",
        pending.paths
    );
    for path in OWNED_NEW {
        assert!(folders.game.join(path).is_file(), "{path}");
        assert!(pending.paths.contains(&path.to_string()), "{path}");
    }
    fs::remove_dir_all(&home).unwrap();
}

#[tokio::test]
async fn a_record_from_before_the_completeness_marker_asks_about_everything_new() {
    let (home, folders) = setup("recipe-owned-old-record");
    let (recipe, hash) = owning_recipe();
    let runner = FakeInstaller::new(false);
    install(&recipe, &hash, &folders, &downloads(), &runner)
        .await
        .unwrap();
    play_for_a_while(&folders.game);
    // A setup made by an earlier pallago has fingerprint.json alone.
    let names: Vec<String> = fs::read_dir(&folders.data)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("fingerprint") && n != "fingerprint.json")
        .collect();
    assert!(!names.is_empty(), "a complete walk is marked");
    for name in names {
        fs::remove_file(folders.data.join(name)).unwrap();
    }

    remove(&recipe, &folders, &downloads(), &runner).await;
    let pending = pending_leftovers(&folders.data).unwrap();
    for path in OWNED_NEW {
        assert!(folders.game.join(path).is_file(), "{path}");
        assert!(pending.paths.contains(&path.to_string()), "{path}");
    }
    fs::remove_dir_all(&home).unwrap();
}
