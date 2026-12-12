//! Starts and owns the game's processes (RetroArch, the bridge, the game client) and stops them by
//! their own handles: on quit, or when the player starts a new game. One game at a time (the former Swift
//! `PlaySupervisor`).

use crate::api::{LaunchStepView, StepState};
use crate::platform;
use crate::play_checklist::play_script_error;
use crate::seams::{BoxFuture, HelperChannel, HelperConfig, Launcher, Notify, Os};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long RetroArch may take to answer the bridge before the link fails.
pub const LINK_TIMEOUT: Duration = Duration::from_secs(90);

/// RetroArch only listens for the bridge with network commands on; written to its own file so the
/// player's config is untouched.
pub const NETWORK_CONFIG: &str = "network_cmd_enable = \"true\"\nnetwork_cmd_port = \"55355\"\nconfig_save_on_exit = \"false\"\n";

/// The BizHawk client logs this once it has reached the game through the bridge and recognised the ROM.
pub const LINKED_MARKER: &str = "Running handler for";

const COULDNT_START_HELPER: &str = r#"{"error": "Pallago couldn't start its helper."}"#;
const RETROARCH_CLOSED: &str = "RetroArch closed before the game was linked.";
const BRIDGE_CLOSED: &str =
    "The link to RetroArch stopped. Another emulator link may be running; quit it and try again.";
const CLIENT_CLOSED: &str = "The game client stopped unexpectedly.";
const NO_ANSWER: &str =
    "RetroArch didn't answer. Check the game is running in RetroArch, then try again.";
const STOPPED: &str = "Stopped.";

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
}

/// Joins the room at (address, player name). `None` once joined, else the error to show.
pub type JoinFn = Box<dyn FnOnce(String, String) -> BoxFuture<'static, Option<String>> + Send>;

