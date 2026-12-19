//! Box art for the Library. ROM games get the cover from libretro-thumbnails, PC games get Steam's
//! library cover, and a game with neither (community games, official games without art) gets its
//! IGDB cover from a prebuilt list (`data/library-covers.json`, made by `mise run covers`; the app
//! never calls IGDB's API, it only downloads the images the list names). Each download is kept in Pallago's data folder, so it is fetched once. A 404, a
//! 200 that is too big or not an image, and a bad response (BadResponse) are remembered too, with a
//! `.none` marker; an offline failure or any other status is tried again next time. The size cap is
//! enforced while reading by the app's art fetcher (it stops at MAX_ART), and checked again after.

use crate::api::Platform;
use crate::seams::{Fetch, FetchError};
use md5::{Digest, Md5};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

/// The only hosts art is fetched from; anything else is refused without a request.
pub const ART_HOSTS: &[&str] = &[
    "raw.githubusercontent.com",
    "cdn.cloudflare.steamstatic.com",
    "images.igdb.com",
];
/// Bigger covers are not cached or shown.
pub const MAX_ART: usize = 2 * 1024 * 1024;

const NAMES: &str = include_str!("../data/library-art.json");

const COVERS: &str = include_str!("../data/library-covers.json");
/// The newest list, from this repository's `main`.
pub const COVERS_URL: &str = "https://raw.githubusercontent.com/bobbyrc/pallago/main/desktop/crates/pallago-core/data/library-covers.json";
/// The downloaded list, kept in the data folder.
const COVERS_FILE: &str = "library-covers.json";
/// A downloaded list younger than this is not fetched again.
const COVERS_FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// Catalog game name -> the libretro-thumbnails name of its box art, or None for no art.
pub fn names() -> BTreeMap<String, Option<String>> {
    serde_json::from_str(NAMES).expect("library-art.json parses")
}

fn system(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Nes => Some("Nintendo_-_Nintendo_Entertainment_System"),
        Platform::Snes => Some("Nintendo_-_Super_Nintendo_Entertainment_System"),
        Platform::N64 => Some("Nintendo_-_Nintendo_64"),
        Platform::Gb => Some("Nintendo_-_Game_Boy"),
        Platform::Gbc => Some("Nintendo_-_Game_Boy_Color"),
        Platform::Gba => Some("Nintendo_-_Game_Boy_Advance"),
        Platform::Sms => Some("Sega_-_Master_System_-_Mark_III"),
        Platform::Pc | Platform::Other => None,
    }
}

/// The libretro-thumbnails cover for a ROM game, or None when it has no name or no console.
pub fn rom_art_url(game: &str, platform: Platform) -> Option<String> {
    let name = names().remove(game).flatten()?;
    let system = system(platform)?;
    Some(format!(
        "https://raw.githubusercontent.com/libretro-thumbnails/{system}/master/Named_Boxarts/{}.png",
        encode(&name)
    ))
}

/// The list as game name -> IGDB image id, or None when it isn't a JSON object of strings. It is data
/// from the network, so an entry whose id is not a plain image id is dropped.
pub fn parse_covers(body: &[u8]) -> Option<BTreeMap<String, String>> {
    let mut map: BTreeMap<String, String> = serde_json::from_slice(body).ok()?;
    map.retain(|_, id| igdb_cover_url(id).is_some());
    Some(map)
}

/// IGDB's cover image for an image id, or None unless the id is 1 to 40 ASCII letters and digits.
pub fn igdb_cover_url(image_id: &str) -> Option<String> {
    let plain =
        (1..=40).contains(&image_id.len()) && image_id.bytes().all(|b| b.is_ascii_alphanumeric());
    plain.then(|| format!("https://images.igdb.com/igdb/image/upload/t_cover_big/{image_id}.jpg"))
}

/// The game -> IGDB cover list: the copy in the data folder when it parses, else the bundled one, and
/// a newer copy fetched in the background at most once a day. It never makes a caller wait.
pub struct Covers {
    list: Mutex<Arc<BTreeMap<String, String>>>,
    refresh_tried: AtomicBool,
}

impl Covers {
    /// A copy older than this app's bundled one is used until the next refresh; it is replaced within a day.
    pub fn load(dir: &Path) -> Covers {
        let list = fs::read(dir.join(COVERS_FILE))
            .ok()
            .and_then(|body| parse_covers(&body))
            .or_else(|| parse_covers(COVERS.as_bytes()))
            .expect("library-covers.json parses");
        Covers {
            list: Mutex::new(Arc::new(list)),
            refresh_tried: AtomicBool::new(false),
        }
    }

