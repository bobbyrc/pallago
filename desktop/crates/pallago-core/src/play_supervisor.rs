//! Starts and owns the game's processes (RetroArch, the bridge, the game client) and stops them by
//! their own handles: on quit, or when the player starts a new game. One game at a time (the former Swift
//! `PlaySupervisor`).

use crate::api::{LaunchStepView, StepState};
use crate::platform;
use crate::play_checklist::{Link, play_script_error};
use crate::seams::{BoxFuture, HelperChannel, HelperConfig, Launcher, Notify, Os};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// How long RetroArch may take to answer the bridge before the link fails.
pub const LINK_TIMEOUT: Duration = Duration::from_secs(90);

/// RetroArch only listens for the bridge with network commands on; written to its own file so the
/// player's config is untouched.
pub const NETWORK_CONFIG: &str = "network_cmd_enable = \"true\"\nnetwork_cmd_port = \"55355\"\nconfig_save_on_exit = \"false\"\n";

const CORE_OPTIONS_FILE: &str = "core-options.cfg";

/// The BizHawk client logs this once it has reached the game through the bridge and recognised the ROM.
pub const LINKED_MARKER: &str = "Running handler for";

const COULDNT_START_HELPER: &str = r#"{"error": "pallago couldn't start its helper."}"#;
const RETROARCH_CLOSED: &str = "RetroArch closed before the game was linked.";
const BRIDGE_CLOSED: &str =
    "The link to RetroArch stopped. Another emulator link may be running; quit it and try again.";
const CLIENT_CLOSED: &str = "The game client stopped unexpectedly.";
const NO_ANSWER: &str =
    "RetroArch didn't answer. Check the game is running in RetroArch, then try again.";
const STOPPED: &str = "Stopped.";
// snes-sni:
const SNI_BUSY: &str = "Another copy of SNI is already running, perhaps from Archipelago's launcher. Quit it, then try again.";
const SNI_CLOSED: &str = "SNI stopped before the game was linked. If Archipelago's launcher or another SNI is open, quit it, then try again.";
const SNI_NO_ANSWER: &str = "SNI couldn't read the game from RetroArch. Check the game is running in RetroArch, then try again.";
/// SNI isn't downloaded yet: only a start from the Library ("Your games") asks for it and sets it up.
const SNI_MISSING: &str = "pallago hasn't set up SNI yet. Start this game from Your games, so pallago can download SNI, then play.";

/// How often Stop asks a RetroArch that is still open to quit: its command port may not listen yet.
pub const QUIT_RETRY: Duration = Duration::from_secs(1);
/// How long Stop keeps asking before it gives up and stops the process it holds.
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(10);

/// The BizHawk client reads the room's password from here, so it never shows on a command line.
pub const PASSWORD_ENV: &str = "PALLAGO_ROOM_PASSWORD";

// evermore: a native client asks for the room's password with this line. It takes the password
// only as PASSWORD_COMMAND (packaging/soeclient.patch), which it drops when it asked for none, so a
// room message that looks like the prompt can never put the password in the room's chat.
const PASSWORD_PROMPT: &str = "Enter Password";
const PASSWORD_COMMAND: &str = "/pallago-password";
const CONTROL_CHARACTER: &str = "The room's address or password has a character the game's client can't take, such as a line break. Check them, then try again.";

/// evermore: a game's own client that is a native program reaching the game through SNI
/// (`needs_sni` in its games/ file). It takes `/connect <address>` and the password on stdin.
#[derive(Clone, Debug)]
pub struct NativeClient {
    pub program: HelperConfig,
    /// The start of the line it prints once it has read the game.
    pub ready_line: String,
    /// What to tell the player when the program isn't there. Only a dev checkout sets it: a packaged app
    /// always bundles the client, so it keeps the plain launch error.
    pub missing_hint: Option<String>,
}

/// The four steps of a Play press, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchStep {
    Patch,
    RetroArch,
    Link,
    Join,
}

impl LaunchStep {
    pub const ALL: [LaunchStep; 4] = [
        LaunchStep::Patch,
        LaunchStep::RetroArch,
        LaunchStep::Link,
        LaunchStep::Join,
    ];

    pub fn title(self) -> &'static str {
        match self {
            LaunchStep::Patch => "Game patched",
            LaunchStep::RetroArch => "RetroArch opened",
            LaunchStep::Link => "Game linked",
            LaunchStep::Join => "Joining the room",
        }
    }
}

/// Everything one Play press needs. `play` runs `helper/play.py`, `bridge` the RetroArch bridge.
#[derive(Clone, Debug)]
pub struct PlayPlan {
    pub patch: PathBuf,
    pub rom: PathBuf,
    pub output: PathBuf,
    pub retroarch: PathBuf,
    pub core: PathBuf,
    pub network_config: PathBuf,
    pub address: String,
    pub player_name: String,
    pub play: HelperConfig,
    pub bridge: HelperConfig,
    pub os: Os,
    /// The room's password; "" for none.
    pub password: String,
    // rom-onboarding:
    /// pallago's own RetroArch starts with `--config <this>` (its own folders, network commands on).
    pub config: Option<PathBuf>,
    /// The start's set-up already wrote `output`, so the Patch step is marked done without running.
    pub patched: bool,
    // own-clients:
    /// Set for a game whose own Archipelago client talks to RetroArch (Link::Own): no bridge runs, and the
    /// client is `play.py own <game> <address> <player> <patched rom>`.
    pub own_game: Option<String>,
    // rom-games:
    /// The text of a RetroArch core options file for this session only, from the game's file in `games/`.
    pub core_options: Option<String>,
    // snes-sni:
    /// How the game's client reaches the emulator. For `Link::Sni`, `bridge` is SNI itself.
    pub link: Link,
    /// Where SNI listens; checked free before SNI starts.
    pub sni_port: u16,
    // evermore:
    /// Set for a game whose own client is a native program: it runs beside SNI (`bridge`) instead of
    /// a `play.py` client.
    pub native_client: Option<NativeClient>,
}

/// Joins the room at (address, player name, password). `None` once joined, else the error to show.
pub type JoinFn =
    Box<dyn FnOnce(String, String, Option<String>) -> BoxFuture<'static, Option<String>> + Send>;

/// Asks RetroArch to quit. The real one is `platform::quit_retroarch`.
pub type QuitRetroArch = Arc<dyn Fn() + Send + Sync>;

/// The RetroArch a run started, until it ends.
struct RetroArchRun {
    channel: Arc<dyn HelperChannel>,
    /// Resolves (as an error) once RetroArch's process has ended.
    ended: oneshot::Receiver<()>,
    /// On macOS the channel is `open -W`: stopping it leaves RetroArch running, so only QUIT works.
    outlives_channel: bool,
}

