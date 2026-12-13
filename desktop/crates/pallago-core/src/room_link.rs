//! Room links and plain addresses from the Join screen, and the lookup of a room on its web page.
//! Ported from the former Swift `RoomLink` and `normalizeAddress` in `APClient`.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::api::{RecentRoom, RoomPlayer};
use crate::seams::{BoxFuture, Fetch, FetchError};

const DEFAULT_PORT: u16 = 38281;

/// Most recent rooms kept on Home.
pub const RECENT_LIMIT: usize = 5;

/// ASCII-case-insensitive prefix test that never slices inside a character.
fn has_prefix_ci(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Splits "userinfo@host:port" (both optional) into the host and the port text.
/// Bracketed IPv6 hosts keep their brackets.
fn split_authority(authority: &str) -> Option<(&str, Option<&str>)> {
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if authority.starts_with('[') {
        let end = authority.find(']')?;
        let (host, rest) = authority.split_at(end + 1);
        let port = if rest.is_empty() {
            None
        } else {
            Some(rest.strip_prefix(':')?)
        };
        Some((host, port))
    } else {
        match authority.split_once(':') {
            Some((host, port)) => Some((host, Some(port))),
            None => Some((authority, None)),
        }
    }
}

/// A missing port means the default; a present one must be a valid u16.
fn port_or_default(port: Option<&str>) -> Option<u16> {
    match port {
        None => Some(DEFAULT_PORT),
        Some(text) => text.parse().ok(),
    }
}

/// `host[:port][/rest]` with no scheme -> the ws/wss addresses to try, in order.
/// `ws://` and `wss://` addresses are returned as typed, as the only candidate.
pub fn normalize_address(input: &str) -> Vec<String> {
    let text = input.trim();
    if text.is_empty() {
        return Vec::new();
    }
    if has_prefix_ci(text, "ws://") || has_prefix_ci(text, "wss://") {
        return vec![text.to_string()];
    }
    let authority = text.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((host, port)) = split_authority(authority) else {
        return Vec::new();
    };
    let Some(port) = port_or_default(port) else {
        return Vec::new();
    };
    if host.is_empty() {
        return Vec::new();
    }
    let schemes = if host == "localhost" || host == "127.0.0.1" {
        ["ws", "wss"]
    } else {
        ["wss", "ws"]
    };
    schemes
        .iter()
        .map(|scheme| format!("{scheme}://{host}:{port}"))
        .collect()
}

/// A room page on an Archipelago web host, such as `https://archipelago.gg/room/<id>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomLink {
    /// The URL as typed, with "https://" added when the scheme was missing.
    pub page: String,
    /// The game server runs on the same host as the web page.
    pub host: String,
    pub id: String,
}

impl RoomLink {
    /// The page without query or trailing slash, so one room is remembered once however its link was typed.
    pub fn canonical(&self) -> String {
        let (scheme, authority) = self.origin();
        format!("{scheme}://{authority}/room/{}", self.id)
    }

    /// The web host's read-only status endpoint: player list and the room's current port.
    pub fn status_url(&self) -> String {
        let (scheme, authority) = self.origin();
        format!("{scheme}://{authority}/api/room_status/{}", self.id)
    }

    /// The scheme and authority (host, with any port) of `page`.
    fn origin(&self) -> (&str, &str) {
        let (scheme, rest) = self
            .page
            .split_once("://")
            .unwrap_or(("https", self.page.as_str()));
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        (scheme, authority)
    }
}

/// What the player pasted on the Join screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinTarget {
    Link(RoomLink),
    /// host:port, as the room page's "/connect" line shows it.
    Address(String),
}

/// Reads a room link (scheme optional) or a plain address. A `/connect ` prefix, copied from a room page, is dropped.
pub fn parse_join_target(input: &str) -> Option<JoinTarget> {
    let mut text = input.trim();
    if has_prefix_ci(text, "/connect ") {
        text = text.get(9..).unwrap_or_default().trim();
    }
    if text.is_empty() {
        return None;
    }
    let is_web = has_prefix_ci(text, "http://") || has_prefix_ci(text, "https://");
    if is_web || text.to_ascii_lowercase().contains("/room/") {
        let page = if is_web {
            text.to_string()
        } else {
            format!("https://{text}")
        };
        return parse_room_page(page).map(JoinTarget::Link);
    }
    if normalize_address(text).is_empty() {
        None
    } else {
        Some(JoinTarget::Address(text.to_string()))
    }
}