    /// The IGDB cover URL for a game, if the list has one.
    pub fn url(&self, game: &str) -> Option<String> {
        let list = self.list.lock().unwrap().clone();
        list.get(game).and_then(|id| igdb_cover_url(id))
    }

    /// True the first time it is asked, so the caller starts one refresh per run.
    pub fn first_refresh(&self) -> bool {
        !self.refresh_tried.swap(true, Ordering::Relaxed)
    }

    /// Downloads the list unless the copy in `dir` is under a day old. Any failure keeps what is loaded.
    pub async fn refresh(&self, fetch: &dyn Fetch, dir: &Path) {
        let path = dir.join(COVERS_FILE);
        let age = fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok());
        if age.is_some_and(|age| age < COVERS_FRESH) {
            return;
        }
        let Ok((200, body)) = fetch.get(COVERS_URL.to_string()).await else {
            return;
        };
        let Some(list) = parse_covers(&body) else {
            return;
        };
        let _ = store(dir, "library-covers", "json", &body);
        *self.list.lock().unwrap() = Arc::new(list);
    }
}

/// Steam's library cover for a PC game.
pub fn steam_art_url(app: u32) -> String {
    format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{app}/library_600x900.jpg")
}

/// Percent-encodes everything but ASCII letters, digits and `-_.~`, byte by byte.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn host_allowed(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| ART_HOSTS.contains(&host))
}

fn image_kind(body: &[u8]) -> Option<(&'static str, &'static str)> {
    if body.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(("png", "image/png"))
    } else if body.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else {
        None
    }
}

/// Standard base64 with `=` padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(bytes))
}

/// Writes the cover under a unique temp name first, so overlapping downloads of one URL can't mix.
fn store(dir: &Path, key: &str, ext: &str, body: &[u8]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let part = dir.join(format!("{key}.{ext}.{}.part", uuid::Uuid::new_v4()));
    fs::write(&part, body)?;
    fs::rename(&part, dir.join(format!("{key}.{ext}"))).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

fn remember_none(dir: &Path, key: &str) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(format!("{key}.none")), b"");
}