#[derive(Default)]
struct State {
    steps: Vec<StepState>,
    /// The link processes started by the current run.
    running: Vec<Arc<dyn HelperChannel>>,
    patching: Option<Arc<dyn HelperChannel>>,
    /// Bumped by `stop`; readers and waits from an older run are ignored.
    generation: u64,
    /// The link step's wait: `Some(message)` is an error, `None` means linked.
    link_wait: Option<oneshot::Sender<Option<String>>>,
    /// This run started RetroArch and it is still open, so `stop` must ask it to quit.
    retroarch: Option<RetroArchRun>,
    /// The last Stop still asking a RetroArch to quit; the next one must not start until it ends.
    quitting: Option<JoinHandle<()>>,
    /// The player closed RetroArch after the game was linked, so the run ended.
    retroarch_closed: bool,
    /// The patch the current run was started with; None once it is stopped or RetroArch has closed.
    patch: Option<PathBuf>,
}

pub struct PlaySupervisor {
    launch: Arc<dyn Launcher>,
    link_timeout: Duration,
    quit_retroarch: QuitRetroArch,
    notify: Notify,
    state: Mutex<State>,
}

impl PlaySupervisor {
    pub fn new(
        launch: Arc<dyn Launcher>,
        link_timeout: Duration,
        quit_retroarch: QuitRetroArch,
        notify: Notify,
    ) -> Arc<PlaySupervisor> {
        Arc::new(PlaySupervisor {
            launch,
            link_timeout,
            quit_retroarch,
            notify,
            state: Mutex::new(State {
                steps: vec![StepState::Waiting; LaunchStep::ALL.len()],
                ..State::default()
            }),
        })
    }

    /// Runs a one-shot `play.py` command to the end and returns its output lines; a launch
    /// failure becomes an error reply.
    pub async fn run_script(&self, config: HelperConfig) -> Vec<String> {
        self.run_tracked(config, false).await
    }

    /// `tracked`: `stop` also stops it, so a new game or quit doesn't wait for an old patch run.
    async fn run_tracked(&self, config: HelperConfig, tracked: bool) -> Vec<String> {
        let Ok((channel, mut lines)) = self.launch.launch(&config) else {
            return vec![COULDNT_START_HELPER.to_string()];
        };
        if tracked {
            lock(&self.state).patching = Some(channel.clone());
        }
        let mut output = Vec::new();
        while let Some(line) = lines.recv().await {
            output.push(line);
        }
        output
    }

