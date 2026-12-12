//! The real child process behind `seams::Launcher` (Swift `HelperProcess` and `PlayProcess`).
//! Each child gets a stdin writer that never blocks the caller, and a stdout reader that hands
//! every line over as soon as it is written (issue #6).

use crate::seams::{HelperChannel, HelperClosed, HelperConfig, Launched, Launcher};
use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

/// Starts real child processes. Call it inside a tokio runtime: it spawns the reader, writer and
/// waiter tasks.
pub struct ProcessLauncher;

/// One reader serves both the availability helper and Play's RetroArch child.
pub type PlayProcess = ProcessLauncher;

impl Launcher for ProcessLauncher {
    fn launch(&self, config: &HelperConfig) -> io::Result<Launched> {
        let mut command = Command::new(&config.executable);
        command
            .args(&config.arguments)
            .current_dir(&config.working_directory)
            .env_clear()
            .envs(&config.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console window for the child

        let mut child = command.spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("the child has no stdout"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("the child has no stdin"))?;

        let (line_tx, lines) = mpsc::unbounded_channel();
        let (write_tx, write_rx) = mpsc::unbounded_channel();
        let (kill_tx, kill_rx) = oneshot::channel();
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                stopped: false,
                writes: Some(write_tx),
                kill: Some(kill_tx),
            }),
        });

        tokio::spawn(read_lines(stdout, line_tx));
        tokio::spawn(write_lines(stdin, write_rx, shared.clone()));
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                // A dropped sender also resolves this branch, so the child is killed then too.
                _ = kill_rx => {
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                }
            }
        });
        Ok((Arc::new(Running { shared }), lines))
    }
}

/// Sends each line as soon as it is read, and drops the sender at end of output so `recv` ends.
async fn read_lines(stdout: ChildStdout, tx: mpsc::UnboundedSender<String>) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.strip_suffix('\r').unwrap_or(&line).to_string();
        if tx.send(trimmed).is_err() {
            break;
        }
    }
}

/// Writes queued lines in order. A write error stops the channel; a stop closes `write_rx`.
async fn write_lines(
    mut stdin: ChildStdin,
    mut rx: mpsc::UnboundedReceiver<String>,
    shared: Arc<Shared>,
) {
    while let Some(line) = rx.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            shared.stop();
            return;
        }
    }
}

struct Inner {
    stopped: bool,
    /// Dropping this closes the child's stdin.
    writes: Option<mpsc::UnboundedSender<String>>,
    /// Firing (or dropping) this kills the child.
    kill: Option<oneshot::Sender<()>>,
}

struct Shared {
    inner: Mutex<Inner>,
}

impl Shared {
    /// Only the first call acts: marks stopped, closes stdin and kills the child.
    fn stop(&self) {
        let kill = {
            let mut inner = lock(&self.inner);
            if inner.stopped {
                return;
            }
            inner.stopped = true;
            inner.writes = None;
            inner.kill.take()
        };
        if let Some(kill) = kill {
            let _ = kill.send(());
        }
    }
}

/// The `HelperChannel` handed out for one child. Dropping it stops the child.
struct Running {
    shared: Arc<Shared>,
}

impl HelperChannel for Running {
    fn send(&self, line: &str) -> Result<(), HelperClosed> {
        let inner = lock(&self.shared.inner);
        if inner.stopped {
            return Err(HelperClosed);
        }
        let writes = inner.writes.as_ref().ok_or(HelperClosed)?;
        writes.send(format!("{line}\n")).map_err(|_| HelperClosed)
    }

    fn stop(&self) {
        self.shared.stop();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

/// Poisoning is ignored: the guarded state is plain flags and senders, always valid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::{HelperEvent, decode_helper_event};
    use crate::seams::Os;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    /// Runs `script` with the platform shell: `sh -c` on unix, `cmd /C` on Windows.
    fn shell(script: &str) -> HelperConfig {
        #[cfg(unix)]
        let (executable, arguments) = ("/bin/sh", vec!["-c".to_string(), script.to_string()]);
        #[cfg(windows)]
        let (executable, arguments) = ("cmd", vec!["/C".to_string(), script.to_string()]);
        // cmd needs SYSTEMROOT to start, so it is passed through with PATH.
        let environment = ["PATH", "SYSTEMROOT"]
            .iter()
            .filter_map(|key| {
                std::env::var(key)
                    .ok()
                    .map(|value| (key.to_string(), value))
            })
            .collect();
        HelperConfig {
            executable: PathBuf::from(executable),
            arguments,
            working_directory: std::env::temp_dir(),
            environment,
        }
    }

    /// A child that prints nothing and never reads its stdin.
    fn sleeping() -> HelperConfig {
        #[cfg(unix)]
        let script = "exec sleep 30"; // exec: the sleep itself holds stdout, so killing sh ends the output
        #[cfg(windows)]
        let script = "ping -n 31 127.0.0.1 > nul";
        shell(script)
    }

    #[tokio::test]
    async fn send_returns_promptly_when_helper_never_reads() {
        let (helper, mut lines) = ProcessLauncher.launch(&sleeping()).expect("launch");
        let line = "x".repeat(1 << 20);
        let started = Instant::now();
        helper.send(&line).expect("send");
        assert!(started.elapsed() < Duration::from_millis(500));
        helper.stop();
        let finished = tokio::time::timeout(Duration::from_secs(2), async {
            while lines.recv().await.is_some() {}
        })
        .await
        .is_ok();
        assert!(finished);
    }

    #[tokio::test]
    async fn send_after_stop_throws() {
        let (helper, _lines) = ProcessLauncher.launch(&sleeping()).expect("launch");
        helper.stop();
        assert_eq!(helper.send("x"), Err(HelperClosed));
    }

    // unix only: the script uses `sh`'s `read`. shortcut: the round trip needs no dev helper, but it is
    // gated on `helper/.dev` as the port plan requires.
    #[cfg(unix)]
    #[tokio::test]
    async fn real_process_round_trip() {
        let inherited: BTreeMap<String, String> = std::env::vars().collect();
        if HelperConfig::development(Os::current(), &HelperConfig::repo_root(), &inherited)
            .is_none()
        {
            eprintln!("skipped: helper/.dev not set up (run mise run setup)");
            return;
        }
        #[cfg(unix)]
        let script = r#"read l; echo '{"event":"available","locations":[3]}'; read l"#;
        #[cfg(windows)]
        let script = "set /p l= & echo {\"event\":\"available\",\"locations\":[3]} & set /p l=";
        let (channel, mut lines) = ProcessLauncher.launch(&shell(script)).expect("launch");
        channel.send("hello").expect("send");
        let first = lines.recv().await;
        assert_eq!(
            first.as_deref().and_then(decode_helper_event),
            Some(HelperEvent::Available(BTreeSet::from([3])))
        );
        channel.stop();
        assert_eq!(lines.recv().await, None);
    }

    #[tokio::test]
    async fn line_arrives_before_child_exits() {
        #[cfg(unix)]
        let script = "echo ready; exec sleep 5";
        #[cfg(windows)]
        let script = "echo ready & ping -n 6 127.0.0.1 > nul";
        let (channel, mut lines) = ProcessLauncher.launch(&shell(script)).expect("launch");
        // The line must arrive while the child is still sleeping, not when it exits.
        let first = tokio::time::timeout(Duration::from_secs(3), lines.recv()).await;
        assert_eq!(first, Ok(Some("ready".to_string())));
        channel.stop();
        let end = tokio::time::timeout(Duration::from_secs(5), lines.recv()).await;
        assert_eq!(end, Ok(None));
    }
}
