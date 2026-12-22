//! Community games: `.apworld` files that add games to Archipelago, installed from a file or from
//! the community index (github.com/silasary/apworlds). An `.apworld` is Python code that runs in
//! Pallago's helper, so every install is confirmed by the player, downloads come only from GitHub
//! releases, and each file is checked against the index's size and SHA-256 before it is used.

use crate::seams::{BoxFuture, Fetch, FetchError, HelperConfig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

/// The list the community APWorld Manager uses. It makes no promises about the worlds it lists.
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/silasary/apworlds/main/index.json";

/// Listed worlds with nothing to play (clients, trackers, generator tools): world id -> what it is.
const NON_GAMES: &str = include_str!("../data/community-non-games.json");

fn non_games() -> &'static HashMap<String, String> {
    static MAP: LazyLock<HashMap<String, String>> =
        LazyLock::new(|| serde_json::from_str(NON_GAMES).expect("community-non-games.json parses"));
    &MAP
}

/// The largest world Pallago downloads or installs. Covers 1171 of the index's 1173 latest
/// worlds (Dec 2026; the median is 72 KB) and bounds memory, since a download is held whole.
pub const MAX_WORLD_SIZE: u64 = 64 * 1024 * 1024;

/// Where a GitHub release download may redirect to.
const DOWNLOAD_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

// ---------- Versions ----------

/// A version's leading numbers, for ordering: "1.2.10" > "1.2.9", "0.3.1b0" is 0.3.1, and a part
/// without leading digits counts as 0. Trailing zeros are dropped, so "1.0" equals "1".
pub fn version_key(version: &str) -> Vec<u64> {
    let mut key: Vec<u64> = version
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or(0)
        })
        .collect();
    while key.last() == Some(&0) {
        key.pop();
    }
    key
}

fn compatible(archipelago: &[u64], minimum: Option<&str>, maximum: Option<&str>) -> bool {
    minimum.is_none_or(|v| version_key(v).as_slice() <= archipelago)
        && maximum.is_none_or(|v| version_key(v).as_slice() >= archipelago)
}

// ---------- The index ----------

#[derive(Deserialize)]
struct RawIndex {
    /// Read one by one, so one odd entry doesn't hide the rest.
    worlds: Vec<serde_json::Value>,
    #[serde(default)]
    meta: HashMap<String, RawMeta>,
}

#[derive(Deserialize)]
struct RawEntry {
    world: String,
    size: u64,
    /// A few entries have none; they can't be checked, so they aren't offered.
    hash_sha256: Option<String>,
    metadata: RawMetadata,
}

#[derive(Deserialize)]
struct RawMetadata {
    id: String,
    world_version: String,
    created_at: Option<String>,
    minimum_ap_version: Option<String>,
    maximum_ap_version: Option<String>,
    #[serde(default)]
    flags: Vec<String>,
}

#[derive(Default, Deserialize)]
struct RawMeta {
    #[serde(default)]
    game: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
}

/// One world's version that Pallago would install: the newest stable one that this Archipelago
/// accepts, from a GitHub release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub id: String,
    pub game: String,
    pub description: String,
    pub authors: Vec<String>,
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// "owner/repo" on GitHub.
    pub repo: String,
    pub after_dark: bool,
    /// Nothing to play: a client, tracker or other tool.
    pub non_game: bool,
    pub unready: bool,
    /// Up to `OLDER_TRIED` older eligible versions, newest first, tried when this one's file was
    /// changed after it was listed. Their own `older` is empty.
    pub older: Vec<Release>,
}

/// How many older versions an install tries when the newest file doesn't match the list.
pub const OLDER_TRIED: usize = 3;

/// One release per world, sorted by game. Leaves out prereleases, versions this Archipelago
/// refuses, and anything not downloaded from a GitHub release.
pub fn releases(index: &[u8], archipelago_version: &str) -> Result<Vec<Release>, String> {
    let index: RawIndex = serde_json::from_slice(index)
        .map_err(|_| "The community list couldn't be read. Try again later.".to_string())?;
    let archipelago = version_key(archipelago_version);
    let mut eligible: HashMap<String, Vec<RawEntry>> = HashMap::new();
    for entry in index.worlds {
        let Ok(entry) = serde_json::from_value::<RawEntry>(entry) else {
            continue;
        };
        let m = &entry.metadata;
        if entry.hash_sha256.is_none()
            || m.flags.iter().any(|f| f == "prerelease")
            || !compatible(
                &archipelago,
                m.minimum_ap_version.as_deref(),
                m.maximum_ap_version.as_deref(),
            )
            || release_repo(&entry.world).is_none()
        {
            continue;
        }
        eligible.entry(m.id.clone()).or_default().push(entry);
    }
    let mut out: Vec<Release> = eligible
        .into_values()
        .filter_map(|mut entries| {
            // Newest first.
            entries.sort_by(|a, b| {
                let key = |e: &RawEntry| {
                    (
                        version_key(&e.metadata.world_version),
                        e.metadata.created_at.clone(),
                    )
                };
                key(b).cmp(&key(a))
            });
            let mut versions = entries
                .into_iter()
                .take(1 + OLDER_TRIED)
                .map(|e| to_release(e, &index.meta));
            let mut newest = versions.next()?;
            newest.older = versions.collect();
            Some(newest)
        })
        .collect();
    out.sort_by_key(|r| (r.game.to_lowercase(), r.id.clone()));
    Ok(out)
}

