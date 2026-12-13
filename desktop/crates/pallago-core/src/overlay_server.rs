//! The overlay's web server: serves the four widget pages and the live feed to OBS, on
//! 127.0.0.1 only. Plain HTTP/1.1 written by hand, because it answers GETs and nothing else:
//! `/overlay/<widget>` and its `/overlay/assets/…`, and `/feed`, a server-sent-events stream (one
//! long response a browser reads event by event and reopens on its own). It checks the `Host`
//! header so a website can't reach it through a DNS trick, and sends no CORS headers, so other
//! pages in a browser can't read the feed.

use crate::seams::OverlayAssets;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};

/// The port OBS URLs use unless the streamer picks another.
pub const DEFAULT_PORT: u16 = 38291;
pub const WIDGETS: [&str; 4] = ["cards", "map", "stuck", "recap"];
/// The longest request head read; anything longer is dropped.
const MAX_HEAD: usize = 16 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Frames a slow page may fall behind before it gets a fresh snapshot instead.
const BACKLOG: usize = 256;
const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'";

/// The current snapshot as one SSE frame, for each page that connects.
pub type SnapshotFrame = Arc<dyn Fn() -> String + Send + Sync>;

/// A running server. Stops when `stop` is called or it is dropped.
pub struct OverlayServer {
    port: u16,
    frames: broadcast::Sender<Arc<str>>,
    stop: watch::Sender<bool>,
    /// The accept loop, which owns the listener.
    accept: Option<tokio::task::JoinHandle<()>>,
}

/// Plain words for a port that can't be opened.
pub fn bind_error(port: u16, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::AddrInUse {
        format!(
            "Port {port} is already in use by another program. Pick another port, like {}.",
            port.wrapping_add(1).max(1024)
        )
    } else {
        format!("Pallago couldn't open port {port} for the overlay ({error}).")
    }
}

impl OverlayServer {
    /// Listens on 127.0.0.1:`port` (0 picks a free one, for tests). Must be called inside a tokio
    /// runtime. Err is one plain sentence.
    pub fn start(
        port: u16,
        assets: Arc<dyn OverlayAssets>,
        snapshot: SnapshotFrame,
    ) -> Result<OverlayServer, String> {
        let listener = std::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .and_then(TcpListener::from_std)
            .map_err(|e| bind_error(port, &e))?;
        let port = listener
            .local_addr()
            .map_err(|e| bind_error(port, &e))?
            .port();
        let (frames, _) = broadcast::channel(BACKLOG);
        let (stop, stopped) = watch::channel(false);
        let site = Arc::new(Site {
            port,
            assets,
            snapshot,
        });
        let sender = frames.clone();
        let mut stop_accept = stopped.clone();
        let accept = tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = stop_accept.changed() => return,
                    accepted = listener.accept() => accepted,
                };
                let Ok((stream, _)) = accepted else { continue };
                // Subscribed before the snapshot is taken, so no event falls between them.
                let events = sender.subscribe();
                let (site, mut stop) = (site.clone(), stopped.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = stop.changed() => {}
                        _ = site.serve(stream, events) => {}
                    }
                });
            }
        });
        Ok(OverlayServer {
            port,
            frames,
            stop,
            accept: Some(accept),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Sends one SSE frame to every open feed.
    pub fn send(&self, frame: String) {
        let _ = self.frames.send(frame.into());
    }

    /// Closes the port and every open connection, soon after.
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    /// Stops, and returns once the port is closed, so it can be opened again at once.
    pub async fn shutdown(mut self) {
        self.stop();
        if let Some(accept) = self.accept.take() {
            let _ = accept.await;
        }
    }
}

impl Drop for OverlayServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Site {
    port: u16,
    assets: Arc<dyn OverlayAssets>,
    snapshot: SnapshotFrame,
}

impl Site {
    async fn serve(&self, mut stream: TcpStream, events: broadcast::Receiver<Arc<str>>) {
        let Ok(Ok(head)) = tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut stream)).await else {
            return;
        };
        let reply = self.route(&head);
        let _ = match reply {
            Reply::Feed => self.feed(&mut stream, events).await,
            Reply::File(status, mime, body) => send_file(&mut stream, status, &mime, &body).await,
        };
        let _ = stream.shutdown().await;
    }

    fn route(&self, head: &str) -> Reply {
        let mut lines = head.split("\r\n");
        let mut request = lines.next().unwrap_or("").split(' ');
        let (method, target) = (request.next().unwrap_or(""), request.next().unwrap_or(""));
        let host = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("host"))
            .map(|(_, value)| value.trim().to_ascii_lowercase());
        let allowed = [
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
        ];
        if !host.is_some_and(|h| allowed.contains(&h)) {
            return text(403, "Forbidden");
        }
        if method != "GET" {
            return text(405, "Method Not Allowed");
        }
        let path = target.split(['?', '#']).next().unwrap_or("");
        if path == "/feed" {
            return Reply::Feed;
        }
        let file = match path.strip_prefix("/overlay/") {
            Some(widget) if WIDGETS.contains(&widget) => "overlay.html".to_string(),
            Some(rest) => match rest.strip_prefix("assets/") {
                Some(name) if safe_name(name) => format!("assets/{name}"),
                _ => return text(404, "Not Found"),
            },
            None => return text(404, "Not Found"),
        };
        match self.assets.get(&file) {
            Some((body, mime)) => Reply::File(200, mime, body),
            None => text(404, "Not Found"),
        }
    }

    /// The snapshot, then every event, until the page goes away or the server stops.
    async fn feed(
        &self,
        stream: &mut TcpStream,
        mut events: broadcast::Receiver<Arc<str>>,
    ) -> io::Result<()> {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\nretry: 1000\n\n";
        stream.write_all(head.as_bytes()).await?;
        stream.write_all((self.snapshot)().as_bytes()).await?;
        loop {
            match events.recv().await {
                Ok(frame) => stream.write_all(frame.as_bytes()).await?,
                // Fell behind: the snapshot replaces what was missed.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    stream.write_all((self.snapshot)().as_bytes()).await?
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            }
        }
    }
}

