//! Drives pallago's real start flow for one ROM game, headless, exactly as the window does: it
//! installs what is missing, patches the ROM, opens RetroArch, links the game client, joins the
//! room, plays for `--seconds` so items can be sent, then stops everything.
//!
//! It downloads and starts real programs, so it is for a live check only. It refuses to run unless
//! HOME is in a temp folder and `--data` is inside HOME, so pallago's data folder and everything
//! SNI writes stay in a temp folder.
//!
//! Usage: `cargo run --example pallago-live-start -- --data <dir> --roms <dir> --patch <file> --room <host:port> --slot <name> --game <title> [--seconds N]`

use pallago_core::api::{Backend, Event, EventSink, StartFix, StepState};
use pallago_core::app::{App, AppOptions, Deps};
use pallago_core::seams::{HelperConfig, Os};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: pallago-live-start --data <dir> --roms <dir> --patch <file> --room <host:port> --slot <name> --game <title> [--seconds N]";
const KEYS: [&str; 7] = ["data", "roms", "patch", "room", "slot", "game", "seconds"];
/// The whole set-up (downloads, patch, RetroArch, link, join) must finish within this.
const SETUP_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Prints each session snapshot that differs from the one before, so items sent with `/send`
/// show up as they arrive.
#[derive(Default)]
struct Printer {
    last: Mutex<Option<String>>,
}

impl EventSink for Printer {
    fn emit(&self, event: Event) {
        if let Event::Session(view) = event {
            print_if_changed(&self.last, &view);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes one JSON line. Uses `writeln!`, not `println!`, which panics when stdout is closed.
fn print_json<T: Serialize>(value: &T) {
    let Ok(line) = serde_json::to_string(value) else {
        return;
    };
    let mut out = std::io::stdout().lock();
    if let Err(error) = writeln!(out, "{line}").and_then(|()| out.flush()) {
        eprintln!("pallago-live-start: {error}");
    }
}

/// Writes one JSON line only when `value` differs from the last line written through `last`.
fn print_if_changed<T: Serialize>(last: &Mutex<Option<String>>, value: &T) {
    let Ok(line) = serde_json::to_string(value) else {
        return;
    };
    let mut last = lock(last);
    if last.as_deref() != Some(line.as_str()) {
        print_json(value);
        *last = Some(line);
    }
}

fn usage_exit() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(64);
}

/// Refuses unless HOME is a real folder under a temp folder and `data` is inside HOME, with no
/// `..` that could climb out of either.
fn check_sandbox(home: &Path, data: &Path) -> Result<(), String> {
    let temp = std::env::temp_dir();
    let in_temp = [Path::new("/tmp"), Path::new("/private/tmp"), temp.as_path()]
        .iter()
        .any(|t| home.starts_with(t));
    let climbs = |p: &Path| p.components().any(|c| c == Component::ParentDir);
    if !home.is_dir() || !in_temp || climbs(home) {
        return Err(format!(
            "refusing to run: HOME ({}) must be a folder under a temp folder",
            home.display()
        ));
    }
    if !data.starts_with(home) || climbs(data) {
        return Err(format!(
            "refusing to run: --data ({}) must be inside HOME ({})",
            data.display(),
            home.display()
        ));
    }
    Ok(())
}

/// Stops the start and everything pallago started, then gives the children three seconds to end.
async fn stop(app: &App) {
    app.game_cancel().await;
    app.shutdown();
    tokio::time::sleep(Duration::from_secs(3)).await;
}

/// Stops everything and exits with `code`.
async fn stop_and_exit(app: &App, code: i32) -> ! {
    stop(app).await;
    std::process::exit(code);
}

/// Reads `--key value` pairs; `None` when a pair is missing its value or an unknown key is given.
fn parse_args() -> Option<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next()?;
        let key = flag.strip_prefix("--")?;
        if !KEYS.contains(&key) {
            return None;
        }
        map.insert(key.to_string(), value);
    }
    Some(map)
}