fn to_release(entry: RawEntry, meta: &HashMap<String, RawMeta>) -> Release {
    let meta = meta.get(&entry.metadata.id);
    let flag = |name: &str| entry.metadata.flags.iter().any(|f| f == name);
    Release {
        game: meta
            .map(|m| m.game.trim().to_string())
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| entry.metadata.id.clone()),
        description: meta
            .map(|m| m.description.trim().to_string())
            .unwrap_or_default(),
        authors: meta.map(|m| m.authors.clone()).unwrap_or_default(),
        after_dark: flag("after_dark"),
        non_game: non_games().contains_key(&entry.metadata.id),
        unready: flag("unready"),
        repo: release_repo(&entry.world).unwrap_or_default(),
        id: entry.metadata.id,
        version: entry.metadata.world_version,
        url: entry.world,
        size: entry.size,
        sha256: entry.hash_sha256.unwrap_or_default().to_ascii_lowercase(),
        older: Vec::new(),
    }
}

/// "owner/repo" for an https GitHub release download URL; None for anything else.
pub fn release_repo(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    let ok = parts.len() >= 6
        && parts[2] == "releases"
        && parts[3] == "download"
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != "..");
    ok.then(|| format!("{}/{}", parts[0], parts[1]))
}

// rom-onboarding:
/// An official RetroArch build on libretro's buildbot: https, exactly this host and the `/stable/`
/// path, no `.`/`..` or empty segments. RetroArch publishes binaries only there.
pub fn retroarch_stable_build(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://buildbot.libretro.com/stable/") else {
        return false;
    };
    if url.contains(['?', '#', '@', '\\']) {
        return false;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != "..")
}

/// A redirect Pallago follows while downloading: https on GitHub's release hosts only.
pub fn redirect_allowed(url: &reqwest::Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|h| DOWNLOAD_HOSTS.contains(&h))
}

// ---------- Downloads ----------

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A listed file that isn't what the list recorded: the SHA-256 and size pallago got instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub sha256: String,
    pub size: u64,
}

/// A listed world's download that matched the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub bytes: Vec<u8>,
    /// The version that matched: the newest, or an older one when the newest was changed.
    pub release: Release,
    /// What the newest version's file was changed to, when an older one was installed instead.
    pub changed: Option<Changed>,
}

/// The release's file, checked against the index's size and SHA-256. When the newest file was
/// changed after it was listed, tries the older versions in `older` that are newer than the
/// `installed` one, newest first, so nothing is reinstalled or downgraded. A failure carries what
/// the newest was changed to only when no version newer than `installed` matched, for installing
/// it anyway.
pub async fn download(
    fetch: &dyn Fetch,
    release: &Release,
    installed: Option<&str>,
) -> Result<Download, (String, Option<Changed>)> {
    let got = |_: u64| {}; // runfix-setup: nothing shows a community game's download progress.
    let bytes = fetch_allowed(
        fetch,
        &release.url,
        release.size,
        MAX_WORLD_SIZE,
        &release.game,
        &got,
    )
    .await
    .map_err(|e| (e.message(), None))?;
    if matches(&bytes, release.size, &release.sha256) {
        return Ok(Download {
            bytes,
            release: release.clone(),
            changed: None,
        });
    }
    let changed = Changed {
        sha256: sha256_hex(&bytes),
        size: bytes.len() as u64,
    };
    let newer = |r: &&Release| installed.is_none_or(|i| version_key(&r.version) > version_key(i));
    for older in release.older.iter().filter(newer) {
        let what = &release.game;
        match download_checked(
            fetch,
            &older.url,
            older.size,
            &older.sha256,
            MAX_WORLD_SIZE,
            what,
            &got,
        )
        .await
        {
            Ok(bytes) => {
                return Ok(Download {
                    bytes,
                    release: older.clone(),
                    changed: Some(changed),
                });
            }
            Err(Mismatch) => continue,
            // Not known yet whether an older one matches, so no offer: trying again may install it.
            Err(other) => return Err((other.message(), None)),
        }
    }
    let message = format!(
        "{} {} was changed after the community list recorded it, and no older version matches the list, so pallago didn't install it.",
        release.game, release.version
    );
    Err((message, Some(changed)))
}

/// The file of `version` (the release or one of its `older`) as GitHub serves it now, installed
/// anyway after a mismatch: only when its SHA-256 is still the one the player confirmed
/// (`Mismatch` when it changed again).
pub async fn download_changed(
    fetch: &dyn Fetch,
    release: &Release,
    version: &str,
    sha256: &str,
) -> Result<(Vec<u8>, Release), DownloadError> {
    let chosen = std::iter::once(release)
        .chain(&release.older)
        .find(|r| r.version == version)
        .ok_or_else(|| {
            DownloadError::Refused(format!(
                "{} {version} isn't on the community list any more. Reload the list.",
                release.game
            ))
        })?;
    let bytes = fetch_allowed(
        fetch,
        &chosen.url,
        chosen.size,
        MAX_WORLD_SIZE,
        &release.game,
        &|_| {},
    )
    .await?;
    if bytes.len() as u64 > MAX_WORLD_SIZE || sha256_hex(&bytes) != sha256 {
        return Err(Mismatch);
    }
    Ok((bytes, chosen.clone()))
}

fn matches(bytes: &[u8], size: u64, sha256: &str) -> bool {
    bytes.len() as u64 == size && sha256_hex(bytes) == sha256
}

