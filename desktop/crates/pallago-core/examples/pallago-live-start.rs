//! Drives pallago's real start flow for one ROM game, headless, exactly as the window does: it
//! installs what is missing, patches the ROM, opens RetroArch, links the game client, joins the
//! room, plays for `--seconds` so items can be sent, then stops everything.
//!
//! It downloads and starts real programs, so it is for a live check only. It refuses to run unless
//! HOME is in a temp folder and `--data` is inside HOME, so pallago's data folder and everything
//! SNI writes stay in a temp folder.
//!
//! On macOS it also starts RetroArch under `sandbox-exec`, which denies writes to each `--protect`
//! folder (the owner's real RetroArch folders), and runs RetroArch as a direct child instead of
//! through LaunchServices, so nothing it writes escapes the sandbox.
//!
//! Usage: `cargo run --example pallago-live-start -- --data <dir> --roms <dir> --patch <file> --room <host:port> --slot <name> --game <title> [--seconds N] [--protect <dir>]... [--password-file <file>] [--rom <file>]`
//!
//! `--password-file` names a file holding the room's password, given when the start asks for one,
//! so the password itself is in no argument list; it is shown as `<redacted>` in the output.
//!
//! `--rom` names the ROM to choose when the start stops on its checklist, as the window's ROM row
//! "Choose file…" then "Try again" do (a game whose ROM is made on its website, from pallago's patch).

use pallago_core::api::{Backend, Event, EventSink, StartFix, StepState};
use pallago_core::app::{App, AppOptions, Deps};
use pallago_core::seams::{HelperConfig, Os};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: pallago-live-start --data <dir> --roms <dir> --patch <file> --room <host:port> --slot <name> --game <title> [--seconds N] [--protect <dir>]... [--password-file <file>] [--rom <file>]";
const KEYS: [&str; 10] = [
    "data",
    "roms",
    "patch",
    "room",
    "slot",
    "game",
    "seconds",
    "protect",
    "password-file",
    "rom",
];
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

/// Reads `--key value` pairs, with `--protect` repeatable; `None` when a pair is missing its value
/// or an unknown key is given.
fn parse_args() -> Option<(BTreeMap<String, String>, Vec<String>)> {
    let mut map = BTreeMap::new();
    let mut protect = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next()?;
        let key = flag.strip_prefix("--")?;
        if !KEYS.contains(&key) {
            return None;
        }
        if key == "protect" {
            protect.push(value);
        } else {
            map.insert(key.to_string(), value);
        }
    }
    Some((map, protect))
}

/// macOS only: runs every child under `sandbox-exec` with a profile that denies writes to the
/// `--protect` folders.
#[cfg(target_os = "macos")]
mod sandbox {
    use pallago_core::seams::{HelperConfig, Launched, Launcher};
    use std::io;
    use std::path::{Component, Path, PathBuf};
    use std::sync::Arc;