    /// The launch steps in order; returns true once the tracker has joined. A failed step stops
    /// everything started.
    pub async fn play(self: &Arc<Self>, plan: PlayPlan, join: JoinFn) -> bool {
        self.stop();
        let mine = self.generation();
        self.change(|s| {
            s.steps = vec![StepState::Waiting; LaunchStep::ALL.len()];
            s.retroarch_closed = false;
            s.patch = Some(plan.patch.clone());
        });

        self.set_step(LaunchStep::Patch, StepState::Running);
        // rom-onboarding: a start that already patched the ROM doesn't patch it again.
        if !plan.patched {
            let mut patch = plan.play.clone();
            patch.arguments.extend([
                "patch".to_string(),
                path_string(&plan.patch),
                path_string(&plan.rom),
                path_string(&plan.output),
            ]);
            if let Some(error) = play_script_error(&self.run_tracked(patch, true).await) {
                return self.fail(LaunchStep::Patch, error, mine);
            }
        }
        if self.generation() != mine {
            return false;
        }
        self.set_step(LaunchStep::Patch, StepState::Done);

        self.set_step(LaunchStep::RetroArch, StepState::Running);
        // A RetroArch an earlier Stop is still quitting would take this run's QUIT, or its port.
        let quitting = lock(&self.state).quitting.take();
        if let Some(quitting) = quitting {
            let _ = quitting.await;
        }
        if self.generation() != mine {
            return false;
        }
        if let Err(error) = self.open_retroarch(&plan, mine) {
            return self.fail(
                LaunchStep::RetroArch,
                format!("Couldn't open RetroArch: {error}"),
                mine,
            );
        }
        self.set_step(LaunchStep::RetroArch, StepState::Done);

        self.set_step(LaunchStep::Link, StepState::Running);
        // evermore: the native client reads commands a line at a time, so a line break in either would
        // add commands of its own.
        if plan.native_client.is_some()
            && (plan.address.chars().any(char::is_control)
                || plan.password.chars().any(char::is_control))
        {
            return self.fail(LaunchStep::Link, CONTROL_CHARACTER.into(), mine);
        }
        // snes-sni: SNI's port must be free; pallago never kills another SNI, it fails the step.
        let sni = plan.link == Link::Sni || plan.native_client.is_some();
        if sni && crate::sni::port_in_use(plan.sni_port) {
            return self.fail(LaunchStep::Link, SNI_BUSY.into(), mine);
        }
        // snes-sni: the link decides the bridge, the client's subcommand and the two messages.
        // own-clients start no bridge (see own_game below), so Link::Own takes the bridge's values unused.
        let (bridge, subcommand, closed, no_answer) = match plan.link {
            // evermore: a native client's bridge is SNI.
            _ if sni => (plan.bridge.clone(), "sni-client", SNI_CLOSED, SNI_NO_ANSWER),
            Link::Bridge | Link::Own => {
                let mut bridge = plan.bridge.clone();
                bridge
                    .environment
                    .insert("PYTHONUNBUFFERED".into(), "1".into()); // log lines must arrive as they happen
                // rom-onboarding: the bridge reads the patched ROM the game runs.
                bridge
                    .arguments
                    .extend(["--rom".to_string(), path_string(&plan.output)]);
                (bridge, "client", BRIDGE_CLOSED, NO_ANSWER)
            }
            Link::Sni => unreachable!("handled with the native client above"),
        };
        let (wait, linked) = oneshot::channel();
        {
            let mut s = lock(&self.state);
            if s.generation != mine {
                return false;
            }
            s.link_wait = Some(wait);
        }
        let mut client = plan.play.clone();
        // own-clients: an own-client game's client is started with its game name instead.
        client.arguments.extend(match &plan.own_game {
            Some(game) => vec![
                "own".to_string(),
                game.clone(),
                plan.address.clone(),
                plan.player_name.clone(),
                path_string(&plan.output),
            ],
            None => vec![subcommand.to_string(), plan.address.clone()],
        });
        client
            .environment
            .insert("PYTHONUNBUFFERED".into(), "1".into());
        let password = Some(plan.password.clone()).filter(|p| !p.is_empty());
        if let Some(password) = &password {
            client
                .environment
                .insert(PASSWORD_ENV.into(), password.clone());
        }
        // evermore: a native client is the client instead, watched for its own ready line; it answers
        // its password prompt from here, and the password never reaches its environment.
        let (client, marker, answer) = match &plan.native_client {
            Some(native) => (
                native.program.clone(),
                native.ready_line.as_str(),
                password
                    .clone()
                    .map(|p| (PASSWORD_PROMPT, format!("{PASSWORD_COMMAND} {p}"))),
            ),
            None => (client, LINKED_MARKER, None),
        };
        // own-clients: an own-client game has no bridge; its client is the only process.
        let started = match (&plan.own_game, &plan.native_client) {
            (Some(_), None) => self.start(&client, CLIENT_CLOSED, mine, Some(marker), None, None),
            _ => match self.start(&bridge, closed, mine, None, None, None) {
                // snes-sni: SNI that was never downloaded fails to launch as not found.
                Err(e) if sni && e.kind() == io::ErrorKind::NotFound => {
                    return self.fail(LaunchStep::Link, SNI_MISSING.into(), mine);
                }
                started => started.and_then(|_| {
                    self.start(&client, CLIENT_CLOSED, mine, Some(marker), None, answer)
                }),
            },
        };
        // evermore: the native client gets the room at once; it logs in only once it has read the game.
        let started = started.map(|channel| {
            if plan.native_client.is_some() {
                let _ = channel.send(&format!("/connect {}", plan.address)); // a closed client reports itself
            }
        });
        if let Err(error) = started {
            let hint = plan
                .native_client
                .as_ref()
                .and_then(|n| n.missing_hint.clone());
            let message = match hint {
                Some(hint) if error.kind() == io::ErrorKind::NotFound => hint,
                _ => format!("Couldn't start the game link: {error}"),
            };
            return self.fail(LaunchStep::Link, message, mine);
        }
        let weak = Arc::downgrade(self);
        let timeout = self.link_timeout;
        let deadline = tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            if let Some(me) = weak.upgrade() {
                me.resume_link(Some(no_answer.into()), mine);
            }
        });
        let link_error = linked.await.unwrap_or_else(|_| Some(STOPPED.to_string()));
        deadline.abort();
        if let Some(error) = link_error {
            return self.fail(LaunchStep::Link, error, mine);
        }
        if self.generation() != mine {
            return false;
        }
        self.set_step(LaunchStep::Link, StepState::Done);

        self.set_step(LaunchStep::Join, StepState::Running);
        let join_error = join(plan.address.clone(), plan.player_name.clone(), password).await;
        if self.generation() != mine {
            return false;
        }
        match join_error {
            // The game keeps running; only the tracker failed.
            Some(error) => {
                self.set_step(LaunchStep::Join, StepState::Failed { message: error });
                false
            }
            None => {
                self.set_step(LaunchStep::Join, StepState::Done);
                true
            }
        }
    }

    /// Stops every process this supervisor started. Safe to call more than once.
    pub fn stop(&self) {
        let (wait, channels, retroarch) = {
            let mut s = lock(&self.state);
            s.generation += 1;
            let mut channels = std::mem::take(&mut s.running);
            channels.extend(s.patching.take());
            s.patch = None;
            (s.link_wait.take(), channels, s.retroarch.take())
        };
        if let Some(wait) = wait {
            let _ = wait.send(Some(STOPPED.to_string()));
        }
        for channel in channels {
            channel.stop();
        }
        if let Some(retroarch) = retroarch {
            self.quit(retroarch);
        }
        (self.notify)();
    }

    /// Asks RetroArch to quit. Where stopping its process can't end it (macOS), asks again until it
    /// ends: a QUIT sent before its command port listens is lost.
    fn quit(&self, retroarch: RetroArchRun) {
        let runtime = tokio::runtime::Handle::try_current();
        let (Ok(runtime), true) = (runtime, retroarch.outlives_channel) else {
            retroarch.channel.stop();
            (self.quit_retroarch)();
            return;
        };
        (self.quit_retroarch)();
        let quit = self.quit_retroarch.clone();
        let RetroArchRun {
            channel, mut ended, ..
        } = retroarch;
        let task = runtime.spawn(async move {
            let give_up = tokio::time::sleep(QUIT_TIMEOUT);
            tokio::pin!(give_up);
            loop {
                tokio::select! {
                    _ = &mut ended => break,
                    _ = &mut give_up => break,
                    _ = tokio::time::sleep(QUIT_RETRY) => quit(),
                }
            }
            channel.stop();
        });
        if let Some(older) = lock(&self.state).quitting.replace(task) {
            older.abort();
        }
    }

    pub fn steps(&self) -> Vec<StepState> {
        lock(&self.state).steps.clone()
    }

    pub fn step_views(&self) -> Vec<LaunchStepView> {
        LaunchStep::ALL
            .iter()
            .zip(self.steps())
            .map(|(step, state)| LaunchStepView {
                title: step.title().to_string(),
                state,
            })
            .collect()
    }

    pub fn is_running(&self) -> bool {
        let s = lock(&self.state);
        !s.running.is_empty() || s.retroarch.is_some()
    }

    /// The patch of the game that is open now.
    pub fn running_patch(&self) -> Option<PathBuf> {
        let s = lock(&self.state);
        (!s.running.is_empty() || s.retroarch.is_some())
            .then(|| s.patch.clone())
            .flatten()
    }

    /// The player closed RetroArch after the game was linked, and the run's link was stopped.
    pub fn retroarch_closed(&self) -> bool {
        lock(&self.state).retroarch_closed
    }

    fn generation(&self) -> u64 {
        lock(&self.state).generation
    }

    /// Applies `update` under the lock, then tells the screens.
    fn change(&self, update: impl FnOnce(&mut State)) {
        update(&mut lock(&self.state));
        (self.notify)();
    }

    fn set_step(&self, step: LaunchStep, state: StepState) {
        self.change(|s| s.steps[step as usize] = state);
    }

    /// Records the failure and stops what was started, unless `mine` is already stale.
    fn fail(&self, step: LaunchStep, message: String, mine: u64) -> bool {
        if self.generation() != mine {
            return false;
        }
        self.stop();
        self.set_step(step, StepState::Failed { message });
        false
    }

    fn open_retroarch(self: &Arc<Self>, plan: &PlayPlan, mine: u64) -> io::Result<()> {
        if let Some(folder) = plan.network_config.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&plan.network_config, NETWORK_CONFIG)?;
        // rom-games: a game's core options sit next to the network config and are named in it, so a
        // player's RetroArch folders are never written.
        if let Some(core_options) = &plan.core_options {
            let options = plan.network_config.with_file_name(CORE_OPTIONS_FILE);
            std::fs::write(&options, core_options)?;
            let config = format!(
                "{NETWORK_CONFIG}global_core_options = \"true\"\ncore_options_path = \"{}\"\n",
                path_string(&options)
            );
            std::fs::write(&plan.network_config, config)?;
        }
        // rom-onboarding: pallago's own RetroArch takes its config first, before the core.
        let mut args = Vec::new();
        if let Some(config) = &plan.config {
            args.extend(["--config".to_string(), path_string(config)]);
        }
        args.extend([
            "-L".to_string(),
            path_string(&plan.core),
            "--appendconfig".to_string(),
            path_string(&plan.network_config),
            path_string(&plan.output),
        ]);
        let (executable, arguments) = platform::retroarch_command(plan.os, &plan.retroarch, args);
        let config = HelperConfig {
            executable,
            arguments,
            working_directory: plan
                .output
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            environment: std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
                .collect(),
        };
        self.start(&config, RETROARCH_CLOSED, mine, None, Some(plan.os), None)
            .map(|_| ())
    }

    /// Launches one child and reports its end. With `marker`, a line holding it resolves the link
    /// wait as linked. `retroarch` names the OS when the child is RetroArch, which `stop` must quit.
    /// With `answer` (prompt, reply), each line equal to the prompt gets the reply on stdin. A child
    /// launched after `stop` is stopped at once and reported as an error.
    fn start(
        self: &Arc<Self>,
        config: &HelperConfig,
        exit: &str,
        mine: u64,
        marker: Option<&str>,
        retroarch: Option<Os>,
        answer: Option<(&'static str, String)>,
    ) -> io::Result<Arc<dyn HelperChannel>> {
        let (channel, mut lines) = self.launch.launch(config)?;
        let input = channel.clone();
        let (alive, ended) = oneshot::channel::<()>();
        {
            let mut s = lock(&self.state);
            if s.generation != mine {
                drop(s);
                match retroarch {
                    // Just opened, so its port may not listen yet: quit it the way Stop does.
                    Some(os) => {
                        tokio::spawn(async move {
                            let _alive = alive; // resolves `ended` once the process ends
                            while lines.recv().await.is_some() {}
                        });
                        self.quit(RetroArchRun {
                            channel,
                            ended,
                            outlives_channel: os == Os::MacOs,
                        })
                    }
                    None => channel.stop(),
                }
                return Err(io::Error::other("stopped"));
            }
            match retroarch {
                Some(os) => {
                    s.retroarch = Some(RetroArchRun {
                        channel,
                        ended,
                        outlives_channel: os == Os::MacOs,
                    })
                }
                None => s.running.push(channel),
            }
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        let exit = exit.to_string();
        let marker = marker.map(str::to_string);
        let reply_to = input.clone();
        tokio::spawn(async move {
            let _alive = alive; // dropped when the process ends, which resolves `ended`
            while let Some(line) = lines.recv().await {
                if let Some((prompt, reply)) = &answer
                    && line == *prompt
                {
                    let _ = reply_to.send(reply);
                }
                if let Some(me) = weak
                    .upgrade()
                    .filter(|_| marker.as_ref().is_some_and(|m| line.contains(m.as_str())))
                {
                    me.resume_link(None, mine);
                }
            }
            // The process ended: an error while linking, ignored once linked or stopped.
            if let Some(me) = weak.upgrade() {
                if retroarch.is_some() {
                    me.retroarch_ended(exit, mine);
                } else {
                    me.resume_link(Some(exit), mine);
                }
            }
        });
        Ok(input)
    }

    /// RetroArch closed by itself (the player quit it). Before the link, that fails the link step;
    /// after it, the run is over: stop the link processes and say so. The tracker stays in the room.
    fn retroarch_ended(&self, exit: String, mine: u64) {
        let linked = {
            let mut s = lock(&self.state);
            if s.generation != mine {
                return;
            }
            // A later Stop must not send QUIT to another RetroArch.
            s.retroarch = None;
            s.steps[LaunchStep::Link as usize] == StepState::Done
        };
        if !linked {
            self.fail(LaunchStep::Link, exit, mine);
            return;
        }
        self.stop();
        self.change(|s| s.retroarch_closed = true);
    }

    fn resume_link(&self, error: Option<String>, mine: u64) {
        let wait = {
            let mut s = lock(&self.state);
            if s.generation != mine {
                return;
            }
            s.link_wait.take()
        };
        if let Some(wait) = wait {
            let _ = wait.send(error);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeLauncher, config, temp_dir};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PATCH_OK: &str = r#"{"ok": true}"#;

    /// A launcher whose patch run answers OK at once; every other child keeps running.
    fn patching_launcher() -> Arc<FakeLauncher> {
        let launcher = FakeLauncher::new();
        launcher.script(|c| {
            (c.arguments.get(1).map(String::as_str) == Some("patch"))
                .then(|| vec![PATCH_OK.to_string()])
        });
        launcher
    }

    fn supervisor(
        launcher: &Arc<FakeLauncher>,
        link_timeout: Duration,
        quits: &Arc<AtomicUsize>,
    ) -> Arc<PlaySupervisor> {
        let quits = quits.clone();
        PlaySupervisor::new(
            launcher.clone(),
            link_timeout,
            Arc::new(move || {
                quits.fetch_add(1, Ordering::SeqCst);
            }),
            crate::seams::no_notify(),
        )
    }

    fn plan(os: Os) -> PlayPlan {
        let dir = temp_dir("play-supervisor");
        PlayPlan {
            patch: PathBuf::from("/p/AP_1_P1_Bridge.apemerald"),
            rom: PathBuf::from("/roms/Emerald.zip"),
            output: dir.join("AP_1_P1_Bridge.gba"),
            retroarch: PathBuf::from("/Applications/RetroArch.app"),
            core: PathBuf::from("/cores/mgba_libretro.dylib"),
            network_config: dir.join("config").join("network.cfg"),
            address: "127.0.0.1:38281".into(),
            player_name: "Bridge".into(),
            play: config("/py", &["/h/play.py"]),
            bridge: config("/py", &["/b/bridge.py"]),
            os,
            password: String::new(),
            config: None,
            patched: false,
            own_game: None,
            core_options: None,
            // snes-sni:
            link: Link::Bridge,
            sni_port: 0,
            // evermore:
            native_client: None,
        }
    }

    // evermore: Secret of Evermore's plan: SNI as its bridge, and its native client instead of play.py.
    fn native_plan() -> PlayPlan {
        PlayPlan {
            link: Link::Own,
            sni_port: free_port(),
            bridge: config("/sni/sni", &[]),
            native_client: Some(NativeClient {
                program: config("/rt/soeclient/soeclient", &[]),
                ready_line: "pallago: the game is running".into(),
                missing_hint: Some("hint".into()),
            }),
            ..plan(Os::Linux)
        }
    }

    // snes-sni: an SNES game's plan, with SNI as its bridge and a port nothing listens on.
    fn sni_plan(sni_port: u16) -> PlayPlan {
        PlayPlan {
            link: Link::Sni,
            sni_port,
            bridge: config("/sni/sni", &[]),
            ..plan(Os::Linux)
        }
    }

    // snes-sni: a port no listener holds, for SNI to start on.
    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    fn joins(answer: Option<&'static str>) -> JoinFn {
        Box::new(
            move |_: String, _: String, _: Option<String>| -> BoxFuture<'static, Option<String>> {
                Box::pin(async move { answer.map(str::to_string) })
            },
        )
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    async fn wait_for_launches(launcher: &FakeLauncher, n: usize) {
        while launcher.launches() < n {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn happy_path_runs_every_step_then_joins() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let joined = Arc::new(Mutex::new(None));
        let seen = joined.clone();
        let plan = plan(Os::Linux);
        let (patch, rom, output, network) = (
            path_string(&plan.patch),
            path_string(&plan.rom),
            path_string(&plan.output),
            path_string(&plan.network_config),
        );
        let join: JoinFn = Box::new(move |address, player, password| {
            assert_eq!(password, None);
            *seen.lock().unwrap() = Some((address, player));
            Box::pin(async { None })
        });
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, join).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Waiting to connect to BizHawk...");
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());
        assert_eq!(supervisor.steps(), vec![StepState::Done; 4]);
        assert_eq!(
            *joined.lock().unwrap(),
            Some(("127.0.0.1:38281".to_string(), "Bridge".to_string()))
        );

        let configs = launcher.configs();
        let args: Vec<Vec<String>> = configs.iter().map(|c| c.arguments.clone()).collect();
        assert_eq!(
            args[0],
            strings(&["/h/play.py", "patch", &patch, &rom, &output])
        );
        assert_eq!(
            configs[1].executable,
            PathBuf::from("/Applications/RetroArch.app")
        );
        assert_eq!(
            args[1],
            strings(&[
                "-L",
                "/cores/mgba_libretro.dylib",
                "--appendconfig",
                &network,
                &output
            ])
        );
        assert_eq!(args[2], strings(&["/b/bridge.py", "--rom", &output]));
        assert_eq!(
            args[3],
            strings(&["/h/play.py", "client", "127.0.0.1:38281"])
        );
        let written = std::fs::read_to_string(&network).unwrap();
        assert!(written.contains(r#"network_cmd_enable = "true""#));
        assert!(supervisor.is_running());
        assert!(!launcher.channels()[1..].iter().any(|c| c.is_stopped()));

        supervisor.stop(); // quit, or a new game
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
        assert!(!supervisor.is_running());
    }

    #[tokio::test]
    async fn patch_failure_stops_there() {
        let launcher = FakeLauncher::new();
        let message = "That ROM isn't the version Pokemon Emerald needs.";
        launcher.script(move |c| {
            (c.arguments.get(1).map(String::as_str) == Some("patch"))
                .then(|| vec![format!(r#"{{"error": "{message}"}}"#)])
        });
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        assert!(!supervisor.play(plan(Os::Linux), joins(None)).await);
        assert_eq!(
            supervisor.steps(),
            vec![
                StepState::Failed {
                    message: message.to_string()
                },
                StepState::Waiting,
                StepState::Waiting,
                StepState::Waiting
            ]
        );
        assert_eq!(launcher.launches(), 1);
    }

    #[tokio::test]
    async fn retro_arch_that_wont_open() {
        let launcher = patching_launcher();
        launcher.fail_on(1);
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        assert!(!supervisor.play(plan(Os::Linux), joins(None)).await);
        match &supervisor.steps()[1] {
            StepState::Failed { message } => {
                assert!(message.starts_with("Couldn't open RetroArch"))
            }
            other => panic!("not failed: {other:?}"),
        }
    }

    // rom-onboarding:
    #[tokio::test(start_paused = true)]
    async fn a_patched_rom_is_not_patched_again() {
        let launcher = FakeLauncher::new();
        launcher.fail_on(0); // RetroArch is the first launch, so any patch run would be a launch
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = plan(Os::Linux);
        plan.patched = true;
        assert!(!supervisor.play(plan, joins(None)).await);
        assert_eq!(supervisor.steps()[0], StepState::Done);
        assert!(matches!(supervisor.steps()[1], StepState::Failed { .. }));
        assert_eq!(launcher.launches(), 0);
    }

    // rom-onboarding:
    #[tokio::test(start_paused = true)]
    async fn own_retroarch_takes_its_config_before_the_core() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, Duration::from_secs(5), &quits);
        let mut plan = plan(Os::Linux);
        plan.config = Some(PathBuf::from("/own/retroarch.cfg"));
        let (network, output) = (path_string(&plan.network_config), path_string(&plan.output));
        assert!(!supervisor.play(plan, joins(None)).await);
        let configs = launcher.configs();
        assert_eq!(
            configs[1].arguments,
            strings(&[
                "--config",
                "/own/retroarch.cfg",
                "-L",
                "/cores/mgba_libretro.dylib",
                "--appendconfig",
                &network,
                &output
            ])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn link_times_out_and_stops_what_it_started() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, Duration::from_secs(5), &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        // Paused time: the runtime idles, the clock jumps to the link timeout and the wait fails.
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: NO_ANSWER.to_string()
            }
        );
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
    }

    #[tokio::test]
    async fn retro_arch_closing_while_linking_fails_the_link() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[1].finish();
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: RETROARCH_CLOSED.to_string()
            }
        );
    }

    #[tokio::test]
    async fn refused_join_leaves_the_game_running() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move {
                s.play(plan(Os::Linux), joins(Some("Couldn't reach that room.")))
                    .await
            }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps(),
            vec![
                StepState::Done,
                StepState::Done,
                StepState::Done,
                StepState::Failed {
                    message: "Couldn't reach that room.".to_string()
                }
            ]
        );
        assert!(supervisor.is_running());
    }

    #[tokio::test]
    async fn playing_again_stops_the_old_game() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let first = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(first.await.unwrap());
        let old: Vec<_> = launcher.channels()[1..=3].to_vec();
        let second = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 8).await;
        assert!(old.iter().all(|c| c.is_stopped()));
        launcher.channels()[7].push("Running handler for Pokemon Emerald");
        assert!(second.await.unwrap());
        assert!(!launcher.channels()[5..=7].iter().any(|c| c.is_stopped()));
    }

    #[tokio::test]
    async fn stop_during_patching_ends_the_run() {
        let launcher = FakeLauncher::new(); // the patch run never answers
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 1).await;
        supervisor.stop();
        assert!(launcher.channels()[0].is_stopped());
        launcher.channels()[0].finish(); // what a real process does once stopped
        assert!(!run.await.unwrap());
    }

    #[tokio::test]
    async fn macos_starts_retro_arch_through_launch_services() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let plan = plan(Os::MacOs);
        let (output, network) = (path_string(&plan.output), path_string(&plan.network_config));
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());

        let retroarch = &launcher.configs()[1];
        assert_eq!(retroarch.executable, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            retroarch.arguments,
            strings(&[
                "-W",
                "-n",
                "-a",
                "/Applications/RetroArch.app",
                "--args",
                "-L",
                "/cores/mgba_libretro.dylib",
                "--appendconfig",
                &network,
                &output
            ])
        );
        supervisor.stop();
    }

    #[tokio::test]
    async fn stop_quits_a_retro_arch_this_run_launched() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        supervisor.stop();
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn stop_during_patching_does_not_quit_retro_arch() {
        let launcher = FakeLauncher::new(); // the patch run never answers
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 1).await;
        supervisor.stop();
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        launcher.channels()[0].finish();
        assert!(!run.await.unwrap());
    }

    #[tokio::test]
    async fn retro_arch_that_quit_by_itself_is_not_asked_to_quit_on_stop() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());
        // RetroArch exits on its own after the game is linked.
        launcher.channels()[1].finish();
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        supervisor.stop();
        assert_eq!(quits.load(Ordering::SeqCst), 0);
    }

    /// Plays until the game is linked and joined; returns the run's task result.
    async fn linked(supervisor: &Arc<PlaySupervisor>, launcher: &FakeLauncher, plan: PlayPlan) {
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        let before = launcher.launches();
        wait_for_launches(launcher, before + 4).await;
        launcher.channels()[before + 3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn retro_arch_closed_after_the_link_ends_the_run() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, plan(Os::Linux)).await;
        assert!(!supervisor.retroarch_closed());

        launcher.channels()[1].finish(); // the player quits RetroArch
        settle().await;
        assert!(supervisor.retroarch_closed());
        assert!(launcher.channels()[2..=3].iter().all(|c| c.is_stopped()));
        assert!(!supervisor.is_running());
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        // The steps stay as they were, so the screen can show the run that ended.
        assert_eq!(supervisor.steps(), vec![StepState::Done; 4]);

        // Playing again starts over.
        linked(&supervisor, &launcher, plan(Os::Linux)).await;
        assert!(!supervisor.retroarch_closed());
    }

    #[tokio::test]
    async fn password_reaches_the_client_by_environment_and_the_join() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = plan(Os::Linux);
        plan.password = "hunter2".into();
        let joined = Arc::new(Mutex::new(None));
        let seen = joined.clone();
        let join: JoinFn = Box::new(move |_, _, password| {
            *seen.lock().unwrap() = Some(password);
            Box::pin(async { None })
        });
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, join).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Pokemon Emerald");
        assert!(run.await.unwrap());
        assert_eq!(*joined.lock().unwrap(), Some(Some("hunter2".to_string())));
        let configs = launcher.configs();
        assert_eq!(
            configs[3].environment.get(PASSWORD_ENV).map(String::as_str),
            Some("hunter2")
        );
        // Never on a command line, and only the client gets it.
        assert!(
            configs
                .iter()
                .all(|c| !c.arguments.iter().any(|a| a.contains("hunter2")))
        );
        assert!(
            configs[..3]
                .iter()
                .all(|c| !c.environment.contains_key(PASSWORD_ENV))
        );
        supervisor.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn macos_stop_asks_again_until_retro_arch_quits() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, plan(Os::MacOs)).await;

        supervisor.stop(); // before RetroArch's command port listens: this QUIT is lost
        assert_eq!(quits.load(Ordering::SeqCst), 1);
        // Stopping `open -W` would not stop RetroArch, so the handle stays until RetroArch ends.
        assert!(!launcher.channels()[1].is_stopped());
        tokio::time::sleep(QUIT_RETRY * 2 + Duration::from_millis(1)).await;
        assert_eq!(quits.load(Ordering::SeqCst), 3);

        launcher.channels()[1].finish(); // the port listened and RetroArch quit
        settle().await;
        tokio::time::sleep(QUIT_RETRY * 3).await;
        assert_eq!(quits.load(Ordering::SeqCst), 3);
        assert!(launcher.channels()[1].is_stopped());
    }

    #[tokio::test(start_paused = true)]
    async fn macos_stop_gives_up_after_the_bound() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, plan(Os::MacOs)).await;

        supervisor.stop();
        tokio::time::sleep(QUIT_TIMEOUT + QUIT_RETRY).await;
        assert!(launcher.channels()[1].is_stopped());
        let sent = quits.load(Ordering::SeqCst);
        assert!(sent > 1 && sent <= 1 + (QUIT_TIMEOUT.as_secs() as usize));
        tokio::time::sleep(QUIT_TIMEOUT).await;
        assert_eq!(quits.load(Ordering::SeqCst), sent);
    }

    #[tokio::test(start_paused = true)]
    async fn macos_play_again_waits_for_the_old_retro_arch_to_quit() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, plan(Os::MacOs)).await;

        let second = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::MacOs), joins(None)).await }
        });
        wait_for_launches(&launcher, 5).await; // the new patch run
        tokio::time::sleep(QUIT_RETRY / 2).await;
        assert_eq!(
            launcher.launches(),
            5,
            "opened RetroArch while the old one was quitting"
        );
        launcher.channels()[1].finish();
        wait_for_launches(&launcher, 8).await;
        launcher.channels()[7].push("Running handler for Pokemon Emerald");
        assert!(second.await.unwrap());
        supervisor.stop();
    }

    #[tokio::test(start_paused = true)]
    async fn macos_retro_arch_opened_after_stop_is_still_asked_until_it_quits() {
        let launcher = FakeLauncher::new();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        supervisor.stop(); // the run that began at generation 0 is stale
        let result = supervisor.start(
            &config("/usr/bin/open", &[]),
            RETROARCH_CLOSED,
            0,
            None,
            Some(Os::MacOs),
            None,
        );
        assert!(result.is_err());
        assert!(!launcher.channels()[0].is_stopped());
        tokio::time::sleep(QUIT_RETRY + Duration::from_millis(1)).await;
        assert_eq!(quits.load(Ordering::SeqCst), 2);
        launcher.channels()[0].finish();
        settle().await;
        assert!(launcher.channels()[0].is_stopped());
    }

    #[tokio::test]
    async fn child_launched_after_stop_is_stopped() {
        let launcher = FakeLauncher::new();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        supervisor.stop(); // generation is now 1, so a run that began at 0 is stale
        let result = supervisor.start(
            &config("/retroarch", &[]),
            RETROARCH_CLOSED,
            0,
            None,
            Some(Os::Linux),
            None,
        );
        assert!(result.is_err());
        assert!(launcher.channels()[0].is_stopped());
        assert_eq!(quits.load(Ordering::SeqCst), 1);
        assert!(!supervisor.is_running());
    }
    // own-clients:
    #[tokio::test(start_paused = true)]
    async fn own_client_game_starts_without_the_bridge() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = plan(Os::Linux);
        plan.own_game = Some("Links Awakening DX".into());
        let (address, player, output) = (
            plan.address.clone(),
            plan.player_name.clone(),
            path_string(&plan.output),
        );
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 3).await;
        launcher.channels()[2].push("Running handler for Links Awakening DX");
        assert!(run.await.unwrap());
        assert_eq!(launcher.launches(), 3);
        assert_eq!(supervisor.steps(), vec![StepState::Done; 4]);
        let configs = launcher.configs();
        assert_eq!(
            configs[2].arguments,
            strings(&[
                "/h/play.py",
                "own",
                "Links Awakening DX",
                &address,
                &player,
                &output
            ])
        );
        assert!(!launcher.channels()[1..].iter().any(|c| c.is_stopped()));

        supervisor.stop();
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
    }

    // own-clients:
    #[tokio::test(start_paused = true)]
    async fn own_client_closing_before_the_link_fails_the_link() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = plan(Os::Linux);
        plan.own_game = Some("Links Awakening DX".into());
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 3).await;
        launcher.channels()[2].finish();
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: CLIENT_CLOSED.to_string()
            }
        );
        assert!(launcher.channels()[1].is_stopped());
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    // own-clients:
    #[tokio::test(start_paused = true)]
    async fn stop_while_an_own_client_waits_for_the_link_stops_it() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = plan(Os::Linux);
        plan.own_game = Some("MegaMan Battle Network 3".into());
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 3).await;
        supervisor.stop();
        assert!(launcher.channels()[2].is_stopped());
        assert!(!run.await.unwrap());
    }

    // own-clients: rom-games: the bytes are today's for Gauntlet Legends, from its file in games/.
    #[tokio::test]
    async fn network_config_names_core_options_only_for_a_game_that_sets_them() {
        let quits = Arc::new(AtomicUsize::new(0));
        let launcher = FakeLauncher::new();
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);

        let mut gauntlet = plan(Os::Linux);
        gauntlet.own_game = Some("Gauntlet Legends".into());
        gauntlet.core_options = crate::game_files::core_options("Gauntlet Legends");
        let options = gauntlet.network_config.with_file_name("core-options.cfg");
        supervisor.open_retroarch(&gauntlet, 0).unwrap();
        let written = std::fs::read_to_string(&gauntlet.network_config).unwrap();
        assert_eq!(
            written,
            format!(
                "{NETWORK_CONFIG}global_core_options = \"true\"\ncore_options_path = \"{}\"\n",
                path_string(&options)
            )
        );
        assert_eq!(
            std::fs::read_to_string(&options).unwrap(),
            "mupen64plus-CountPerOp = \"1\"\n"
        );

        let mut other_own = plan(Os::Linux);
        other_own.own_game = Some("Links Awakening DX".into());
        supervisor.open_retroarch(&other_own, 0).unwrap();
        assert_eq!(
            std::fs::read_to_string(&other_own.network_config).unwrap(),
            NETWORK_CONFIG
        );
        assert!(
            !other_own
                .network_config
                .with_file_name("core-options.cfg")
                .exists()
        );

        let bridge = plan(Os::Linux);
        supervisor.open_retroarch(&bridge, 0).unwrap();
        assert_eq!(
            std::fs::read_to_string(&bridge.network_config).unwrap(),
            NETWORK_CONFIG
        );
        assert!(
            !bridge
                .network_config
                .with_file_name("core-options.cfg")
                .exists()
        );
        supervisor.stop();
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_happy_path_links_through_sni_then_joins() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let plan = sni_plan(free_port());
        let address = plan.address.clone();
        let joined = Arc::new(Mutex::new(None));
        let seen = joined.clone();
        let join: JoinFn = Box::new(move |address, player, _| {
            *seen.lock().unwrap() = Some((address, player));
            Box::pin(async { None })
        });
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, join).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Super Metroid");
        assert!(run.await.unwrap());
        assert_eq!(supervisor.steps(), vec![StepState::Done; 4]);
        assert_eq!(
            *joined.lock().unwrap(),
            Some((address.clone(), "Bridge".to_string()))
        );

        let configs = launcher.configs();
        assert_eq!(configs[2].executable, PathBuf::from("/sni/sni"));
        assert_eq!(configs[2].arguments, Vec::<String>::new());
        assert_eq!(
            configs[3].arguments,
            strings(&["/h/play.py", "sni-client", &address])
        );
        assert!(!launcher.channels()[1..].iter().any(|c| c.is_stopped()));
        supervisor.stop();
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
    }

    // snes-sni: the Play screen can start an SNES game before the Library's start downloaded SNI.
    #[tokio::test]
    async fn sni_not_installed_says_to_start_from_your_games() {
        let launcher = patching_launcher();
        launcher.missing_on(2); // patch, RetroArch, then SNI
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        assert!(!supervisor.play(sni_plan(free_port()), joins(None)).await);
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: SNI_MISSING.to_string()
            }
        );
        assert_eq!(launcher.launches(), 2, "no client starts without SNI");
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_port_in_use_fails_the_link_and_starts_no_sni_or_client() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(!supervisor.play(sni_plan(port), joins(None)).await);
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: SNI_BUSY.to_string()
            }
        );
        // Only the patch run and RetroArch launched.
        assert_eq!(launcher.launches(), 2);
        assert!(launcher.channels()[1].is_stopped());
        assert_eq!(quits.load(Ordering::SeqCst), 1);
        drop(listener);
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_closing_before_the_link_fails_the_link() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(sni_plan(free_port()), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[2].finish();
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: SNI_CLOSED.to_string()
            }
        );
        assert!(launcher.channels()[3].is_stopped());
    }

    // snes-sni:
    #[tokio::test(start_paused = true)]
    async fn sni_link_times_out_and_stops_sni_and_the_client() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, Duration::from_secs(5), &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(sni_plan(free_port()), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: SNI_NO_ANSWER.to_string()
            }
        );
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_stop_after_the_link_stops_sni_and_the_client() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, sni_plan(free_port())).await;
        assert!(!launcher.channels()[2..=3].iter().any(|c| c.is_stopped()));
        supervisor.stop();
        assert!(launcher.channels()[2..=3].iter().all(|c| c.is_stopped()));
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_retro_arch_closed_after_the_link_stops_sni_and_the_client() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, sni_plan(free_port())).await;
        launcher.channels()[1].finish(); // the player quits RetroArch
        settle().await;
        assert!(supervisor.retroarch_closed());
        assert!(launcher.channels()[2..=3].iter().all(|c| c.is_stopped()));
        assert!(!supervisor.is_running());
    }

    // snes-sni:
    #[tokio::test]
    async fn sni_password_reaches_only_the_client() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = sni_plan(free_port());
        plan.password = "hunter2".into();
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].push("Running handler for Super Metroid");
        assert!(run.await.unwrap());
        let configs = launcher.configs();
        assert_eq!(
            configs[3].environment.get(PASSWORD_ENV).map(String::as_str),
            Some("hunter2")
        );
        assert!(
            configs
                .iter()
                .all(|c| !c.arguments.iter().any(|a| a.contains("hunter2")))
        );
        assert!(
            configs[..3]
                .iter()
                .all(|c| !c.environment.contains_key(PASSWORD_ENV))
        );
        supervisor.stop();
    }

    // evermore:
    #[tokio::test]
    async fn native_client_runs_beside_sni_and_links_on_its_ready_line() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(native_plan(), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        let configs = launcher.configs();
        assert_eq!(configs[2].executable, PathBuf::from("/sni/sni"));
        assert_eq!(
            configs[3].executable,
            PathBuf::from("/rt/soeclient/soeclient")
        );
        assert_eq!(configs[3].arguments, Vec::<String>::new());
        // The client takes its commands on stdin and gets the room at once.
        assert_eq!(
            launcher.channels()[3].sent(),
            strings(&["/connect 127.0.0.1:38281"])
        );
        launcher.channels()[3].push("Connecting to SNES...");
        settle().await;
        assert_eq!(supervisor.steps()[2], StepState::Running);
        launcher.channels()[3].push("pallago: the game is running");
        assert!(run.await.unwrap());
        assert_eq!(supervisor.steps(), vec![StepState::Done; 4]);
        assert!(!launcher.channels()[1..].iter().any(|c| c.is_stopped()));
        supervisor.stop();
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    // evermore: the password goes only to the client's stdin, and only when it asks; otherwise the
    // client would send it to the room as a chat message.
    #[tokio::test]
    async fn native_client_gets_the_password_only_after_its_prompt() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        let mut plan = native_plan();
        plan.password = "hunter2".into();
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan, joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        let client = launcher.channels()[3].clone();
        client.push("pallago: the game is running");
        assert!(run.await.unwrap());
        assert_eq!(client.sent(), strings(&["/connect 127.0.0.1:38281"]));
        client.push("Enter Password");
        settle().await;
        assert_eq!(
            client.sent(),
            strings(&["/connect 127.0.0.1:38281", "/pallago-password hunter2"])
        );
        client.push("Enter Password"); // asked again after a reconnect
        settle().await;
        assert_eq!(client.sent().len(), 3);
        let configs = launcher.configs();
        assert!(
            configs
                .iter()
                .all(|c| !c.environment.contains_key(PASSWORD_ENV)
                    && !c.arguments.iter().any(|a| a.contains("hunter2")))
        );
        supervisor.stop();
    }

    // evermore: a line ends a command, so a newline in the address or password would add commands of
    // its own; the client is never started with one.
    #[tokio::test]
    async fn native_client_refuses_control_characters_in_address_or_password() {
        for (address, password) in [
            ("127.0.0.1:38281\n/disconnect", ""),
            ("127.0.0.1:38281", "hunter2\nhello room"),
            ("127.0.0.1:38281", "tab\there"),
        ] {
            let launcher = patching_launcher();
            let quits = Arc::new(AtomicUsize::new(0));
            let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
            let mut plan = native_plan();
            plan.address = address.into();
            plan.password = password.into();
            assert!(!supervisor.play(plan, joins(None)).await);
            assert_eq!(
                supervisor.steps()[2],
                StepState::Failed {
                    message: CONTROL_CHARACTER.to_string()
                }
            );
            assert_eq!(launcher.launches(), 2, "neither SNI nor the client starts");
        }
    }

    // evermore: a room without a password sends nothing at the prompt.
    #[tokio::test]
    async fn native_client_without_a_password_answers_no_prompt() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked_native(&supervisor, &launcher).await;
        launcher.channels()[3].push("Enter Password");
        settle().await;
        assert_eq!(
            launcher.channels()[3].sent(),
            strings(&["/connect 127.0.0.1:38281"])
        );
        supervisor.stop();
    }

    async fn linked_native(supervisor: &Arc<PlaySupervisor>, launcher: &FakeLauncher) {
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(native_plan(), joins(None)).await }
        });
        wait_for_launches(launcher, 4).await;
        launcher.channels()[3].push("pallago: the game is running");
        assert!(run.await.unwrap());
    }

    // evermore: SNI's rules hold for a native client too.
    #[tokio::test]
    async fn native_client_needs_sni_installed_and_its_port_free() {
        let launcher = patching_launcher();
        launcher.missing_on(2); // patch, RetroArch, then SNI
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        assert!(!supervisor.play(native_plan(), joins(None)).await);
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: SNI_MISSING.to_string()
            }
        );
        assert_eq!(launcher.launches(), 2, "no client starts without SNI");

        let launcher = patching_launcher();
        let again = self::supervisor(&launcher, LINK_TIMEOUT, &quits);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut plan = native_plan();
        plan.sni_port = listener.local_addr().unwrap().port();
        assert!(!again.play(plan, joins(None)).await);
        assert_eq!(
            again.steps()[2],
            StepState::Failed {
                message: SNI_BUSY.to_string()
            }
        );
        assert_eq!(launcher.launches(), 2);
        drop(listener);
    }

    // evermore: a dev checkout that never built the client is told how to build it.
    #[tokio::test]
    async fn a_missing_native_client_gives_its_hint_only_when_it_has_one() {
        for (hint, expected) in [
            (Some("hint"), "hint"),
            (None, "Couldn't start the game link"),
        ] {
            let launcher = patching_launcher();
            launcher.missing_on(3); // patch, RetroArch, SNI, then the client
            let quits = Arc::new(AtomicUsize::new(0));
            let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
            let mut plan = native_plan();
            plan.native_client.as_mut().unwrap().missing_hint = hint.map(String::from);
            assert!(!supervisor.play(plan, joins(None)).await);
            let StepState::Failed { message } = &supervisor.steps()[2] else {
                panic!("the link step fails");
            };
            assert!(message.starts_with(expected), "{message}");
        }
    }

    // evermore:
    #[tokio::test(start_paused = true)]
    async fn native_client_closing_or_never_ready_fails_the_link() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, Duration::from_secs(5), &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(native_plan(), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        launcher.channels()[3].finish();
        assert!(!run.await.unwrap());
        assert_eq!(
            supervisor.steps()[2],
            StepState::Failed {
                message: CLIENT_CLOSED.to_string()
            }
        );
        assert!(launcher.channels()[2].is_stopped(), "SNI stops with it");

        let launcher = patching_launcher();
        let again = self::supervisor(&launcher, Duration::from_secs(5), &quits);
        assert!(!again.play(native_plan(), joins(None)).await);
        assert_eq!(
            again.steps()[2],
            StepState::Failed {
                message: SNI_NO_ANSWER.to_string()
            }
        );
        assert!(launcher.channels()[1..].iter().all(|c| c.is_stopped()));
    }

    #[tokio::test]
    async fn running_patch_is_the_patch_while_the_game_runs() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        assert_eq!(supervisor.running_patch(), None);
        let plan = plan(Os::Linux);
        let patch = plan.patch.clone();
        linked(&supervisor, &launcher, plan).await;
        assert_eq!(supervisor.running_patch(), Some(patch.clone()));

        supervisor.stop();
        assert_eq!(supervisor.running_patch(), None);
        linked(&supervisor, &launcher, self::plan(Os::Linux)).await;
        assert_eq!(supervisor.running_patch(), Some(patch));
    }

    #[tokio::test]
    async fn running_patch_ends_when_retro_arch_closes() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        linked(&supervisor, &launcher, plan(Os::Linux)).await;
        launcher.channels()[1].finish(); // the player quits RetroArch
        settle().await;
        assert_eq!(supervisor.running_patch(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn running_patch_is_none_after_a_failed_link() {
        let launcher = patching_launcher();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, Duration::from_secs(5), &quits);
        let run = tokio::spawn({
            let s = supervisor.clone();
            async move { s.play(plan(Os::Linux), joins(None)).await }
        });
        wait_for_launches(&launcher, 4).await;
        assert!(!run.await.unwrap());
        assert_eq!(supervisor.running_patch(), None);
    }
}