/// A page URL whose path is exactly `room/<id>`.
fn parse_room_page(page: String) -> Option<RoomLink> {
    let rest = page.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = split_authority(authority)?;
    port_or_default(port)?;
    if host.is_empty() {
        return None;
    }
    let path = rest.get(authority.len()..)?.split(['?', '#']).next()?;
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let (kind, id) = match segments.as_slice() {
        [kind, id] => (*kind, id.to_string()),
        _ => return None,
    };
    if kind != "room" {
        return None;
    }
    let host = host.to_string();
    Some(RoomLink { page, host, id })
}

/// The fields of `/api/room_status/<id>` that joining needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomStatus {
    pub players: Vec<RoomPlayer>,
    /// 0 before the room first starts, -1 if it failed to start.
    pub port: i64,
}

#[derive(Deserialize)]
struct RawStatus {
    players: Vec<Vec<String>>,
    last_port: Option<i64>,
}

/// Decodes the status body. Pairs shorter than two items are skipped; a missing `last_port` is 0.
pub fn decode_room_status(body: &[u8]) -> Option<RoomStatus> {
    let raw: RawStatus = serde_json::from_slice(body).ok()?;
    let players = raw
        .players
        .into_iter()
        .filter_map(|pair| match pair.as_slice() {
            [name, game, ..] => Some(RoomPlayer {
                name: name.clone(),
                game: game.clone(),
            }),
            _ => None,
        })
        .collect();
    Some(RoomStatus {
        players,
        port: raw.last_port.unwrap_or(0),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    NotFound,
    Offline,
    Starting,
    FailedToStart,
    Unexpected,
}

impl JoinError {
    pub fn message(&self) -> &'static str {
        match self {
            JoinError::NotFound => {
                "That room doesn't exist. Check the link with your host; old rooms are deleted after a while."
            }
            JoinError::Offline => {
                "Couldn't reach the website. Check your internet connection and try again."
            }
            JoinError::Starting => "The room is waking up. Try again in a few seconds.",
            JoinError::FailedToStart => {
                "The room couldn't start on the website. Ask your host to open the room page and check it."
            }
            JoinError::Unexpected => {
                "The website sent something unexpected. Try again, or ask your host for the room address."
            }
        }
    }
}

/// Wakes the room (opening its page starts a sleeping room, as in a browser), then reads its port and players.
/// Returns the "host:port" address to join and the players.
pub async fn fetch_room(
    link: &RoomLink,
    fetch: &dyn Fetch,
) -> Result<(String, Vec<RoomPlayer>), JoinError> {
    get(&link.page, fetch).await?;
    let body = get(&link.status_url(), fetch).await?;
    let status = decode_room_status(&body).ok_or(JoinError::Unexpected)?;
    match status.port {
        -1 => Err(JoinError::FailedToStart),
        port if port <= 0 => Err(JoinError::Starting),
        port => Ok((format!("{}:{port}", link.host), status.players)),
    }
}

async fn get(url: &str, fetch: &dyn Fetch) -> Result<Vec<u8>, JoinError> {
    let (status, body) = fetch
        .get(url.to_string())
        .await
        .map_err(|error| match error {
            FetchError::Offline => JoinError::Offline,
            FetchError::BadResponse => JoinError::Unexpected,
        })?;
    match status {
        200 => Ok(body),
        404 => Err(JoinError::NotFound),
        _ => Err(JoinError::Unexpected),
    }
}

/// A patch file from the host, such as `.apemerald` or `.aplttp`: every Archipelago patch ending is ".ap"
/// plus two or more letters, which leaves out `.app` and `.apk`. `.apworld` is a game add-on, not a patch.
pub fn is_patch_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    let ext = ext.to_lowercase();
    ext.starts_with("ap") && ext.chars().count() >= 4 && ext != "apworld"
}

// community:
/// An `.apworld` file: a community game for Archipelago, which the Community screen installs.
pub fn is_world_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("apworld"))
}

/// The key that makes two recent entries the same room (the former Swift `RecentRoom.id`).
fn room_id(room: &RecentRoom) -> String {
    format!("{}\n{}", room.target, room.name)
}

