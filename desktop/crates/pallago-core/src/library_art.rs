//! Box art for the Library. ROM games get the cover from libretro-thumbnails, PC games get Steam's
//! library cover. Each download is kept in Pallago's data folder, so it is fetched once. A 404, a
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

/// The only hosts art is fetched from; anything else is refused without a request.
pub const ART_HOSTS: &[&str] = &[
    "raw.githubusercontent.com",
    "cdn.cloudflare.steamstatic.com",
];
/// Bigger covers are not cached or shown.
pub const MAX_ART: usize = 2 * 1024 * 1024;

const NAMES: &str = include_str!("../data/library-art.json");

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
        assert_eq!(names.len(), 21);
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
