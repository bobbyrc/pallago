//! The seams between the logic and the outside world: processes, WebSockets, HTTP and the OS.
//! Each has a real implementation in its module and a fake in `testing`. FROZEN for wave 1's
//! units: change a signature here only through the core stream's plan.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Called after any change to shared state, never while a lock is held. `App` turns it into an
/// `Event` snapshot.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// A notify that does nothing, for code and tests that don't watch.
pub fn no_notify() -> Notify {
    Arc::new(|| {})
}

// ---------- Child processes ----------

/// A child's stdout, one line at a time (without the "\n"), each delivered as soon as it is
/// written. `recv()` returns `None` once the child has exited and its output is drained.
pub type Lines = tokio::sync::mpsc::UnboundedReceiver<String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelperClosed;

impl std::fmt::Display for HelperClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the helper has stopped")
    }
}

impl std::error::Error for HelperClosed {}

/// One running child process (the former Swift `HelperChannel`).
pub trait HelperChannel: Send + Sync {
    /// Queues `line` plus "\n" for the child's stdin and returns at once, even when the child
    /// never reads. Fails once `stop` has been called.
    fn send(&self, line: &str) -> Result<(), HelperClosed>;
    /// Terminates the child by its own handle and closes stdin. Safe to call more than once.
    fn stop(&self);
}

/// What a launch returns: the channel and its stdout lines.
pub type Launched = (Arc<dyn HelperChannel>, Lines);

/// How to start one child process (the former Swift `HelperConfig`). Its functions live in `helper`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperConfig {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
    pub environment: BTreeMap<String, String>,
}

/// Starts child processes. The real one is `process::ProcessLauncher`.
pub trait Launcher: Send + Sync {
    fn launch(&self, config: &HelperConfig) -> io::Result<Launched>;
}

// ---------- WebSocket ----------

/// One WebSocket connection (the former Swift `Transport`).
pub trait Transport: Send + Sync {
    fn send(&self, text: String) -> BoxFuture<'_, io::Result<()>>;
    /// The next text frame. Errors once the socket has closed, including after `close`.
    fn receive(&self) -> BoxFuture<'_, io::Result<String>>;
    /// Closes the socket; a pending `receive` must then return an error promptly.
    fn close(&self);
}

/// Opens WebSocket connections. `url` is "ws://host:port" or "wss://host:port".
pub trait Connector: Send + Sync {
    fn connect(&self, url: String) -> BoxFuture<'static, io::Result<Arc<dyn Transport>>>;
}

// ---------- HTTP ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The site couldn't be reached: no network, DNS, refused, timed out.
    Offline,
    /// Anything else that went wrong in the exchange.
    BadResponse,
}

/// HTTP GET. The real one is `room_link::HttpFetch`.
pub trait Fetch: Send + Sync {
    /// The status code and body of a GET, following redirects.
    fn get(&self, url: String) -> BoxFuture<'_, Result<(u16, Vec<u8>), FetchError>>;

    // runfix-setup:
    /// The same GET, calling `got` with the bytes received so far as the body arrives. By
    /// default `got` hears once, when the whole body is in.
    fn get_counting<'a>(
        &'a self,
        url: String,
        got: &'a (dyn Fn(u64) + Send + Sync),
    ) -> BoxFuture<'a, Result<(u16, Vec<u8>), FetchError>> {
        Box::pin(async move {
            let answer = self.get(url).await;
            if let Ok((_, body)) = &answer {
                got(body.len() as u64);
            }
            answer
        })
    }
}

// ---------- The OS ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }

    /// How plain sentences name the computer: "this Mac" on macOS, as the former Swift app did.
    pub fn this_machine(self) -> &'static str {
        match self {
            Os::MacOs => "this Mac",
            _ => "this computer",
        }
    }
}

// overlay:
// ---------- The overlay's page files ----------

/// The overlay's page files as the app bundles them: `overlay.html` and `assets/…`. The real one
/// is Tauri's asset resolver; the server never reads files the app writes.
pub trait OverlayAssets: Send + Sync {
    /// The file's bytes and MIME type; None when there is no such file.
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)>;
}

// twitch:
// ---------- HTTP with a method, headers and a body ----------

/// One HTTP request. `Debug` names the headers but never prints their values or the body, which
/// may hold a token.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// "GET", "POST" or "PATCH".
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Already encoded; the matching Content-Type is in `headers`.
    pub body: Option<String>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(n, _)| n.as_str()).collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &names)
            .finish_non_exhaustive()
    }
}

/// The status code and body of a response. Not `Debug`: a body may hold a token.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// HTTP with any method. The real one is `twitch_net::ReqwestHttp`.
pub trait Http: Send + Sync {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, FetchError>>;
}

// ---------- The OS keychain ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeychainError {
    /// There is no keychain to use, e.g. a Linux desktop with no Secret Service.
    Unavailable,
    /// The keychain refused or failed this one operation.
    Failed,
}

/// Secrets kept in the OS keychain, by key. The real one is `twitch_net::OsKeychain`. Calls may
/// block (a keychain prompt), so async callers run them in `spawn_blocking`.
pub trait Keychain: Send + Sync {
    /// None when nothing is stored under `key`.
    fn get(&self, key: &str) -> Result<Option<String>, KeychainError>;
    fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError>;
    /// Deleting a missing key succeeds.
    fn delete(&self, key: &str) -> Result<(), KeychainError>;
}