enum Reply {
    Feed,
    File(u16, String, Vec<u8>),
}

fn text(status: u16, body: &str) -> Reply {
    Reply::File(
        status,
        "text/plain; charset=utf-8".into(),
        body.as_bytes().to_vec(),
    )
}

/// A bundled asset's file name: no folders, no "..", nothing to decode.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

async fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 || head.len() + n > MAX_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        head.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into())
}

async fn send_file(stream: &mut TcpStream, status: u16, mime: &str, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        _ => "Not Found",
    };
    let allow = if status == 405 { "Allow: GET\r\n" } else { "" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: {CSP}\r\n{allow}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Files(BTreeMap<&'static str, &'static str>);

    impl OverlayAssets for Files {
        fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
            let mime = if path.ends_with(".js") {
                "text/javascript"
            } else {
                "text/html"
            };
            self.0
                .get(path)
                .map(|b| (b.as_bytes().to_vec(), mime.to_string()))
        }
    }

    fn start() -> OverlayServer {
        let files = Files(BTreeMap::from([
            ("overlay.html", "<main>overlay</main>"),
            ("assets/overlay-1.js", "run()"),
        ]));
        let snapshot: SnapshotFrame = Arc::new(|| "event: snapshot\ndata: {\"v\":1}\n\n".into());
        OverlayServer::start(0, Arc::new(files), snapshot).expect("start")
    }

    async fn open(port: u16) -> TcpStream {
        TcpStream::connect(("127.0.0.1", port)).await.unwrap()
    }

    /// The whole response to one request.
    async fn get(port: u16, request: &str) -> String {
        let mut stream = open(port).await;
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).await.unwrap();
        out
    }

    fn request(method: &str, path: &str, host: &str) -> String {
        format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: test\r\n\r\n")
    }

    fn status(response: &str) -> &str {
        response.split("\r\n").next().unwrap()
    }

    #[tokio::test]
    async fn serves_each_widget_page_and_its_assets() {
        let server = start();
        let host = format!("127.0.0.1:{}", server.port());
        for widget in WIDGETS {
            let page = get(
                server.port(),
                &request("GET", &format!("/overlay/{widget}?theme=plain"), &host),
            )
            .await;
            assert_eq!(status(&page), "HTTP/1.1 200 OK");
            assert!(page.ends_with("<main>overlay</main>"));
            assert!(page.contains("Content-Type: text/html\r\n"));
        }
        let script = get(
            server.port(),
            &request("GET", "/overlay/assets/overlay-1.js", &host),
        )
        .await;
        assert!(script.ends_with("run()"));
        assert!(!script.to_ascii_lowercase().contains("access-control"));
    }

    #[tokio::test]
    async fn anything_else_is_not_found() {
        let server = start();
        let host = format!("localhost:{}", server.port());
        for path in [
            "/",
            "/overlay/chat",
            "/overlay/",
            "/overlay.html",
            "/overlay/assets/../overlay.html",
            "/overlay/assets/%2e%2e",
            "/overlay/assets/missing.js",
            "/feedx",
        ] {
            let reply = get(server.port(), &request("GET", path, &host)).await;
            assert_eq!(status(&reply), "HTTP/1.1 404 Not Found", "{path}");
        }
    }

    #[tokio::test]
    async fn other_hosts_and_methods_are_refused() {
        let server = start();
        let port = server.port();
        for host in [
            "evil.example:80",
            &format!("evil.example:{port}"),
            "127.0.0.1",
            "localhost:1",
        ] {
            let reply = get(port, &request("GET", "/overlay/cards", host)).await;
            assert_eq!(status(&reply), "HTTP/1.1 403 Forbidden", "{host}");
        }
        let no_host = get(port, "GET /overlay/cards HTTP/1.1\r\n\r\n").await;
        assert_eq!(status(&no_host), "HTTP/1.1 403 Forbidden");
        let host = format!("LOCALHOST:{port}");
        let post = get(port, &request("POST", "/feed", &host)).await;
        assert_eq!(status(&post), "HTTP/1.1 405 Method Not Allowed");
        assert!(post.contains("Allow: GET\r\n"));
    }

    #[tokio::test]
    async fn the_feed_sends_the_snapshot_then_each_event() {
        let server = start();
        let mut stream = open(server.port()).await;
        let host = format!("127.0.0.1:{}", server.port());
        stream
            .write_all(request("GET", "/feed", &host).as_bytes())
            .await
            .unwrap();
        let expected = "event: snapshot\ndata: {\"v\":1}\n\n";
        let mut seen = String::new();
        let mut buf = [0u8; 1024];
        while !seen.ends_with(expected) {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0);
            seen.push_str(std::str::from_utf8(&buf[..n]).unwrap());
        }
        assert!(seen.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n"));
        assert!(!seen.to_ascii_lowercase().contains("access-control"));
        server.send("event: recap\ndata: {\"v\":1,\"visible\":true}\n\n".into());
        let n = stream.read(&mut buf).await.unwrap();
        assert_eq!(
            std::str::from_utf8(&buf[..n]).unwrap(),
            "event: recap\ndata: {\"v\":1,\"visible\":true}\n\n"
        );
        server.stop();
        let mut rest = Vec::new();
        let ended =
            tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest)).await;
        assert!(ended.is_ok(), "stop closes open feeds");
    }

    #[tokio::test]
    async fn a_port_in_use_is_refused_in_plain_words() {
        let server = start();
        let error = OverlayServer::start(
            server.port(),
            Arc::new(Files(BTreeMap::new())),
            Arc::new(String::new),
        )
        .err()
        .expect("port taken");
        assert_eq!(
            error,
            format!(
                "Port {} is already in use by another program. Pick another port, like {}.",
                server.port(),
                server.port() + 1
            )
        );
    }

    #[tokio::test]
    async fn after_shutdown_the_port_opens_again_at_once() {
        let server = start();
        let port = server.port();
        server.shutdown().await;
        let again = OverlayServer::start(
            port,
            Arc::new(Files(BTreeMap::new())),
            Arc::new(String::new),
        );
        assert!(again.is_ok());
    }

    #[tokio::test]
    async fn stopping_closes_the_port() {
        let server = start();
        let port = server.port();
        drop(server);
        // The accept loop exits on its next turn; poll until the port refuses.
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("port {port} still open");
    }
}