/// Why a checked download failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    /// One plain sentence.
    Refused(String),
    /// The bytes don't match the size and SHA-256 they were checked against.
    Mismatch,
}
use DownloadError::Mismatch;

impl DownloadError {
    pub fn message(self) -> String {
        match self {
            DownloadError::Refused(message) => message,
            Mismatch => "The download didn't match what pallago expected.".to_string(),
        }
    }
}

/// A GitHub release file, refused above `limit` bytes and checked against `size` and `sha256`
/// (lowercase hex). Community games and PC game recipes share it. `what` names it for the player.
pub async fn download_checked(
    fetch: &dyn Fetch,
    url: &str,
    size: u64,
    sha256: &str,
    limit: u64,
    what: &str,
    // runfix-setup: hears the bytes received so far.
    got: &(dyn Fn(u64) + Send + Sync),
) -> Result<Vec<u8>, DownloadError> {
    let body = fetch_allowed(fetch, url, size, limit, what, got).await?;
    if !matches(&body, size, sha256) {
        return Err(Mismatch);
    }
    Ok(body)
}

/// The file at `url` unchecked, refused when `url` isn't a GitHub release (or RetroArch stable
/// build) or `size` is above `limit`, before anything is downloaded.
async fn fetch_allowed(
    fetch: &dyn Fetch,
    url: &str,
    size: u64,
    limit: u64,
    what: &str,
    got: &(dyn Fn(u64) + Send + Sync),
) -> Result<Vec<u8>, DownloadError> {
    let refused = |m: String| Err(DownloadError::Refused(m));
    if release_repo(url).is_none() && !retroarch_stable_build(url) {
        return refused(format!(
            "pallago only downloads games from GitHub releases, and {what} isn't one."
        ));
    }
    if size > limit {
        return refused(format!(
            "{what} is too big to install ({} MB; pallago's limit is {} MB).",
            size >> 20,
            limit >> 20
        ));
    }
    let body = match fetch.get_counting(url.to_string(), got).await {
        Ok((200, body)) => body,
        Ok(_) | Err(FetchError::BadResponse) => {
            return refused(format!("The download of {what} failed. Try again later."));
        }
        Err(FetchError::Offline) => {
            return refused(
                "Couldn't reach the download server. Check your connection and try again."
                    .to_string(),
            );
        }
    };
    Ok(body)
}

/// The real fetcher for the index and for downloads: follows redirects only to GitHub's release
/// hosts and stops reading past its limit (`MAX_WORLD_SIZE` unless given another).
pub struct CommunityFetch {
    client: reqwest::Client,
    // recipes:
    /// Bodies past this many bytes are refused.
    limit: u64,
}

impl CommunityFetch {
    pub fn new() -> CommunityFetch {
        CommunityFetch::with_limit(MAX_WORLD_SIZE)
    }

    // recipes:
    /// The same fetcher with another body limit, for PC game recipes' bigger downloads.
    pub fn with_limit(limit: u64) -> CommunityFetch {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 10 && redirect_allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("redirect to a host pallago doesn't download from")
            }
        });
        let client = reqwest::Client::builder()
            .redirect(policy)
            .https_only(true)
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        CommunityFetch { client, limit }
    }
}

impl Default for CommunityFetch {
    fn default() -> Self {
        Self::new()
    }
}

impl Fetch for CommunityFetch {
    fn get(&self, url: String) -> BoxFuture<'_, Result<(u16, Vec<u8>), FetchError>> {
        // runfix-setup: one reader, which counts.
        Box::pin(async move { self.get_counting(url, &|_| {}).await })
    }

    // runfix-setup: counts each chunk as it arrives.
    fn get_counting<'a>(
        &'a self,
        url: String,
        got: &'a (dyn Fn(u64) + Send + Sync),
    ) -> BoxFuture<'a, Result<(u16, Vec<u8>), FetchError>> {
        Box::pin(async move {
            let failed = |e: reqwest::Error| {
                if e.is_connect() || e.is_timeout() {
                    FetchError::Offline
                } else {
                    FetchError::BadResponse
                }
            };
            let mut response = self.client.get(url).send().await.map_err(failed)?;
            let status = response.status().as_u16();
            if response.content_length().is_some_and(|n| n > self.limit) {
                return Err(FetchError::BadResponse);
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(failed)? {
                if (body.len() + chunk.len()) as u64 > self.limit {
                    return Err(FetchError::BadResponse);
                }
                body.extend_from_slice(&chunk);
                got(body.len() as u64);
            }
            Ok((status, body))
        })
    }
}

// ---------- World files ----------

/// What an `.apworld` holds: its one top-level package, and its manifest's game and version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldFile {
    pub package: String,
    pub game: Option<String>,
    pub version: Option<String>,
}

const MANIFEST_LIMIT: u64 = 64 * 1024;

pub const NOT_A_WORLD: &str = "Couldn't load: not a valid game file.";

