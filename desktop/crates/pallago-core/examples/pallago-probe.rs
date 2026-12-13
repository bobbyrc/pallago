//! Joins a room as a tracker and prints each session change as one line of JSON, like Swift's
//! `--probe`. Use it to check the core against a real room (`mise run room`).
//!
//! Usage: `cargo run --example pallago-probe -- <address> <slot> [password] [--seconds N]`

use pallago_core::api::{Backend, ConnectionStatus, Event, EventSink, SessionView};
use pallago_core::app::{App, AppOptions};
use pallago_core::seams::{HelperConfig, Os};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const USAGE: &str = "usage: pallago-probe <address> <slot> [password] [--seconds N]";

/// Prints each session snapshot that differs from the one before.
#[derive(Default)]
struct Printer {
    last: Mutex<Option<String>>,
    /// Set once stdout can't be written: the exit status the probe should finish with.
    stdout_gone: Mutex<Option<i32>>,
}

impl EventSink for Printer {
    fn emit(&self, event: Event) {
        let Event::Session(view) = event else { return };
        if let Err(error) = print_if_changed(&self.last, &view) {
            // A closed pipe (`| head -1`) means the reader is done, so that is a clean exit.
            let code = if error.kind() == ErrorKind::BrokenPipe {
                0
            } else {
                eprintln!("pallago-probe: {error}");
                1
            };
            lock(&self.stdout_gone).get_or_insert(code);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes with `writeln!`, not `println!`, which panics when stdout is closed.
fn print_if_changed(last: &Mutex<Option<String>>, view: &SessionView) -> std::io::Result<()> {
    let Ok(line) = serde_json::to_string(view) else {
        return Ok(());
    };
    let mut last = lock(last);
    if last.as_deref() != Some(line.as_str()) {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{line}")?;
        out.flush()?;
        *last = Some(line);
    }
    Ok(())
}

fn usage_exit() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(64);
}

/// Shuts the app down, removes its folder and exits with `code`.
fn finish(app: &App, folder: &std::path::Path, code: i32) -> ! {
    app.shutdown();
    let _ = std::fs::remove_dir_all(folder);
    std::process::exit(code);
}

#[tokio::main]
async fn main() {
    let mut positional = Vec::new();
    let mut seconds: Option<u64> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--seconds" {
            match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => seconds = Some(n),
                None => usage_exit(),
            }
        } else {
            positional.push(arg);
        }
    }
    if !(2..=3).contains(&positional.len()) {
        usage_exit();
    }
    let password = positional.get(2).cloned();
    let slot = positional.swap_remove(1);
    let address = positional.swap_remove(0);

    let folder: PathBuf =
        std::env::temp_dir().join(format!("pallago-probe-{}", uuid::Uuid::new_v4()));
    let environment: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    let helper = HelperConfig::development(Os::current(), &HelperConfig::repo_root(), &environment);
    if helper.is_none() {
        eprintln!(
            "note: the availability helper isn't installed (mise run setup); availability stays off"
        );
    }
    let printer = Arc::new(Printer::default());
    let app = App::new(AppOptions {
        data_dir: folder.clone(),
        helper,
        sink: printer.clone(),
    });
    app.join(address, slot, password).await;

    let deadline = async {
        match seconds {
            Some(n) => tokio::time::sleep(Duration::from_secs(n)).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => finish(&app, &folder, 0),
            _ = &mut deadline => finish(&app, &folder, 0),
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                // Copied out first: `finish` emits again, and that takes this lock.
                let stdout_gone = *lock(&printer.stdout_gone);
                if let Some(code) = stdout_gone {
                    finish(&app, &folder, code);
                }
                if let ConnectionStatus::Refused { message } = app.session().await.status {
                    eprintln!("{message}");
                    finish(&app, &folder, 1);
                }
            }
        }
    }
}