#[tokio::main]
async fn main() {
    let map = parse_args().unwrap_or_else(|| usage_exit());
    let get = |key: &str| map.get(key).cloned().unwrap_or_else(|| usage_exit());
    let data = PathBuf::from(get("data"));
    let roms = get("roms");
    let patch = get("patch");
    let room = get("room");
    let slot = get("slot");
    let game_title = get("game");
    let seconds: u64 = map
        .get("seconds")
        .map_or(60, |s| s.parse().unwrap_or_else(|_| usage_exit()));

    // Safety: nothing may reach the real home folder or a RetroArch installed on this machine.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if let Err(message) = check_sandbox(&home, &data) {
        eprintln!("pallago-live-start: {message}");
        std::process::exit(2);
    }

    // Archipelago writes into the temp data folder, not the real per-user folder.
    let mut environment: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    environment.insert(
        "PALLAGO_AP_USER_DIR".into(),
        data.join("Archipelago").display().to_string(),
    );
    let Some(helper) =
        HelperConfig::development(Os::current(), &HelperConfig::repo_root(), &environment)
    else {
        eprintln!(
            "pallago-live-start: the availability helper isn't installed (run mise run setup)"
        );
        std::process::exit(2);
    };

    // Safety: only a RetroArch that pallago downloads into --data counts; one installed on this
    // Mac is hidden, and the home folder is the temp one.
    let mut deps = Deps::real();
    deps.retroarch.home = home.clone();
    let data_for_check = data.clone();
    deps.retroarch.file_exists =
        Arc::new(move |p: &Path| p.starts_with(&data_for_check) && p.exists());

    let printer = Arc::new(Printer::default());
    let app = App::with_deps(
        AppOptions {
            data_dir: data.clone(),
            helper: Some(helper),
            sink: printer.clone(),
        },
        deps,
    );

    app.library_add_folder(roms).await;
    let game = match app.game_join(room, slot, game_title).await {
        Ok(game) => game,
        Err(message) => {
            eprintln!("pallago-live-start: {message}");
            stop_and_exit(&app, 1).await;
        }
    };
    let id = game.id;

    // The set-up loop: answer questions, fix the one step that asks for a file, launch once ready.
    let start_last = Mutex::new(None::<String>);
    let mut answered = HashSet::new();
    let mut file_added = false;
    let mut launched = false;
    let setup_started = Instant::now();
    loop {
        if setup_started.elapsed() > SETUP_LIMIT {
            eprintln!("pallago-live-start: not linked and joined within 15 minutes");
            stop_and_exit(&app, 1).await;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        let Some(view) = app.game_start_view().await else {
            continue;
        };
        print_if_changed(&start_last, &view);

        // A question is answered yes once; each distinct question is printed as JSON first.
        if let Some(ask) = &view.ask {
            let key = serde_json::to_string(ask).unwrap_or_default();
            if answered.insert(key) {
                print_json(ask);
                app.game_answer(true).await;
            }
        }

        if let Some(step) = view
            .steps
            .iter()
            .find(|s| matches!(s.state, StepState::Failed { .. }))
        {
            // The joined ROM game needs the friend's file, given once; a second refusal is final.
            if step.fix == Some(StartFix::ChooseFile) && !file_added {
                file_added = true;
                if let Err(message) = app.game_add_file(id.clone(), patch.clone()).await {
                    eprintln!("pallago-live-start: {message}");
                    stop_and_exit(&app, 1).await;
                }
                continue;
            }
            print_json(&view);
            eprintln!(
                "pallago-live-start: step failed: {}: {:?}",
                step.title, step.state
            );
            stop_and_exit(&app, 1).await;
        }

        if view.done {
            writeln!(std::io::stdout(), "LINKED AND JOINED").ok();
            break;
        }
        if view.ready && !launched {
            launched = true;
            if let Err(message) = app.game_launch(id.clone()).await {
                eprintln!("pallago-live-start: {message}");
                stop_and_exit(&app, 1).await;
            }
        }
    }

    // Keep playing so items can be sent; the sink prints each session change meanwhile.
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    stop(&app).await;
    writeln!(std::io::stdout(), "STOPPED").ok();
    std::process::exit(0);
}