/// Checks that `reader` is a zip with exactly one top-level folder, a Python package, as
/// Archipelago imports it. Reads the folder's `archipelago.json` when there is one.
pub fn inspect(reader: impl Read + Seek) -> Result<WorldFile, String> {
    let bad = || NOT_A_WORLD.to_string();
    let mut zip = zip::ZipArchive::new(reader).map_err(|_| bad())?;
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    let mut tops: Vec<&str> = names
        .iter()
        .filter(|n| !n.starts_with("__MACOSX/"))
        .filter_map(|n| n.split_once('/').map(|(top, _)| top))
        .collect();
    tops.sort_unstable();
    tops.dedup();
    let package = match tops.as_slice() {
        [one] => one.to_string(),
        _ => return Err(bad()),
    };
    let is_package = names
        .iter()
        .any(|n| *n == format!("{package}/__init__.py") || *n == format!("{package}/__init__.pyc"));
    // Archipelago imports `worlds.<file name>`, so a hyphen loads; the name stays one plain path
    // segment, and a leading "_" or "." is a folder Archipelago skips.
    let identifier = !package.is_empty()
        && !package.starts_with(['_', '.', '-'])
        && package
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if !is_package || !identifier {
        return Err(bad());
    }
    let mut manifest = serde_json::Map::new();
    if let Ok(mut file) = zip.by_name(&format!("{package}/archipelago.json")) {
        let mut text = Vec::new();
        // A manifest is a few hundred bytes; the limit keeps a zip bomb from filling memory.
        if (&mut file)
            .take(MANIFEST_LIMIT)
            .read_to_end(&mut text)
            .is_ok()
        {
            manifest = serde_json::from_slice(&text).unwrap_or_default();
        }
    }
    let field = |key: &str| {
        manifest
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    Ok(WorldFile {
        game: field("game"),
        version: field("world_version"),
        package,
    })
}

pub fn inspect_path(path: &Path) -> Result<WorldFile, String> {
    let file = fs::File::open(path).map_err(|_| NOT_A_WORLD.to_string())?;
    inspect(io::BufReader::new(file))
}

/// The folder Archipelago loads `.apworld` files from: `<user dir>/worlds` when Pallago gives
/// Archipelago its own user folder (the installed app), else Archipelago's own `custom_worlds`
/// (the dev helper). Mirrors `worlds/__init__.py`.
pub fn worlds_dir(helper: &HelperConfig) -> Option<PathBuf> {
    let env = &helper.environment;
    match env.get("PALLAGO_AP_USER_DIR") {
        Some(user) => Some(Path::new(user).join("worlds")),
        None => env
            .get("PYTHONPATH")
            .map(|ap| Path::new(ap).join("custom_worlds")),
    }
}

/// Writes the world as `<package>.apworld` (the name Archipelago imports it by), through a temp
/// file, replacing an older copy. Returns the file name.
pub fn install(worlds: &Path, bytes: &[u8], world: &WorldFile) -> io::Result<String> {
    fs::create_dir_all(worlds)?;
    let name = format!("{}.apworld", world.package);
    // A leading "." keeps Archipelago from loading the temp file if it starts meanwhile.
    let temp = worlds.join(format!(".{name}.tmp"));
    let mut file = fs::File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, worlds.join(&name)).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })?;
    Ok(name)
}

/// The `.apworld` files in a folder, sorted by name.
pub fn world_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e == "apworld")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.starts_with(['_', '.']))
        })
        .collect();
    files.sort();
    files
}

/// Moves each `.apworld` that isn't a zip into `disabled`: Archipelago stops loading every game
/// when one file in its worlds folder isn't a zip. Nothing is deleted. Returns where each went.
pub fn set_aside_broken(worlds: &Path, disabled: &Path) -> Vec<PathBuf> {
    let mut moved = Vec::new();
    for path in world_files(worlds) {
        let is_zip = fs::File::open(&path)
            .ok()
            .is_some_and(|f| zip::ZipArchive::new(io::BufReader::new(f)).is_ok());
        if is_zip || fs::create_dir_all(disabled).is_err() {
            continue;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let mut target = disabled.join(&name);
        let mut n = 1;
        while target.exists() {
            n += 1;
            target = disabled.join(format!("{n}-{name}"));
        }
        let ok = fs::rename(&path, &target).is_ok()
            || (fs::copy(&path, &target).is_ok() && fs::remove_file(&path).is_ok());
        if ok {
            moved.push(target);
        }
    }
    moved
}

/// Names the set of installed worlds, for the catalog's cache folder: "none", or 16 hex digits
/// over each file's name, size and modified time. Sets broken files aside first.
pub fn worlds_key(worlds: &Path, disabled: &Path) -> String {
    set_aside_broken(worlds, disabled);
    let files = world_files(worlds);
    if files.is_empty() {
        return "none".to_string();
    }
    let mut hash = Sha256::new();
    for path in files {
        let meta = fs::metadata(&path).ok();
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let line = format!(
            "{}\0{}\0{}\n",
            path.file_name().unwrap_or_default().to_string_lossy(),
            meta.map_or(0, |m| m.len()),
            modified
        );
        hash.update(line.as_bytes());
    }
    sha256_hex(&hash.finalize())[..16].to_string()
}

// ---------- What Pallago remembers ----------

/// Where an installed world came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorldSource {
    File { path: String },
    List { id: String, repo: String },
}