/// Puts `room` first, dropping its older copy, keeping at most `limit`.
pub fn remember(room: RecentRoom, list: &[RecentRoom], limit: usize) -> Vec<RecentRoom> {
    let id = room_id(&room);
    let mut out = vec![room];
    out.extend(list.iter().filter(|old| room_id(old) != id).cloned());
    out.truncate(limit);
    out
}

/// The real HTTP GET behind the `Fetch` seam.
pub struct HttpFetch {
    client: reqwest::Client,
}

impl HttpFetch {
    pub fn new() -> HttpFetch {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        HttpFetch { client }
    }
}

impl Default for HttpFetch {
    fn default() -> Self {
        Self::new()
    }
}

fn fetch_error(error: reqwest::Error) -> FetchError {
    if error.is_connect() || error.is_timeout() {
        FetchError::Offline
    } else {
        FetchError::BadResponse
    }
}

impl Fetch for HttpFetch {
    fn get(&self, url: String) -> BoxFuture<'_, Result<(u16, Vec<u8>), FetchError>> {
        Box::pin(async move {
            let response = self.client.get(url).send().await.map_err(fetch_error)?;
            let status = response.status().as_u16();
            let body = response.bytes().await.map_err(fetch_error)?;
            Ok((status, body.to_vec()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeFetch;
    use std::sync::Arc;

    const PAGE: &str = "https://archipelago.gg/room/C-aK65llSou1nJY0ARN9Jw";
    const API: &str = "https://archipelago.gg/api/room_status/C-aK65llSou1nJY0ARN9Jw";

    /// Recorded by hand on 2026-12-12 from https://archipelago.gg/api/room_status/C-aK65llSou1nJY0ARN9Jw.
    const RECORDED_STATUS: &str = r#"{"downloads":[{"download":"/dl_patch/C-aK65llSou1nJY0ARN9Jw/138719","slot":2},{"download":"/dl_patch/C-aK65llSou1nJY0ARN9Jw/138720","slot":1}],"last_activity":"Fri, 11 Dec 2026 15:41:36 GMT","last_port":56641,"players":[["Player1","Super Metroid"],["Player2","Super Metroid"]],"timeout":7200,"tracker":"31F5wc_qR4iIATM5dKybNw"}"#;

    fn link() -> RoomLink {
        RoomLink {
            page: PAGE.to_string(),
            host: "archipelago.gg".to_string(),
            id: "C-aK65llSou1nJY0ARN9Jw".to_string(),
        }
    }

    fn answers(list: &[(&str, u16, &str)]) -> Arc<FakeFetch> {
        let fake = FakeFetch::new();
        for (url, status, body) in list {
            fake.answer(url, *status, *body);
        }
        fake
    }

    #[test]
    fn normalizes_addresses() {
        assert_eq!(
            normalize_address(" archipelago.gg:38281 "),
            vec!["wss://archipelago.gg:38281", "ws://archipelago.gg:38281"]
        );
        assert_eq!(
            normalize_address("localhost"),
            vec!["ws://localhost:38281", "wss://localhost:38281"]
        );
        assert_eq!(
            normalize_address("ws://10.0.0.2:1234"),
            vec!["ws://10.0.0.2:1234"]
        );
        assert!(normalize_address("").is_empty());
    }

    #[test]
    fn parses_room_links() {
        for text in [
            PAGE.to_string(),
            format!(" {PAGE}/ "),
            "archipelago.gg/room/C-aK65llSou1nJY0ARN9Jw".to_string(),
            format!("{PAGE}?x=1"),
        ] {
            let Some(JoinTarget::Link(l)) = parse_join_target(&text) else {
                panic!("not a link: {text}");
            };
            assert_eq!(l.host, "archipelago.gg");
            assert_eq!(l.id, "C-aK65llSou1nJY0ARN9Jw");
            assert_eq!(l.status_url(), API);
            assert_eq!(l.canonical(), PAGE); // one Recent entry however the link was typed
        }
    }

    #[test]
    fn parses_addresses() {
        assert_eq!(
            parse_join_target("archipelago.gg:38281"),
            Some(JoinTarget::Address("archipelago.gg:38281".to_string()))
        );
        assert_eq!(
            parse_join_target("/connect archipelago.gg:56641"),
            Some(JoinTarget::Address("archipelago.gg:56641".to_string()))
        );
        assert_eq!(
            parse_join_target("127.0.0.1:38281"),
            Some(JoinTarget::Address("127.0.0.1:38281".to_string()))
        );
        assert_eq!(
            parse_join_target("192.168.1.20:38281"),
            Some(JoinTarget::Address("192.168.1.20:38281".to_string()))
        );
        assert_eq!(
            parse_join_target("my-mac.local:38281"),
            Some(JoinTarget::Address("my-mac.local:38281".to_string()))
        );
    }

    #[test]
    fn rejects_non_rooms() {
        assert_eq!(parse_join_target(""), None);
        assert_eq!(parse_join_target("https://archipelago.gg/seed/abc"), None);
        assert_eq!(parse_join_target("https://archipelago.gg/room/"), None);
    }

    #[test]
    fn decodes_recorded_status() {
        let status = decode_room_status(RECORDED_STATUS.as_bytes()).unwrap();
        assert_eq!(status.port, 56641);
        assert_eq!(
            status.players,
            vec![
                RoomPlayer {
                    name: "Player1".to_string(),
                    game: "Super Metroid".to_string()
                },
                RoomPlayer {
                    name: "Player2".to_string(),
                    game: "Super Metroid".to_string()
                },
            ]
        );
    }

    #[tokio::test]
    async fn fetch_room_wakes_then_reads_status() {
        let web = answers(&[(PAGE, 200, "<html>"), (API, 200, RECORDED_STATUS)]);
        let (address, players) = fetch_room(&link(), &*web).await.unwrap();
        assert_eq!(address, "archipelago.gg:56641");
        let names: Vec<&str> = players.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["Player1", "Player2"]);
        assert_eq!(web.asked(), vec![PAGE, API]);
    }

    #[tokio::test]
    async fn fetch_room_errors() {
        let not_started = RECORDED_STATUS.replace("56641", "0");
        let failed = RECORDED_STATUS.replace("56641", "-1");
        let offline = FakeFetch::new();
        offline.fail(PAGE, FetchError::Offline);
        let cases = vec![
            (answers(&[]), JoinError::NotFound),
            (offline, JoinError::Offline),
            (
                answers(&[(PAGE, 200, ""), (API, 200, &not_started)]),
                JoinError::Starting,
            ),
            (
                answers(&[(PAGE, 200, ""), (API, 200, &failed)]),
                JoinError::FailedToStart,
            ),
            (
                answers(&[(PAGE, 200, ""), (API, 200, "<html>")]),
                JoinError::Unexpected,
            ),
            (
                answers(&[(PAGE, 200, ""), (API, 500, "")]),
                JoinError::Unexpected,
            ),
        ];
        for (web, expected) in cases {
            assert_eq!(fetch_room(&link(), &*web).await, Err(expected));
        }
    }

    #[test]
    fn patch_files() {
        assert!(is_patch_file(Path::new("/tmp/AP_1_P1_Bridge.apemerald")));
        assert!(is_patch_file(Path::new("/tmp/x.APLTTP")));
        assert!(!is_patch_file(Path::new("/tmp/pokemon_emerald.apworld")));
        assert!(is_world_file(Path::new("/tmp/pokemon_emerald.apworld")));
        assert!(is_world_file(Path::new("/tmp/Tiny.APWORLD")));
        assert!(!is_world_file(Path::new("/tmp/AP_1_P1_Bridge.apemerald")));
        assert!(!is_patch_file(Path::new("/tmp/notes.txt")));
        assert!(!is_patch_file(Path::new("/Applications/Safari.app")));
        assert!(!is_patch_file(Path::new("/tmp/game.apk")));
        assert!(is_patch_file(Path::new("/tmp/x.apsm")));
    }

    #[test]
    fn remember_puts_newest_first_without_duplicates() {
        let a = RecentRoom {
            target: "a:1".to_string(),
            name: "Bridge".to_string(),
            game: "Pokemon Emerald".to_string(),
        };
        let b = RecentRoom {
            target: "b:1".to_string(),
            name: "Mara".to_string(),
            game: "Other".to_string(),
        };
        let mut list = remember(a.clone(), &[], RECENT_LIMIT);
        list = remember(b.clone(), &list, RECENT_LIMIT);
        list = remember(a.clone(), &list, RECENT_LIMIT);
        assert_eq!(list, vec![a.clone(), b]);
        let nine: Vec<RecentRoom> = (0..9)
            .map(|i| RecentRoom {
                target: i.to_string(),
                name: "n".to_string(),
                game: "g".to_string(),
            })
            .collect();
        assert_eq!(remember(a, &nine, 5).len(), 5);
    }
}