/// The cover at `url` as a data: URL, from `dir` when kept there, else fetched and kept.
pub async fn art(fetch: &dyn Fetch, dir: &Path, url: &str) -> Option<String> {
    if !host_allowed(url) {
        return None;
    }
    let key = crate::library::hex(Md5::new_with_prefix(url.as_bytes()));
    if dir.join(format!("{key}.none")).exists() {
        return None;
    }
    for ext in ["png", "jpg"] {
        if let Ok(bytes) = fs::read(dir.join(format!("{key}.{ext}")))
            && let Some((_, mime)) = image_kind(&bytes)
        {
            return Some(data_url(mime, &bytes));
        }
    }
    match fetch.get(url.to_string()).await {
        Ok((200, body)) => match image_kind(&body) {
            Some((ext, mime)) if body.len() <= MAX_ART => {
                let _ = store(dir, &key, ext, &body);
                Some(data_url(mime, &body))
            }
            _ => {
                remember_none(dir, &key);
                None
            }
        },
        Ok((404, _)) | Err(FetchError::BadResponse) => {
            remember_none(dir, &key);
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeFetch, temp_dir};

    fn key_of(url: &str) -> String {
        crate::library::hex(Md5::new_with_prefix(url.as_bytes()))
    }

    const PNG: [u8; 11] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
    const SNES_ZELDA: &str = "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Super_Nintendo_Entertainment_System/master/Named_Boxarts/Legend%20of%20Zelda%2C%20The%20-%20A%20Link%20to%20the%20Past%20%28USA%29.png";

    #[test]
    fn the_data_file_parses_and_names_are_plain() {
        let names = names();
        assert_eq!(names.len(), 24);
        for name in names.values().flatten() {
            assert!(!name.is_empty());
            assert!(!name.contains('/') && !name.contains('\\'), "{name}");
        }
        assert_eq!(names.get("SMZ3"), Some(&None));
    }

    #[test]
    fn rom_art_urls_come_from_the_name_and_the_console() {
        assert_eq!(
            rom_art_url("A Link to the Past", Platform::Snes).as_deref(),
            Some(SNES_ZELDA)
        );
        assert_eq!(rom_art_url("SMZ3", Platform::Snes), None);
        assert_eq!(
            rom_art_url("Zillion", Platform::Sms).as_deref(),
            Some(
                "https://raw.githubusercontent.com/libretro-thumbnails/Sega_-_Master_System_-_Mark_III/master/Named_Boxarts/Zillion%20%28USA%2C%20Europe%29%20%28Rev%201%29.png"
            )
        );
        assert_eq!(rom_art_url("Not A Game", Platform::Snes), None);
        assert_eq!(rom_art_url("A Link to the Past", Platform::Other), None);
    }

    #[test]
    fn steam_art_url_uses_the_app_id() {
        assert_eq!(
            steam_art_url(413150),
            "https://cdn.cloudflare.steamstatic.com/steam/apps/413150/library_600x900.jpg"
        );
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[tokio::test]
    async fn a_fetched_png_is_returned_and_kept() {
        let dir = temp_dir("library-art-png");
        let fetch = FakeFetch::new();
        fetch.answer(SNES_ZELDA, 200, PNG.to_vec());
        let first = art(&*fetch, &dir, SNES_ZELDA).await.unwrap();
        assert_eq!(first, format!("data:image/png;base64,{}", base64(&PNG)));
        assert!(first.starts_with("data:image/png;base64,iVBORw0KGgo"));
        let second = art(&*fetch, &dir, SNES_ZELDA).await;
        assert_eq!(second.as_deref(), Some(first.as_str()));
        assert_eq!(
            fetch.asked().len(),
            1,
            "the second call reads the kept file"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_jpeg_works_too() {
        let dir = temp_dir("library-art-jpg");
        let url = steam_art_url(413150);
        let fetch = FakeFetch::new();
        fetch.answer(&url, 200, vec![0xFF, 0xD8, 0xFF, 0xE0, 9]);
        let got = art(&*fetch, &dir, &url).await.unwrap();
        assert!(got.starts_with("data:image/jpeg;base64,"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_404_is_remembered_and_not_asked_again() {
        let dir = temp_dir("library-art-404");
        let fetch = FakeFetch::new();
        fetch.answer(SNES_ZELDA, 404, Vec::new());
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 1);
        assert!(
            fs::read_dir(&dir).unwrap().any(|e| e
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "none"))
        );
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_bad_response_is_remembered_and_not_asked_again() {
        let dir = temp_dir("library-art-bad");
        let fetch = FakeFetch::new();
        fetch.fail(SNES_ZELDA, FetchError::BadResponse);
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert!(dir.join(format!("{}.none", key_of(SNES_ZELDA))).exists());
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 1, "remembered, not downloaded again");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn offline_is_not_remembered_so_it_is_tried_again() {
        let dir = temp_dir("library-art-offline");
        let fetch = FakeFetch::new();
        fetch.fail(SNES_ZELDA, FetchError::Offline);
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert!(
            !dir.exists() || fs::read_dir(&dir).unwrap().next().is_none(),
            "nothing written"
        );
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_cover_over_the_size_bound_is_not_kept() {
        let dir = temp_dir("library-art-big");
        let mut body = PNG.to_vec();
        body.resize(MAX_ART + 1, 0);
        let fetch = FakeFetch::new();
        fetch.answer(SNES_ZELDA, 200, body);
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert!(dir.join(format!("{}.none", key_of(SNES_ZELDA))).exists());
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 1, "remembered, not downloaded again");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn an_html_page_is_not_an_image() {
        let dir = temp_dir("library-art-html");
        let fetch = FakeFetch::new();
        fetch.answer(SNES_ZELDA, 200, b"<html>not found</html>".to_vec());
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert!(dir.join(format!("{}.none", key_of(SNES_ZELDA))).exists());
        assert_eq!(art(&*fetch, &dir, SNES_ZELDA).await, None);
        assert_eq!(fetch.asked().len(), 1, "remembered, not downloaded again");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_bundled_cover_list_parses() {
        let list = parse_covers(COVERS.as_bytes()).unwrap();
        assert!(list.values().all(|id| igdb_cover_url(id).is_some()));
    }

    #[test]
    fn an_igdb_cover_url_needs_a_plain_image_id() {
        assert_eq!(
            igdb_cover_url("co1wyy").as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_cover_big/co1wyy.jpg")
        );
        let long = "a".repeat(41);
        for bad in [
            "",
            "../x",
            "a/b",
            "a.b",
            "a b",
            "a?b=c",
            "a%2Fb",
            "é",
            "a\nb",
            long.as_str(),
        ] {
            assert_eq!(igdb_cover_url(bad), None, "{bad:?}");
        }
        assert!(igdb_cover_url(&"a".repeat(40)).is_some());
    }

    #[test]
    fn a_downloaded_list_drops_entries_that_are_not_ids() {
        let list =
            parse_covers(br#"{"Good": "abc123", "Slash": "a/b", "Empty": "", "Dots": "../x"}"#)
                .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list["Good"], "abc123");
        assert_eq!(parse_covers(b"[1,2]"), None);
        assert_eq!(parse_covers(br#"{"a": 5}"#), None);
        assert_eq!(parse_covers(b"<html>"), None);
    }

    #[test]
    fn igdb_images_are_an_allowed_host_and_other_igdb_hosts_are_not() {
        assert!(host_allowed(&igdb_cover_url("abc").unwrap()));
        assert!(!host_allowed("https://api.igdb.com/v4/games"));
        assert!(!host_allowed("https://images.igdb.com.evil.example/x.jpg"));
        assert!(!host_allowed("http://images.igdb.com/x.jpg"));
    }

    fn set_age(path: &Path, age: Duration) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - age)
            .unwrap();
    }

    #[test]
    fn the_list_comes_from_the_data_folder_else_the_bundled_copy() {
        let dir = temp_dir("covers-load");
        assert_eq!(Covers::load(&dir).url("Anything"), None);
        fs::write(dir.join(COVERS_FILE), br#"{"Hades": "abc"}"#).unwrap();
        assert_eq!(Covers::load(&dir).url("Hades"), igdb_cover_url("abc"));
        let bundled = Covers::load(&temp_dir("covers-bundled")).url("Hades");
        fs::write(dir.join(COVERS_FILE), b"not json").unwrap();
        assert_eq!(
            Covers::load(&dir).url("Hades"),
            bundled,
            "a bad copy falls back to the bundled one"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_stale_list_is_replaced_by_the_downloaded_one() {
        let dir = temp_dir("covers-refresh");
        fs::write(dir.join(COVERS_FILE), br#"{"Old": "old1"}"#).unwrap();
        set_age(
            &dir.join(COVERS_FILE),
            Duration::from_secs(2 * 24 * 60 * 60),
        );
        let covers = Covers::load(&dir);
        let fetch = FakeFetch::new();
        fetch.answer(COVERS_URL, 200, br#"{"New": "new1"}"#.to_vec());
        covers.refresh(&*fetch, &dir).await;
        assert_eq!(covers.url("New"), igdb_cover_url("new1"));
        assert_eq!(covers.url("Old"), None);
        assert_eq!(
            Covers::load(&dir).url("New"),
            igdb_cover_url("new1"),
            "kept for next time"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_fresh_list_is_not_downloaded_again() {
        let dir = temp_dir("covers-fresh");
        fs::write(dir.join(COVERS_FILE), br#"{"Old": "old1"}"#).unwrap();
        let covers = Covers::load(&dir);
        let fetch = FakeFetch::new();
        covers.refresh(&*fetch, &dir).await;
        assert!(fetch.asked().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_failed_or_unreadable_download_keeps_the_list_we_have() {
        for (name, answer) in [
            ("404", Ok((404, Vec::new()))),
            ("garbage", Ok((200, b"<html>".to_vec()))),
            ("offline", Err(FetchError::Offline)),
        ] {
            let dir = temp_dir(&format!("covers-bad-{name}"));
            fs::write(dir.join(COVERS_FILE), br#"{"Old": "old1"}"#).unwrap();
            set_age(
                &dir.join(COVERS_FILE),
                Duration::from_secs(3 * 24 * 60 * 60),
            );
            let covers = Covers::load(&dir);
            let fetch = FakeFetch::new();
            match answer {
                Ok((status, body)) => fetch.answer(COVERS_URL, status, body),
                Err(e) => fetch.fail(COVERS_URL, e),
            }
            covers.refresh(&*fetch, &dir).await;
            assert_eq!(fetch.asked().len(), 1, "{name}");
            assert_eq!(covers.url("Old"), igdb_cover_url("old1"), "{name}");
            assert_eq!(
                fs::read(dir.join(COVERS_FILE)).unwrap(),
                br#"{"Old": "old1"}"#,
                "{name}"
            );
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[tokio::test]
    async fn other_hosts_and_plain_http_are_refused_without_a_request() {
        let dir = temp_dir("library-art-hosts");
        let fetch = FakeFetch::new();
        assert_eq!(
            art(&*fetch, &dir, "http://raw.githubusercontent.com/x.png").await,
            None
        );
        assert_eq!(art(&*fetch, &dir, "https://example.com/x.png").await, None);
        assert!(fetch.asked().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