/// Asks RetroArch to quit. The real one is `platform::quit_retroarch`.
pub type QuitRetroArch = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    steps: Vec<StepState>,
    /// Every child started by the current run, RetroArch and the link processes included.
    running: Vec<Arc<dyn HelperChannel>>,
    patching: Option<Arc<dyn HelperChannel>>,
    /// Bumped by `stop`; readers and waits from an older run are ignored.
    generation: u64,
    /// The link step's wait: `Some(message)` is an error, `None` means linked.
    link_wait: Option<oneshot::Sender<Option<String>>>,
    /// This run started RetroArch, so `stop` must ask it to quit: on macOS it is not our child.
    retroarch_launched: bool,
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
        self.change(|s| s.steps = vec![StepState::Waiting; LaunchStep::ALL.len()]);

        self.set_step(LaunchStep::Patch, StepState::Running);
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
        if self.generation() != mine {
            return false;
        }
        self.set_step(LaunchStep::Patch, StepState::Done);

        self.set_step(LaunchStep::RetroArch, StepState::Running);
        if let Err(error) = self.open_retroarch(&plan, mine) {
            return self.fail(
                LaunchStep::RetroArch,
                format!("Couldn't open RetroArch: {error}"),
                mine,
            );
        }
        self.set_step(LaunchStep::RetroArch, StepState::Done);

        self.set_step(LaunchStep::Link, StepState::Running);
        let (wait, linked) = oneshot::channel();
        {
            let mut s = lock(&self.state);
            if s.generation != mine {
                return false;
            }
            s.link_wait = Some(wait);
        }
        let mut bridge = plan.bridge.clone();
        bridge
            .environment
            .insert("PYTHONUNBUFFERED".into(), "1".into()); // log lines must arrive as they happen
        let mut client = plan.play.clone();
        client
            .arguments
            .extend(["client".to_string(), plan.address.clone()]);
        client
            .environment
            .insert("PYTHONUNBUFFERED".into(), "1".into());
        let started = self
            .start(&bridge, BRIDGE_CLOSED, mine, false, false)
            .and_then(|()| self.start(&client, CLIENT_CLOSED, mine, true, false));
        if let Err(error) = started {
            return self.fail(
                LaunchStep::Link,
                format!("Couldn't start the game link: {error}"),
                mine,
            );
        }
        let weak = Arc::downgrade(self);
        let timeout = self.link_timeout;
        let deadline = tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            if let Some(me) = weak.upgrade() {
                me.resume_link(Some(NO_ANSWER.into()), mine);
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
        let join_error = join(plan.address.clone(), plan.player_name.clone()).await;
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
        let (wait, channels, quit) = {
            let mut s = lock(&self.state);
            s.generation += 1;
            let mut channels = std::mem::take(&mut s.running);
            channels.extend(s.patching.take());
            (
                s.link_wait.take(),
                channels,
                std::mem::take(&mut s.retroarch_launched),
            )
        };
        if let Some(wait) = wait {
            let _ = wait.send(Some(STOPPED.to_string()));
        }
        for channel in channels {
            channel.stop();
        }
        if quit {
            (self.quit_retroarch)();
        }
        (self.notify)();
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
        !lock(&self.state).running.is_empty()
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
        let (executable, arguments) = platform::retroarch_command(
            plan.os,
            &plan.retroarch,
            vec![
                "-L".to_string(),
                path_string(&plan.core),
                "--appendconfig".to_string(),
                path_string(&plan.network_config),
                path_string(&plan.output),
            ],
        );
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
        self.start(&config, RETROARCH_CLOSED, mine, false, true)
    }

    /// Launches one child and reports its end. With `watch_link`, a line with `LINKED_MARKER`
    /// resolves the link wait as linked. With `retroarch`, the child is RetroArch, which `stop`
    /// must quit. A child launched after `stop` is stopped at once and reported as an error.
    fn start(
        self: &Arc<Self>,
        config: &HelperConfig,
        exit: &str,
        mine: u64,
        watch_link: bool,
        retroarch: bool,
    ) -> io::Result<()> {
        let (channel, mut lines) = self.launch.launch(config)?;
        {
            let mut s = lock(&self.state);
            if s.generation != mine {
                drop(s);
                channel.stop();
                if retroarch {
                    (self.quit_retroarch)();
                }
                return Err(io::Error::other("stopped"));
            }
            s.running.push(channel);
            if retroarch {
                s.retroarch_launched = true;
            }
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        let exit = exit.to_string();
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                if let Some(me) = weak
                    .upgrade()
                    .filter(|_| watch_link && line.contains(LINKED_MARKER))
                {
                    me.resume_link(None, mine);
                }
            }
            // The process ended: an error while linking, ignored once linked or stopped.
            if let Some(me) = weak.upgrade() {
                if retroarch {
                    // RetroArch quit on its own, so a later Stop must not send QUIT to another one.
                    let mut s = lock(&me.state);
                    if s.generation == mine {
                        s.retroarch_launched = false;
                    }
                }
                me.resume_link(Some(exit), mine);
            }
        });
        Ok(())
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
        }
    }

    fn joins(answer: Option<&'static str>) -> JoinFn {
        Box::new(
            move |_: String, _: String| -> BoxFuture<'static, Option<String>> {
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
        let join: JoinFn = Box::new(move |address, player| {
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
        assert_eq!(args[2], strings(&["/b/bridge.py"]));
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

    #[tokio::test]
    async fn child_launched_after_stop_is_stopped() {
        let launcher = FakeLauncher::new();
        let quits = Arc::new(AtomicUsize::new(0));
        let supervisor = supervisor(&launcher, LINK_TIMEOUT, &quits);
        supervisor.stop(); // generation is now 1, so a run that began at 0 is stale
        let result = supervisor.start(&config("/retroarch", &[]), RETROARCH_CLOSED, 0, false, true);
        assert!(result.is_err());
        assert!(launcher.channels()[0].is_stopped());
        assert_eq!(quits.load(Ordering::SeqCst), 1);
        assert!(!supervisor.is_running());
    }
}