/// A world Pallago installed, keyed by its file name in settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRecord {
    pub game: String,
    pub version: String,
    pub sha256: String,
    pub source: WorldSource,
    /// The list's SHA-256 for a newer version whose file was changed after it was listed, so an
    /// older one was installed. That version isn't offered as an update until its entry changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_sha256: Option<String>,
    /// Installed anyway after its file was changed: not checked against the list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unchecked: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeFetch, temp_dir};
    use std::collections::BTreeMap;
    use std::io::Cursor;

    /// Recorded on 2026-12-13 from INDEX_URL: every version of seven worlds, chosen for their
    /// flags, version limits and hosts.
    const INDEX: &str = include_str!("community-index.json");

    fn by_id(list: &[Release]) -> BTreeMap<&str, &Release> {
        list.iter().map(|r| (r.id.as_str(), r)).collect()
    }

    #[test]
    fn versions_order_by_their_numbers() {
        assert!(version_key("1.2.10") > version_key("1.2.9"));
        assert_eq!(version_key("v1.0"), version_key("1"));
        assert_eq!(version_key("0.3.1b0"), vec![0, 3, 1]);
        assert_eq!(version_key("0.0.0+main"), Vec::<u64>::new());
        assert!(compatible(
            &version_key("0.6.9"),
            Some("0.6.6"),
            Some("0.6.99")
        ));
        assert!(!compatible(&version_key("0.6.9"), None, Some("0.6.4")));
        assert!(!compatible(&version_key("0.6.9"), Some("0.7.0"), None));
    }

    #[test]
    fn picks_the_newest_compatible_stable_github_release_of_each_world() {
        let list = releases(INDEX.as_bytes(), "0.6.9").unwrap();
        let ids = by_id(&list);
        // Newest of five stable versions, with its name and authors from `meta`.
        let sburb = ids["sburbelago"];
        assert_eq!(sburb.version, "2.1.0");
        assert_eq!(sburb.game, "SBURBelago");
        assert_eq!(sburb.repo, "SephDB/SBURBelago");
        assert_eq!(sburb.size, 4015);
        // The next three versions, newest first, for when the newest file was changed.
        let older: Vec<&str> = sburb.older.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(older.len(), OLDER_TRIED);
        assert!(
            older
                .windows(2)
                .all(|w| version_key(w[0]) > version_key(w[1]))
        );
        assert!(version_key(older[0]) < version_key(&sburb.version));
        assert!(
            sburb
                .older
                .iter()
                .all(|r| r.older.is_empty() && r.repo == sburb.repo)
        );
        assert_eq!(sburb.authors, vec!["SephDB".to_string()]);
        assert_eq!(ids["timerifters"].version, "1.0.13");
        // System Shock 2's newer releases are on codeberg.org: only its GitHub ones count.
        assert_eq!(ids["ss2"].version, "0.3.1b0");
        assert_eq!(ids["ss2"].repo, "Partatio/SS2-Apworld");
        // Flags travel with the release; the screen decides what to hide.
        assert!(ids["mgs"].after_dark);
        assert!(ids["arzette"].unready);
        // Only prereleases, or only for Archipelago up to 0.6.4: not offered.
        assert!(!ids.contains_key("superhot_mcd"));
        assert!(!ids.contains_key("options_select"));
        let games: Vec<&str> = list.iter().map(|r| r.game.as_str()).collect();
        let mut sorted = games.clone();
        sorted.sort_by_key(|g| g.to_lowercase());
        assert_eq!(games, sorted);
    }

    #[test]
    fn the_bundled_non_games_are_sorted_and_marked() {
        // A map keeps its keys sorted and once each, so writing it back gives the file only if the file does too.
        let map: std::collections::BTreeMap<String, String> =
            serde_json::from_str(NON_GAMES).unwrap();
        let sorted = serde_json::to_string_pretty(&map).unwrap();
        assert!(NON_GAMES.lines().eq(sorted.lines()), "sorted by id");
        assert!(!map.is_empty() && map.values().all(|reason| !reason.is_empty()));

        let index = INDEX.replace("\"sburbelago\"", "\"tracker\"");
        let list = releases(index.as_bytes(), "0.6.9").unwrap();
        let ids = by_id(&list);
        assert!(ids["tracker"].non_game);
        assert!(!ids["timerifters"].non_game);
    }

    #[test]
    fn an_older_archipelago_gets_the_versions_it_accepts() {
        let ids_for = |version: &str| {
            let list = releases(INDEX.as_bytes(), version).unwrap();
            list.into_iter()
                .map(|r| (r.id, r.version))
                .collect::<BTreeMap<_, _>>()
        };
        let old = ids_for("0.6.4");
        assert!(!old.contains_key("sburbelago")); // needs 0.6.6
        assert_eq!(old["options_select"], "0.1.0");
        assert!(releases(b"{ not json", "0.6.9").is_err());
    }

    #[test]
    fn entries_without_a_hash_or_in_another_shape_are_skipped() {
        let entry = |id: &str, hash: serde_json::Value, created: serde_json::Value| {
            serde_json::json!({"world": format!("https://github.com/o/{id}/releases/download/v1/{id}.apworld"),
                "size": 10, "hash_sha256": hash,
                "metadata": {"game": "", "id": id, "world_version": "1.0.0", "tag_version": "1.0.0", "created_at": created}})
        };
        let index = serde_json::json!({"index_version": 1, "meta": {}, "worlds": [
            entry("good", "AB".repeat(32).into(), serde_json::Value::Null),
            entry("unhashed", serde_json::Value::Null, "2026-01-01T00:00:00Z".into()),
            {"world": 5, "metadata": "odd"},
        ]});
        let list = releases(index.to_string().as_bytes(), "0.6.9").unwrap();
        assert_eq!(
            list.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["good"]
        );
        assert_eq!(list[0].sha256, "ab".repeat(32));
    }

    #[test]
    fn only_github_release_urls_and_hosts() {
        assert_eq!(
            release_repo("https://github.com/o/r/releases/download/v1/x.apworld").as_deref(),
            Some("o/r")
        );
        for bad in [
            "http://github.com/o/r/releases/download/v1/x.apworld",
            "https://codeberg.org/o/r/releases/download/v1/x.apworld",
            "https://github.com.evil.example/o/r/releases/download/v1/x.apworld",
            "https://github.com/o/r/archive/main.zip",
            "https://github.com/o/r/releases/download/../x.apworld",
        ] {
            assert_eq!(release_repo(bad), None, "{bad}");
        }
        let url = |s: &str| reqwest::Url::parse(s).unwrap();
        assert!(redirect_allowed(&url(
            "https://release-assets.githubusercontent.com/a?b=c"
        )));
        assert!(redirect_allowed(&url(
            "https://objects.githubusercontent.com/a"
        )));
        assert!(redirect_allowed(&url("https://github.com/a")));
        assert!(!redirect_allowed(&url(
            "http://release-assets.githubusercontent.com/a"
        )));
        assert!(!redirect_allowed(&url(
            "https://raw.githubusercontent.com/a"
        )));
        assert!(!redirect_allowed(&url("https://example.com/a")));
    }

    pub(crate) fn world_zip(package: &str, manifest: Option<&str>) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(format!("{package}/__init__.py"), options)
            .unwrap();
        zip.write_all(b"# a world\n").unwrap();
        if let Some(manifest) = manifest {
            zip.start_file(format!("{package}/archipelago.json"), options)
                .unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn release(bytes: &[u8]) -> Release {
        Release {
            id: "tiny".into(),
            game: "Tiny".into(),
            description: String::new(),
            authors: vec![],
            version: "1.0.0".into(),
            url: "https://github.com/o/tiny/releases/download/v1/tiny.apworld".into(),
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            repo: "o/tiny".into(),
            after_dark: false,
            non_game: false,
            unready: false,
            older: vec![],
        }
    }

    #[tokio::test]
    async fn downloads_only_what_the_index_promised() {
        let bytes = world_zip("tiny", None);
        let good = release(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&good.url, 200, bytes.clone());
        assert_eq!(
            download(fetch.as_ref(), &good, None).await.unwrap().bytes,
            bytes
        );

        // Another hash, another size, a failed response, a non-GitHub URL, too big.
        let wrong_hash = Release {
            sha256: sha256_hex(b"other"),
            ..good.clone()
        };
        assert!(
            download(fetch.as_ref(), &wrong_hash, None)
                .await
                .unwrap_err()
                .0
                .contains("changed after")
        );
        let wrong_size = Release {
            size: good.size + 1,
            ..good.clone()
        };
        assert!(
            download(fetch.as_ref(), &wrong_size, None)
                .await
                .unwrap_err()
                .0
                .contains("changed after")
        );
        let missing = Release {
            url: format!("{}x", good.url),
            ..good.clone()
        };
        assert!(
            download(fetch.as_ref(), &missing, None)
                .await
                .unwrap_err()
                .0
                .contains("failed")
        );
        let elsewhere = Release {
            url: "https://codeberg.org/o/r/releases/download/v1/t.apworld".into(),
            ..good.clone()
        };
        assert!(
            download(fetch.as_ref(), &elsewhere, None)
                .await
                .unwrap_err()
                .0
                .contains("GitHub")
        );
        let huge = Release {
            size: MAX_WORLD_SIZE + 1,
            url: format!("{}y", good.url),
            ..good.clone()
        };
        assert!(
            download(fetch.as_ref(), &huge, None)
                .await
                .unwrap_err()
                .0
                .contains("too big")
        );
        // The too-big and non-GitHub ones were never fetched.
        assert_eq!(fetch.asked().len(), 4);
        let offline = FakeFetch::new();
        offline.fail(&good.url, FetchError::Offline);
        assert!(
            download(offline.as_ref(), &good, None)
                .await
                .unwrap_err()
                .0
                .contains("connection")
        );
    }

    /// "tiny" 3.0.0 as listed, with 2.0.0 and 1.0.0 as its older versions.
    fn three_versions() -> (Release, [Vec<u8>; 3]) {
        let files = [
            world_zip("tiny", Some(r#"{"world_version": "3.0.0"}"#)),
            world_zip("tiny", Some(r#"{"world_version": "2.0.0"}"#)),
            world_zip("tiny", Some(r#"{"world_version": "1.0.0"}"#)),
        ];
        let at = |version: &str, bytes: &[u8]| Release {
            version: version.into(),
            url: format!("https://github.com/o/tiny/releases/download/v{version}/tiny.apworld"),
            ..release(bytes)
        };
        let mut newest = at("3.0.0", &files[0]);
        newest.older = vec![at("2.0.0", &files[1]), at("1.0.0", &files[2])];
        (newest, files)
    }

    #[tokio::test]
    async fn a_changed_newest_file_falls_back_to_the_newest_older_one_that_matches() {
        let (newest, files) = three_versions();
        let changed = b"changed after it was listed".to_vec();
        let fetch = FakeFetch::new();
        fetch.answer(&newest.url, 200, changed.clone());
        fetch.answer(&newest.older[0].url, 200, b"changed too".to_vec());
        fetch.answer(&newest.older[1].url, 200, files[2].clone());
        let got = download(fetch.as_ref(), &newest, None).await.unwrap();
        assert_eq!(got.bytes, files[2]);
        assert_eq!(got.release.version, "1.0.0");
        // What GitHub served instead, for installing it anyway.
        let seen = Changed {
            sha256: sha256_hex(&changed),
            size: changed.len() as u64,
        };
        assert_eq!(got.changed, Some(seen.clone()));

        // None matches: refused, saying what happened, with the changed file to offer.
        fetch.answer(&newest.older[1].url, 200, b"and this".to_vec());
        let (message, offer) = download(fetch.as_ref(), &newest, None).await.unwrap_err();
        assert_eq!(
            message,
            "Tiny 3.0.0 was changed after the community list recorded it, and no older version matches the list, so pallago didn't install it."
        );
        assert_eq!(offer, Some(seen));

        // A failed download isn't a changed file: nothing older is tried.
        let offline = FakeFetch::new();
        offline.fail(&newest.url, FetchError::Offline);
        offline.answer(&newest.older[0].url, 200, files[1].clone());
        let (message, offer) = download(offline.as_ref(), &newest, None).await.unwrap_err();
        assert!(message.contains("connection"));
        assert_eq!(offer, None);
        assert_eq!(offline.asked(), vec![newest.url.clone()]);
    }

    #[tokio::test]
    async fn a_fallback_goes_only_to_versions_newer_than_the_installed_one() {
        let (newest, files) = three_versions();
        let fetch = FakeFetch::new();
        fetch.answer(&newest.url, 200, b"changed".to_vec());
        fetch.answer(&newest.older[0].url, 200, files[1].clone());
        fetch.answer(&newest.older[1].url, 200, files[2].clone());
        // 2.0.0 installed: no older version is newer, so only the newest is downloaded.
        let (_, offer) = download(fetch.as_ref(), &newest, Some("2.0.0"))
            .await
            .unwrap_err();
        assert!(offer.is_some());
        assert_eq!(fetch.asked(), vec![newest.url.clone()]);
        // 1.0.0 installed: 2.0.0 is newer, and matches.
        let got = download(fetch.as_ref(), &newest, Some("1.0.0"))
            .await
            .unwrap();
        assert_eq!(got.release.version, "2.0.0");
    }

    #[tokio::test]
    async fn a_changed_file_is_installed_anyway_only_as_confirmed() {
        let (newest, _) = three_versions();
        let changed = world_zip("tiny", None);
        let fetch = FakeFetch::new();
        fetch.answer(&newest.url, 200, changed.clone());
        let sha = sha256_hex(&changed);
        let (bytes, chosen) = download_changed(fetch.as_ref(), &newest, "3.0.0", &sha)
            .await
            .unwrap();
        assert_eq!((bytes, chosen.version.as_str()), (changed, "3.0.0"));
        // Changed again since the player confirmed.
        fetch.answer(&newest.url, 200, b"again".to_vec());
        assert!(
            download_changed(fetch.as_ref(), &newest, "3.0.0", &sha)
                .await
                .unwrap_err()
                == Mismatch
        );
        // Only listed versions, only from GitHub releases.
        assert!(
            download_changed(fetch.as_ref(), &newest, "9.0.0", &sha)
                .await
                .is_err()
        );
        let elsewhere = Release {
            url: "https://example.com/tiny.apworld".into(),
            ..newest.clone()
        };
        assert!(
            download_changed(fetch.as_ref(), &elsewhere, "3.0.0", &sha)
                .await
                .unwrap_err()
                .message()
                .contains("GitHub")
        );
    }

    #[test]
    fn retroarch_stable_build_is_only_the_buildbot_stable_tree() {
        let stable =
            "https://buildbot.libretro.com/stable/1.22.2/apple/osx/universal/RetroArch_Metal.dmg";
        assert!(retroarch_stable_build(stable));
        for bad in [
            "http://buildbot.libretro.com/stable/1.22.2/apple/osx/universal/RetroArch_Metal.dmg",
            "https://buildbot.libretro.com/nightly/1.22.2/apple/osx/universal/RetroArch_Metal.dmg",
            "https://buildbot.libretro.com.evil.example/stable/1.22.2/x.dmg",
            "https://evilbuildbot.libretro.com/stable/1.22.2/x.dmg",
            "https://buildbot.libretro.com@evil.example/stable/1.22.2/x.dmg",
            "https://buildbot.libretro.com/stable/1.22.2/../x.dmg",
            "https://buildbot.libretro.com/stable/",
            "https://buildbot.libretro.com/stable/1.22.2",
            "https://buildbot.libretro.com/stable/1.22.2/x.dmg?y",
            "https://buildbot.libretro.com/stable/1.22.2/x.dmg#y",
            "https://buildbot.libretro.com/stable/1.22.2\\x.dmg",
        ] {
            assert!(!retroarch_stable_build(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn download_checked_takes_retroarch_only_from_the_stable_tree() {
        let bytes = b"retroarch".to_vec();
        let url = "https://buildbot.libretro.com/stable/1.22.2/linux/x86_64/RetroArch.7z";
        let fetch = FakeFetch::new();
        fetch.answer(url, 200, bytes.clone());
        let got = download_checked(
            fetch.as_ref(),
            url,
            bytes.len() as u64,
            &sha256_hex(&bytes),
            MAX_WORLD_SIZE,
            "RetroArch",
            &|_| {},
        )
        .await;
        assert_eq!(got.unwrap(), bytes);

        let nightly = url.replace("/stable/", "/nightly/");
        fetch.answer(&nightly, 200, bytes.clone());
        let refused = download_checked(
            fetch.as_ref(),
            &nightly,
            bytes.len() as u64,
            &sha256_hex(&bytes),
            MAX_WORLD_SIZE,
            "RetroArch",
            &|_| {},
        )
        .await;
        assert!(matches!(refused, Err(DownloadError::Refused(_))));
        assert!(!fetch.asked().contains(&nightly));
    }

    #[test]
    fn a_world_is_a_zip_with_one_package() {
        let manifest = r#"{"game": "Tiny Game", "world_version": "1.2.0"}"#;
        assert_eq!(
            inspect(Cursor::new(world_zip("tiny", Some(manifest)))).unwrap(),
            WorldFile {
                package: "tiny".into(),
                game: Some("Tiny Game".into()),
                version: Some("1.2.0".into())
            }
        );
        assert_eq!(
            inspect(Cursor::new(world_zip("tiny", None))).unwrap().game,
            None
        );
        // A manifest bigger than any real one (a zip bomb, say) is not read past the limit.
        let huge = format!(
            r#"{{"game": "Huge", "pad": "{}"}}"#,
            " ".repeat(MANIFEST_LIMIT as usize)
        );
        assert_eq!(
            inspect(Cursor::new(world_zip("tiny", Some(&huge))))
                .unwrap()
                .game,
            None
        );
        assert!(inspect(Cursor::new(b"not a zip".to_vec())).is_err());

        let mut two = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for name in ["a/__init__.py", "b/__init__.py"] {
            two.start_file(name, options).unwrap();
        }
        assert!(inspect(Cursor::new(two.finish().unwrap().into_inner())).is_err());
        let mut loose = zip::ZipWriter::new(Cursor::new(Vec::new()));
        loose.start_file("tiny/readme.txt", options).unwrap();
        assert!(inspect(Cursor::new(loose.finish().unwrap().into_inner())).is_err());
    }

    #[test]
    fn a_package_name_may_hold_a_hyphen_but_stays_one_plain_segment() {
        // Archipelago imports a world by its file's name, so "mm-recomp" loads.
        for good in ["mm-recomp", "vardrain--", "a_b-c1"] {
            assert_eq!(
                inspect(Cursor::new(world_zip(good, None))).unwrap().package,
                good
            );
        }
        for bad in [
            "-lead", "_private", ".hidden", "..", "a b", "a.b", "a\\b", "a:b",
        ] {
            assert!(
                inspect(Cursor::new(world_zip(bad, None))).is_err(),
                "{bad} was accepted"
            );
        }
    }

    #[test]
    fn installs_by_package_name_and_replaces_the_old_copy() {
        let dir = temp_dir("community-install");
        let worlds = dir.join("worlds");
        let v1 = world_zip("tiny", Some(r#"{"world_version": "1.0.0"}"#));
        let world = inspect(Cursor::new(v1.clone())).unwrap();
        assert_eq!(install(&worlds, &v1, &world).unwrap(), "tiny.apworld");
        let v2 = world_zip("tiny", Some(r#"{"world_version": "2.0.0"}"#));
        install(&worlds, &v2, &world).unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v2);
        assert_eq!(world_files(&worlds), vec![worlds.join("tiny.apworld")]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn worlds_key_follows_the_files_and_sets_broken_ones_aside() {
        let dir = temp_dir("community-key");
        let (worlds, disabled) = (dir.join("worlds"), dir.join("worlds-disabled"));
        assert_eq!(worlds_key(&worlds, &disabled), "none");
        fs::create_dir_all(&worlds).unwrap();
        fs::write(worlds.join("tiny.apworld"), world_zip("tiny", None)).unwrap();
        let one = worlds_key(&worlds, &disabled);
        assert_eq!(one.len(), 16);
        assert_eq!(worlds_key(&worlds, &disabled), one);
        fs::write(worlds.join("other.apworld"), world_zip("other", None)).unwrap();
        let two = worlds_key(&worlds, &disabled);
        assert_ne!(two, one);
        fs::write(worlds.join(".hidden.apworld"), b"ignored").unwrap();
        assert_eq!(worlds_key(&worlds, &disabled), two);

        // A file that isn't a zip would stop Archipelago loading any game: it moves, never deleted.
        fs::write(worlds.join("broken.apworld"), b"not a zip").unwrap();
        fs::create_dir_all(&disabled).unwrap();
        fs::write(disabled.join("broken.apworld"), b"an earlier one").unwrap();
        assert_eq!(worlds_key(&worlds, &disabled), two);
        assert!(!worlds.join("broken.apworld").exists());
        assert_eq!(
            fs::read(disabled.join("2-broken.apworld")).unwrap(),
            b"not a zip"
        );
        assert_eq!(
            fs::read(disabled.join("broken.apworld")).unwrap(),
            b"an earlier one"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn worlds_folder_follows_archipelagos_rule() {
        let config = |env: &[(&str, &str)]| HelperConfig {
            executable: "python".into(),
            arguments: vec![],
            working_directory: "/".into(),
            environment: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        };
        assert_eq!(
            worlds_dir(&config(&[
                ("PYTHONPATH", "/app/Archipelago"),
                ("PALLAGO_AP_USER_DIR", "/data/Archipelago")
            ])),
            Some(PathBuf::from("/data/Archipelago/worlds"))
        );
        assert_eq!(
            worlds_dir(&config(&[("PYTHONPATH", "/dev/Archipelago")])),
            Some(PathBuf::from("/dev/Archipelago/custom_worlds"))
        );
        assert_eq!(worlds_dir(&config(&[])), None);
    }
}