    const OPEN: &str = "/usr/bin/open";
    const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    /// Resolves a path through symlinks when it exists; otherwise keeps it as given.
    fn real(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    /// Checks each `--protect` folder and returns its real path. Each must be absolute, have no
    /// `..`, lie outside HOME (the temp home), and hold no `"` or `\`, which would break the profile.
    pub fn check_protect(home: &Path, dirs: &[String]) -> Result<Vec<PathBuf>, String> {
        if dirs.is_empty() {
            return Err("refusing to run on macOS: give --protect <dir> for each folder the run must not write to (at least one)".into());
        }
        let home_real = real(home);
        dirs.iter()
            .map(|dir| {
                let path = Path::new(dir);
                let climbs = path.components().any(|c| c == Component::ParentDir);
                if !path.is_absolute() || climbs || dir.contains(['"', '\\']) || path.starts_with(home) {
                    return Err(format!(
                        "refusing to run: --protect {dir} must be an absolute path outside HOME ({}), with no `..`, quote or backslash",
                        home.display()
                    ));
                }
                let real_path = real(path);
                if real_path.starts_with(&home_real) {
                    return Err(format!("refusing to run: --protect {dir} resolves inside HOME"));
                }
                Ok(real_path)
            })
            .collect()
    }

    /// The sandbox profile: everything allowed, except writes under each protected folder.
    pub fn profile(dirs: &[PathBuf]) -> String {
        let mut text = String::from("(version 1)(allow default)");
        for dir in dirs {
            text.push_str(&format!(
                "(deny file-write* (subpath \"{}\"))",
                dir.display()
            ));
        }
        text
    }

    /// The config that runs `config` under sandbox-exec. A RetroArch launch (`/usr/bin/open -W -n
    /// -a <app> --args ...`) instead runs the app's binary directly with HOME set to the temp
    /// home, because LaunchServices would start RetroArch outside the sandbox with the user's
    /// environment.
    pub fn sandboxed(config: &HelperConfig, profile: &str, home: &Path) -> HelperConfig {
        let mut wrapped = config.clone();
        let app = config
            .arguments
            .iter()
            .position(|a| a == "-a")
            .and_then(|i| config.arguments.get(i + 1));
        if config.executable == Path::new(OPEN)
            && let Some(app) = app
        {
            wrapped.executable = PathBuf::from(format!("{app}/Contents/MacOS/RetroArch"));
            wrapped.arguments = config
                .arguments
                .iter()
                .position(|a| a == "--args")
                .map_or_else(Vec::new, |i| config.arguments[i + 1..].to_vec());
            wrapped
                .environment
                .insert("HOME".into(), home.display().to_string());
        }
        let mut arguments = vec![
            "-p".to_string(),
            profile.to_string(),
            wrapped.executable.display().to_string(),
        ];
        arguments.extend(wrapped.arguments);
        HelperConfig {
            executable: PathBuf::from(SANDBOX_EXEC),
            arguments,
            working_directory: wrapped.working_directory,
            environment: wrapped.environment,
        }
    }

    /// Wraps the real launcher, so every child pallago starts runs under the sandbox.
    pub struct SandboxLauncher {
        pub inner: Arc<dyn Launcher>,
        pub profile: String,
        pub home: PathBuf,
    }

    impl Launcher for SandboxLauncher {
        fn launch(&self, config: &HelperConfig) -> io::Result<Launched> {
            self.inner
                .launch(&sandboxed(config, &self.profile, &self.home))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::collections::BTreeMap;

        const HOME: &str = "/t/home";

        fn open_config() -> HelperConfig {
            HelperConfig {
                executable: PathBuf::from(OPEN),
                arguments: [
                    "-W",
                    "-n",
                    "-a",
                    "/t/RetroArch.app",
                    "--args",
                    "--config",
                    "/t/c.cfg",
                    "-L",
                    "/t/core.dylib",
                    "/t/rom.sfc",
                ]
                .map(String::from)
                .to_vec(),
                working_directory: PathBuf::from("/t/work"),
                environment: BTreeMap::from([("HOME".to_string(), HOME.to_string())]),
            }
        }

        #[test]
        fn open_of_retroarch_runs_the_binary_directly_under_the_sandbox() {
            let wrapped = sandboxed(&open_config(), "PROFILE", Path::new(HOME));
            assert_eq!(wrapped.executable, PathBuf::from(SANDBOX_EXEC));
            assert_eq!(
                wrapped.arguments,
                [
                    "-p",
                    "PROFILE",
                    "/t/RetroArch.app/Contents/MacOS/RetroArch",
                    "--config",
                    "/t/c.cfg",
                    "-L",
                    "/t/core.dylib",
                    "/t/rom.sfc",
                ]
            );
            assert_eq!(
                wrapped.environment.get("HOME").map(String::as_str),
                Some(HOME)
            );
            assert_eq!(wrapped.working_directory, PathBuf::from("/t/work"));
        }

        #[test]
        fn other_programs_are_only_wrapped() {
            let config = HelperConfig {
                executable: PathBuf::from("/t/helper/python3"),
                arguments: vec!["-u".into(), "helper.py".into()],
                working_directory: PathBuf::from("/t/helper"),
                environment: BTreeMap::from([("PATH".to_string(), "/bin".to_string())]),
            };
            let wrapped = sandboxed(&config, "PROFILE", Path::new(HOME));
            assert_eq!(wrapped.executable, PathBuf::from(SANDBOX_EXEC));
            assert_eq!(
                wrapped.arguments,
                ["-p", "PROFILE", "/t/helper/python3", "-u", "helper.py"]
            );
            assert_eq!(wrapped.environment, config.environment);
            assert_eq!(wrapped.working_directory, config.working_directory);
        }

        #[test]
        fn profile_denies_writes_under_each_folder() {
            assert_eq!(
                profile(&[PathBuf::from("/a/b"), PathBuf::from("/c")]),
                "(version 1)(allow default)(deny file-write* (subpath \"/a/b\"))(deny file-write* (subpath \"/c\"))"
            );
        }

        #[test]
        fn protect_arguments_are_checked() {
            let home = Path::new(HOME);
            let check = |dir: &str| check_protect(home, &[dir.to_string()]);
            assert!(check_protect(home, &[]).is_err());
            assert!(check("rel/path").is_err());
            assert!(check("/t/home/x").is_err());
            assert!(check("/t/home").is_err());
            assert!(check("/t/a/../b").is_err());
            assert!(check("/t/q\"uote").is_err());
            assert!(check("/t/back\\slash").is_err());
            assert!(check("/t/home2/ok").is_ok());
        }
    }
}

#[tokio::main]
async fn main() {
    let (map, protect) = parse_args().unwrap_or_else(|| usage_exit());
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
    #[cfg(target_os = "macos")]
    let protected = sandbox::check_protect(&home, &protect).unwrap_or_else(|message| {
        eprintln!("pallago-live-start: {message}");
        std::process::exit(2);
    });
    #[cfg(not(target_os = "macos"))]
    if !protect.is_empty() {
        eprintln!("pallago-live-start: --protect is only used on macOS; ignored");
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
    #[cfg(target_os = "macos")]
    {
        let profile = sandbox::profile(&protected);
        eprintln!("pallago-live-start: sandbox profile: {profile}");
        deps.launcher = Arc::new(sandbox::SandboxLauncher {
            inner: deps.launcher.clone(),
            profile,
            home: home.clone(),
        });
    }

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
    let game = match app.game_join(room, slot, game_title, None).await {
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
    let mut password_given = false;
    let mut rom_chosen = false;
    let mut launched = false;
    let setup_started = Instant::now();
    loop {
        if setup_started.elapsed() > SETUP_LIMIT {
            eprintln!("pallago-live-start: not linked and joined within 15 minutes");
            stop_and_exit(&app, 1).await;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        let Some(mut view) = app.game_start_view().await else {
            continue;
        };
        // The view carries the password for the player to share; keep it out of the output.
        if let Some(details) = view.details.as_mut().filter(|d| !d.password.is_empty()) {
            details.password = "<redacted>".into();
        }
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
            // The room asks for a password, given once from --password-file.
            if step.fix == Some(StartFix::Password)
                && !password_given
                && let Some(file) = map.get("password-file")
            {
                password_given = true;
                let password = std::fs::read_to_string(file).unwrap_or_default();
                let password = password.trim_end_matches(['\r', '\n']).to_string();
                if let Err(message) = app.game_set_password(id.clone(), password).await {
                    eprintln!("pallago-live-start: {message}");
                    stop_and_exit(&app, 1).await;
                }
                continue;
            }
            // The checklist's ROM row, given once from --rom, then the start is tried again.
            if step.fix == Some(StartFix::Checklist)
                && !rom_chosen
                && let Some(rom) = map.get("rom")
            {
                rom_chosen = true;
                app.play_choose_rom(rom.clone()).await;
                if let Err(message) = app.game_start(id.clone()).await {
                    eprintln!("pallago-live-start: {message}");
                    stop_and_exit(&app, 1).await;
                }
                continue;
            }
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
