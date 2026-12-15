//! Carrying out a recipe (see `recipe`): its checked downloads, what the player confirms, the
//! steps, the record of every file Pallago writes in the game folder, Remove, and the launch.
//!
//! Every file Pallago writes or replaces in the game folder is recorded in `data:journal.json`
//! before it is written, with a backup of anything replaced, so Remove can put it back even after
//! a crash. A `run` step's program changes the folder in ways Pallago can't list in advance, so
//! before the first run Pallago records a fingerprint of the whole folder (each path's size and
//! SHA-256) and, after Remove, names every path that differs from it. The files a recipe lists in
//! `protect` (ones its installer is known to replace or delete) are copied first and put back
//! exactly after the undo program. What is still left over is kept on record until the player
//! decides whether Pallago deletes it too.

use crate::api::RecipeProgress;
use crate::community::{DownloadError, download_checked, sha256_hex, version_key};
use crate::recipe::{
    Action, MAX_RECIPE_DOWNLOAD, Part, Place, Recipe, Root, Run, check_rel, fill, uses_room,
};
use crate::seams::{BoxFuture, Fetch};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const JOURNAL: &str = "journal.json";
const FINGERPRINT: &str = "fingerprint.json";
// runfix-setup:
/// Written beside the fingerprint only when its walk read every folder; without it (a walk that
/// failed somewhere, or a record from an earlier pallago) Remove deletes nothing new unasked.
const FINGERPRINT_COMPLETE: &str = "fingerprint-complete.json";
/// What Remove found left over, kept after Remove until the player decides.
const LEFTOVERS: &str = "leftovers.json";
/// The most an archive may unpack to: SMAPI's installer is 200 MB unpacked, the mod 37 MB.
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;
/// The most of a program's output kept in its log.
const MAX_LOG: usize = 1024 * 1024;

// runfix-setup:
/// Hears each stage of setting up or removing, and how far it is (`RecipeProgress`).
pub type Report<'a> = &'a (dyn Fn(RecipeProgress) + Send + Sync);

const CHECKING: &str = "Checking the game folder";
const OWNED: &str = "Removing what the game and mod loader added";

fn tell(report: Report, stage: &str, done: u64, total: u64) {
    report(RecipeProgress {
        stage: stage.to_string(),
        done,
        total,
    });
}

/// Where a recipe works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    /// The located game folder.
    pub game: PathBuf,
    /// `<app data>/recipes/<id>`, Pallago's own; Remove deletes it.
    pub data: PathBuf,
    /// Where downloads are kept by SHA-256, so setting up again needs no new download.
    pub cache: PathBuf,
    /// Where run steps' output goes; kept after Remove, so a failed setup can be looked into.
    pub logs: PathBuf,
}

impl Folders {
    fn root(&self, root: Root) -> &Path {
        match root {
            Root::Game => &self.game,
            Root::Data => &self.data,
        }
    }

    /// The place's path on disk, refused when any part of it below the root is a link.
    fn path(&self, place: &Place) -> Result<PathBuf, String> {
        safe_path(self.root(place.root), &place.path)
    }
}

/// `root/rel`, refused when any existing part of it below `root` is a symlink, so nothing is
/// read or written through a link.
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        path.push(part);
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "{} is a link, so pallago won't use it.",
                path.display()
            ));
        }
    }
    Ok(path)
}

fn sha_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut hash = sha2::Sha256::default();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => sha2::Digest::update(&mut hash, &buffer[..n]),
            Err(_) => return None,
        }
    }
    Some(
        sha2::Digest::finalize(hash)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

// ---------- Running programs ----------

/// One run of a program from a download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    /// None when it was killed or ended by a signal.
    pub code: Option<i32>,
    pub timed_out: bool,
    /// Its stdout and stderr.
    pub output: Vec<u8>,
}

/// Starts a run step's program and waits for it. The real one is `ProcessRunner`.
pub trait Runner: Send + Sync {
    fn run(&self, spec: RunSpec) -> BoxFuture<'_, io::Result<RunResult>>;
}

/// Runs the program directly (no shell), with Pallago's own environment, no input, and its
/// output captured; kills it at the timeout.
pub struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&self, spec: RunSpec) -> BoxFuture<'_, io::Result<RunResult>> {
        Box::pin(async move {
            let mut command = tokio::process::Command::new(&spec.program);
            command
                .args(&spec.args)
                .current_dir(&spec.dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            let child = command.spawn()?;
            match tokio::time::timeout(spec.timeout, child.wait_with_output()).await {
                Ok(output) => {
                    let output = output?;
                    let mut text = output.stdout;
                    text.extend_from_slice(&output.stderr);
                    Ok(RunResult {
                        code: output.status.code(),
                        timed_out: false,
                        output: text,
                    })
                }
                // Dropping the future dropped the child, which kill_on_drop ends.
                Err(_) => Ok(RunResult {
                    code: None,
                    timed_out: true,
                    output: Vec::new(),
                }),
            }
        })
    }
}

/// Starts the game and returns a future that ends when it exits. Pallago never stops it.
pub type Spawn = Arc<dyn Fn(&LaunchSpec) -> io::Result<BoxFuture<'static, ()>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
}

/// The real game start: a plain child process that outlives Pallago.
pub fn spawn_game() -> Spawn {
    Arc::new(|spec: &LaunchSpec| {
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let mut child = command.spawn()?;
        Ok(Box::pin(async move {
            let _ = child.wait().await;
        }) as BoxFuture<'static, ()>)
    })
}

// ---------- Downloads ----------

/// The downloads `names`, from the cache when there and intact, else fetched and checked.
pub async fn fetch_downloads(
    fetch: &dyn Fetch,
    recipe: &Recipe,
    names: &BTreeSet<String>,
    cache: &Path,
    report: Report<'_>, // runfix-setup
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut out = BTreeMap::new();
    for name in names {
        let Some(d) = recipe.downloads.get(name) else {
            continue;
        };
        let cached = cache.join(&d.sha256);
        let bytes = match fs::read(&cached) {
            Ok(bytes) if bytes.len() as u64 == d.size && sha256_hex(&bytes) == d.sha256 => bytes,
            _ => {
                let file = d.url.rsplit('/').next().unwrap_or(name);
                // runfix-setup:
                let stage = format!("Downloading {file}");
                tell(report, &stage, 0, d.size);
                let bytes = download_checked(
                    fetch,
                    &d.url,
                    d.size,
                    &d.sha256,
                    MAX_RECIPE_DOWNLOAD,
                    file,
                    &|got| tell(report, &stage, got.min(d.size), d.size),
                )
                .await
                .map_err(|e| match e {
                    DownloadError::Mismatch => format!(
                        "The download of {file} doesn't match the recipe, so pallago didn't use it."
                    ),
                    other => other.message(),
                })?;
                // A cache that can't be written only costs a download next time.
                if fs::create_dir_all(cache).is_ok() {
                    let temp = cache.join(format!(".{}.tmp", d.sha256));
                    if fs::write(&temp, &bytes).is_ok() {
                        let _ = fs::rename(&temp, &cached);
                    }
                }
                bytes
            }
        };
        out.insert(name.clone(), bytes);
    }
    Ok(out)
}

/// The downloads the steps that will run need.
pub fn needed_downloads(recipe: &Recipe, skip_loader: bool) -> BTreeSet<String> {
    recipe
        .steps
        .iter()
        .filter(|s| !(skip_loader && s.part == Part::Loader))
        .filter_map(|s| match &s.action {
            Action::Unpack { from, .. } => Some(from.clone()),
            _ => None,
        })
        .collect()
}

/// One file from an archive.
struct Entry {
    name: String,
    bytes: Vec<u8>,
    mode: Option<u32>,
}

/// Every file in the zip, or in the zip `inner` inside it. Refuses links, encrypted entries,
/// names that aren't plain relative paths, and more than `MAX_UNPACKED` bytes.
fn archive_files(bytes: &[u8], inner: Option<&str>) -> Result<Vec<Entry>, String> {
    let bad = |m: &str| format!("The download isn't the archive pallago expected: {m}.");
    let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes)).map_err(|_| bad("not a zip"))?;
    if let Some(inner) = inner {
        let mut nested = Vec::new();
        zip.by_name(inner)
            .map_err(|_| bad(&format!("{inner} is missing")))?
            .take(MAX_RECIPE_DOWNLOAD + 1)
            .read_to_end(&mut nested)
            .map_err(|_| bad(&format!("{inner} can't be read")))?;
        if nested.len() as u64 > MAX_RECIPE_DOWNLOAD {
            return Err(bad(&format!("{inner} is too big")));
        }
        return archive_files(&nested, None);
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|_| bad("an entry can't be read"))?;
        let name = entry.name().to_string();
        if entry.encrypted() {
            return Err(bad(&format!("{name} is encrypted")));
        }
        let mode = entry.unix_mode();
        if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(bad(&format!("{name} is a link")));
        }
        if entry.is_dir() {
            check_rel(name.trim_end_matches('/'), false).map_err(|e| bad(&e))?;
            continue;
        }
        check_rel(&name, false).map_err(|e| bad(&e))?;
        let mut data = Vec::new();
        (&mut entry)
            .take(MAX_UNPACKED - total + 1)
            .read_to_end(&mut data)
            .map_err(|_| bad(&format!("{name} can't be read")))?;
        total += data.len() as u64;
        if total > MAX_UNPACKED {
            return Err(bad("it unpacks to more than 1 GB"));
        }
        out.push(Entry {
            name,
            bytes: data,
            mode: mode.map(|m| m & 0o777),
        });
    }
    Ok(out)
}

// ---------- The record ----------

/// A file in the game folder that Pallago replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub sha256: String,
    /// Under the data folder.
    pub backup: String,
}

/// A file Pallago wrote in the game folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    /// Relative to the game folder.
    pub path: String,
    pub part: Part,
    /// What Pallago wrote; None until a file with the room's details is first written.
    pub sha256: Option<String>,
    /// None when Pallago added the file.
    pub original: Option<Original>,
}

/// A folder of the game's Archipelago mod that was already there, from the player.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Relative to the game folder.
    pub folder: String,
    /// Its version, from its manifest.json, when it has one.
    pub version: Option<String>,
    /// The version the recipe pins.
    pub wanted: Option<String>,
}

impl Kept {
    pub fn matches(&self) -> bool {
        self.version.is_some() && self.version == self.wanted
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Journal {
    /// The SHA-256 of the recipe that set it up.
    pub recipe: String,
    pub game: PathBuf,
    /// False until every step finished.
    pub complete: bool,
    /// In the order written.
    pub files: Vec<Written>,
    /// Folders Pallago created in the game folder, outermost first.
    pub dirs: Vec<String>,
    /// Files Pallago wrote in the data folder -> their SHA-256.
    pub data: BTreeMap<String, String>,
    /// A run step ran, so Remove runs `undo_run` and compares the fingerprint.
    pub ran: bool,
    /// The mod loader was already installed by the player; its version when known.
    pub existing_loader: Option<Option<String>>,
    pub kept: Vec<Kept>,
    /// The recipe's `protect` files as they were before the first run.
    pub protected: Vec<Protected>,
}

/// A game-folder file the recipe's installer is known to replace or delete, as it was before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Protected {
    /// Relative to the game folder.
    pub path: String,
    /// None when it didn't exist.
    pub sha256: Option<String>,
    /// Its copy, under the data folder, when it existed.
    pub backup: Option<String>,
}

pub fn load_journal(data: &Path) -> Option<Journal> {
    let bytes = fs::read(data.join(JOURNAL)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// There is a journal, but it can't be read: Pallago then changes nothing, so its backups survive.
fn journal_unreadable(data: &Path) -> bool {
    data.join(JOURNAL).exists() && load_journal(data).is_none()
}

const UNREADABLE: &str =
    "pallago can't read its record of this setup, so it changed nothing in the game folder.";

/// Through a temp file and a rename, synced, so a crash leaves the old journal or the new one.
fn save_journal(data: &Path, journal: &Journal) -> Result<(), String> {
    save_record(data, JOURNAL, journal)
}

fn save_record(data: &Path, name: &str, value: &impl Serialize) -> Result<(), String> {
    let failed = |e: io::Error| format!("pallago couldn't write its record of the setup: {e}");
    fs::create_dir_all(data).map_err(failed)?;
    let temp = data.join(format!("{name}.tmp"));
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(io::Error::other)
        .map_err(failed)?;
    let mut file = fs::File::create(&temp).map_err(failed)?;
    file.write_all(&bytes).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    fs::rename(&temp, data.join(name)).map_err(failed)
}

// ---------- The game folder's fingerprint ----------

/// Each path in the folder (folders end with '/') -> "size sha256", "dir" or "link". Never
/// follows a link.
pub fn fingerprint(folder: &Path) -> BTreeMap<String, String> {
    walk(folder, true).0
}

// runfix-setup:
/// The fingerprint, with files' values "file" unless `hash`, and whether the walk read every
/// folder and entry: a walk that read nothing of a folder that has the game counts as failed.
fn walk(folder: &Path, hash: bool) -> (BTreeMap<String, String>, bool) {
    let mut out = BTreeMap::new();
    let mut complete = true;
    let mut stack = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            complete = false;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let Ok(kind) = entry.file_type() else {
                complete = false;
                continue;
            };
            if kind.is_symlink() {
                out.insert(rel, "link".into());
            } else if kind.is_dir() {
                out.insert(format!("{rel}/"), "dir".into());
                stack.push((path, rel));
            } else if !hash {
                out.insert(rel, "file".into());
            } else {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let sha = sha_file(&path).unwrap_or_default();
                out.insert(rel, format!("{size} {sha}"));
            }
        }
    }
    let complete = complete && !out.is_empty();
    (out, complete)
}

// ---------- Mods already there, and the player's own loader ----------

/// A SMAPI-style manifest.json's "Version", or None.
fn manifest_version(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v.get("Version")?.as_str().map(|s| s.trim().to_string())
}

/// The ProductVersion in a .NET assembly's version resource, without a "+commit" suffix.
pub fn product_version(bytes: &[u8]) -> Option<String> {
    let key: Vec<u8> = "ProductVersion\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let at = bytes.windows(key.len()).position(|w| w == key)? + key.len();
    let words: Vec<u16> = bytes[at..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .skip_while(|w| *w == 0)
        .take_while(|w| *w != 0)
        .take(64)
        .collect();
    let text = String::from_utf16(&words).ok()?;
    let version = text.split('+').next()?.trim().to_string();
    (!version.is_empty() && version.starts_with(|c: char| c.is_ascii_digit())).then_some(version)
}

/// What Pallago knows about the mod loader in the game folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loader {
    /// The recipe has no loader steps.
    NotNeeded,
    Missing,
    /// Installed by Pallago's setup.
    Ours,
    /// The player installed it; `ok` when its version is new enough (or can't be checked).
    Theirs {
        version: Option<String>,
        ok: bool,
    },
}

/// The loader counts as the player's own when the game's start program is there and Pallago's
/// journal doesn't say Pallago installed it.
pub fn loader_state(recipe: &Recipe, folders: &Folders, journal: Option<&Journal>) -> Loader {
    if !recipe.steps.iter().any(|s| s.part == Part::Loader) {
        return Loader::NotNeeded;
    }
    let present = folders
        .path(&recipe.program)
        .is_ok_and(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file()));
    let ours = journal.is_some_and(|j| j.ran || j.files.iter().any(|f| f.part == Part::Loader));
    match (present, ours) {
        (false, _) => Loader::Missing,
        (true, true) => Loader::Ours,
        (true, false) => {
            let version = recipe.loader.as_ref().and_then(|check| {
                let path = folders.path(&check.version_file).ok()?;
                product_version(&fs::read(path).ok()?)
            });
            let ok = match (&recipe.loader, &version) {
                (Some(check), Some(v)) => version_key(v) >= version_key(&check.minimum),
                (Some(_), None) => false,
                (None, _) => true,
            };
            Loader::Theirs { version, ok }
        }
    }
}

// ---------- Planning ----------

enum Content {
    Bytes(Vec<u8>, Option<u32>),
    /// A template with the room's details, written when the game starts.
    Room,
}

struct Planned {
    place: Place,
    content: Content,
}

/// The files one unpack, copy or write step writes, given what earlier steps planned. A mod
/// folder already in the game folder that Pallago didn't write is left out and reported.
fn plan_step(
    action: &Action,
    part: Part,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    earlier: &[Planned],
    ours: &BTreeSet<String>,
    kept: &mut Vec<Kept>,
) -> Result<Vec<Planned>, String> {
    let values = template_values(folders, None);
    match action {
        Action::Unpack { from, inner, into } => {
            let bytes = downloads
                .get(from)
                .ok_or_else(|| format!("The download {from} is missing."))?;
            let entries = archive_files(bytes, inner.as_deref())?;
            let mut skip: BTreeSet<String> = BTreeSet::new();
            if into.root == Root::Game && part == Part::Mod {
                // shortcut: a mod already there is recognised by SMAPI's manifest.json, the only
                // loader so far; a second game's loader may need its own rule.
                let tops: BTreeSet<&str> = entries
                    .iter()
                    .filter_map(|e| e.name.split_once('/').map(|(top, _)| top))
                    .collect();
                for top in tops {
                    let folder = into.join(top);
                    let path = folders.path(&folder)?;
                    let ours_inside = ours
                        .iter()
                        .any(|p| p == &folder.path || p.starts_with(&format!("{}/", folder.path)));
                    if path.exists() && !ours_inside {
                        let manifest = format!("{top}/manifest.json");
                        let wanted = entries
                            .iter()
                            .find(|e| e.name == manifest)
                            .and_then(|e| manifest_version(&e.bytes));
                        let version = fs::read(path.join("manifest.json"))
                            .ok()
                            .and_then(|b| manifest_version(&b));
                        kept.push(Kept {
                            folder: folder.path.clone(),
                            version,
                            wanted,
                        });
                        skip.insert(top.to_string());
                    }
                }
            }
            Ok(entries
                .into_iter()
                .filter(|e| {
                    !e.name
                        .split_once('/')
                        .is_some_and(|(t, _)| skip.contains(t))
                })
                .map(|e| Planned {
                    place: into.join(&e.name),
                    content: Content::Bytes(e.bytes, e.mode),
                })
                .collect())
        }
        Action::Copy { from, to } => {
            let earlier = earlier.iter().rev().find(|p| p.place == *from);
            let content = match earlier {
                Some(Planned {
                    content: Content::Bytes(bytes, mode),
                    ..
                }) => Content::Bytes(bytes.clone(), *mode),
                Some(_) => {
                    return Err(format!(
                        "{} isn't written until the game starts.",
                        from.show()
                    ));
                }
                None => {
                    let path = folders.path(from)?;
                    let meta = fs::symlink_metadata(&path)
                        .ok()
                        .filter(|m| m.is_file() && m.len() <= MAX_RECIPE_DOWNLOAD)
                        .ok_or_else(|| format!("{} is missing.", path.display()))?;
                    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    Content::Bytes(bytes, mode_of(&meta))
                }
            };
            Ok(vec![Planned {
                place: to.clone(),
                content,
            }])
        }
        Action::Write { to, text } => Ok(vec![Planned {
            place: to.clone(),
            content: if uses_room(text) {
                Content::Room
            } else {
                Content::Bytes(fill(text, &values).into_bytes(), None)
            },
        }]),
        Action::Run(_) => Ok(Vec::new()),
    }
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(meta.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn mode_of(_: &fs::Metadata) -> Option<u32> {
    None
}

/// The room's details, for templates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub address: String,
    pub slot: String,
    pub password: String,
}

fn template_values(folders: &Folders, room: Option<&Room>) -> BTreeMap<&'static str, String> {
    let mut values = BTreeMap::from([
        ("game", folders.game.to_string_lossy().into_owned()),
        ("data", folders.data.to_string_lossy().into_owned()),
    ]);
    if let Some(room) = room {
        values.insert("address", room.address.clone());
        values.insert("slot", room.slot.clone());
        values.insert("password", room.password.clone());
    }
    values
}

/// A run step as the confirmation shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunShown {
    /// Its file name.
    pub program: String,
    /// The release it comes from.
    pub release: String,
    pub args: Vec<String>,
}

/// What setup will do, for the player to confirm before anything is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// Files Pallago itself adds and replaces in the game folder, relative to it.
    pub add: Vec<String>,
    pub replace: Vec<String>,
    /// Programs from the downloads that will run and change the game folder.
    pub runs: Vec<RunShown>,
    /// The player's own mod loader, used as it is.
    pub existing_loader: Option<Loader>,
    /// Mod folders already there, left alone.
    pub kept: Vec<Kept>,
}

/// Works out what `install` would do, writing nothing.
pub fn preview(
    recipe: &Recipe,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
) -> Result<Preview, String> {
    let journal = load_journal(&folders.data);
    // Setting up again removes Pallago's files first, so they count as not there.
    let ours: BTreeSet<String> = journal
        .iter()
        .flat_map(|j| j.files.iter().filter(|f| f.original.is_none()))
        .map(|f| f.path.clone())
        .collect();
    let loader = loader_state(recipe, folders, journal.as_ref());
    let skip_loader = matches!(loader, Loader::Theirs { .. });
    let mut out = Preview {
        existing_loader: skip_loader.then_some(loader),
        ..Preview::default()
    };
    let mut planned: Vec<Planned> = Vec::new();
    for step in recipe
        .steps
        .iter()
        .filter(|s| !(skip_loader && s.part == Part::Loader))
    {
        if let Action::Run(run) = &step.action {
            out.runs.push(run_shown(recipe, run, folders));
            continue;
        }
        let files = plan_step(
            &step.action,
            step.part,
            folders,
            downloads,
            &planned,
            &ours,
            &mut out.kept,
        )?;
        planned.extend(files);
    }
    let mut seen = BTreeSet::new();
    for p in planned.iter().filter(|p| p.place.root == Root::Game) {
        if !seen.insert(p.place.path.clone()) {
            continue;
        }
        let there = folders
            .path(&p.place)?
            .symlink_metadata()
            .is_ok_and(|m| m.is_file());
        if there && !ours.contains(&p.place.path) {
            out.replace.push(p.place.path.clone());
        } else {
            out.add.push(p.place.path.clone());
        }
    }
    Ok(out)
}

fn run_shown(recipe: &Recipe, run: &Run, folders: &Folders) -> RunShown {
    // The download whose unpacked folder holds the program.
    let release = recipe
        .steps
        .iter()
        .find_map(|s| match &s.action {
            Action::Unpack { from, into, .. } if run.program.is_in(into) => {
                recipe.downloads.get(from).map(|d| d.url.clone())
            }
            _ => None,
        })
        .unwrap_or_default();
    let values = template_values(folders, None);
    RunShown {
        program: run
            .program
            .path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string(),
        release,
        args: run.args.iter().map(|a| fill(a, &values)).collect(),
    }
}

// ---------- Setting up ----------

/// Carries out the recipe. An existing setup is removed first. If a step fails, what was done
/// is undone and the error says why.
pub async fn install(
    recipe: &Recipe,
    recipe_hash: &str,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
    report: Report<'_>, // runfix-setup
) -> Result<Removal, String> {
    if journal_unreadable(&folders.data) {
        return Err(UNREADABLE.into());
    }
    let mut removal = Removal::default();
    // Setting up again is the player's answer to what an earlier Remove left over.
    keep_leftovers(&folders.data);
    if let Some(old) = load_journal(&folders.data) {
        let ours = old.ran && old.existing_loader.is_none();
        removal = remove(recipe, folders, downloads, runner, report).await;
        // Setting up over what's left would take the old loader for the player's own, and never
        // remove it.
        let loader_stayed = ours && loader_state(recipe, folders, None) != Loader::Missing;
        if let Some(problem) = &removal.problem {
            return Err(format!(
                "pallago couldn't remove its earlier setup first: {problem}"
            ));
        }
        if loader_stayed {
            return Err(
                "pallago removed its earlier setup first, but the mod loader it installed is still there. Remove it, then set up again."
                    .into(),
            );
        }
    }
    keep_leftovers(&folders.data);
    match install_steps(recipe, recipe_hash, folders, downloads, runner, report).await {
        Ok(()) => Ok(removal),
        Err(error) => {
            let undo = remove(recipe, folders, downloads, runner, report).await;
            let suffix = if undo.left.is_empty() && undo.problem.is_none() {
                " pallago put the game folder back as it was.".to_string()
            } else {
                let paths: Vec<&str> = undo.left.iter().take(5).map(|l| l.path.as_str()).collect();
                format!(
                    " pallago undid what it could; still different: {}.",
                    if paths.is_empty() {
                        "see the log".to_string()
                    } else {
                        paths.join(", ")
                    }
                )
            };
            Err(format!("{error}{suffix}"))
        }
    }
}

async fn install_steps(
    recipe: &Recipe,
    recipe_hash: &str,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
    report: Report<'_>, // runfix-setup
) -> Result<(), String> {
    let loader = loader_state(recipe, folders, None);
    let skip_loader = matches!(loader, Loader::Theirs { .. });
    let mut journal = Journal {
        recipe: recipe_hash.to_string(),
        game: folders.game.clone(),
        existing_loader: match loader {
            Loader::Theirs { version, .. } => Some(version),
            _ => None,
        },
        ..Journal::default()
    };
    save_journal(&folders.data, &journal)?;
    let will_run = recipe
        .steps
        .iter()
        .any(|s| matches!(s.action, Action::Run(_)) && !(skip_loader && s.part == Part::Loader));
    if will_run {
        // Before anything changes, so Remove can compare the whole folder with it.
        tell(report, CHECKING, 0, 0); // runfix-setup
        // runfix-setup: the marker goes first and comes back only for a complete walk.
        let _ = fs::remove_file(folders.data.join(FINGERPRINT_COMPLETE));
        let (before, complete) = walk(&folders.game, true);
        save_record(&folders.data, FINGERPRINT, &before)?;
        if complete {
            save_record(&folders.data, FINGERPRINT_COMPLETE, &true)?;
        }
        // Saved with `ran`, below, before the first run starts.
        journal.protected = keep_protected(recipe, folders)?;
    }
    let mut planned: Vec<Planned> = Vec::new();
    for (n, step) in recipe.steps.iter().enumerate() {
        if skip_loader && step.part == Part::Loader {
            continue;
        }
        if let Action::Run(run) = &step.action {
            if !journal.ran {
                journal.ran = true;
                save_journal(&folders.data, &journal)?;
            }
            tell(report, "Running the installer", 0, 0); // runfix-setup
            run_program(run, folders, &journal, runner, &format!("step-{}", n + 1)).await?;
            if step.part == Part::Loader
                && loader_state(recipe, folders, Some(&journal)) != Loader::Ours
            {
                return Err(format!(
                    "{} finished but didn't install the mod loader.",
                    run_shown(recipe, run, folders).program
                ));
            }
            continue;
        }
        let ours: BTreeSet<String> = journal.files.iter().map(|f| f.path.clone()).collect();
        let files = plan_step(
            &step.action,
            step.part,
            folders,
            downloads,
            &planned,
            &ours,
            &mut journal.kept,
        )?;
        write_files(&files, step.part, folders, &mut journal, report)?;
        planned.extend(files);
    }
    journal.complete = true;
    save_journal(&folders.data, &journal)
}

/// Copies each `protect` file into the data folder, or notes that it doesn't exist.
fn keep_protected(recipe: &Recipe, folders: &Folders) -> Result<Vec<Protected>, String> {
    let mut out = Vec::new();
    for (n, rel) in recipe.protect.iter().enumerate() {
        let path = safe_path(&folders.game, rel)?;
        let failed =
            |e: io::Error| format!("pallago couldn't keep a copy of {}: {e}", path.display());
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => out.push(Protected {
                path: rel.clone(),
                sha256: None,
                backup: None,
            }),
            Err(e) => return Err(failed(e)),
            Ok(meta) if !meta.is_file() => {
                return Err(format!(
                    "{} is in the way: it isn't a file.",
                    path.display()
                ));
            }
            Ok(_) => {
                let backup = format!("backup/protect-{n}");
                let to = folders.data.join(&backup);
                fs::create_dir_all(folders.data.join("backup")).map_err(failed)?;
                fs::copy(&path, &to).map_err(failed)?;
                sync(&to).map_err(failed)?;
                let sha = sha_file(&to).filter(|sha| sha_file(&path).as_ref() == Some(sha));
                let sha = sha.ok_or_else(|| failed(io::Error::other("the copy doesn't match")))?;
                out.push(Protected {
                    path: rel.clone(),
                    sha256: Some(sha),
                    backup: Some(backup),
                });
            }
        }
    }
    Ok(out)
}

/// Records the files in the journal (with backups of what they replace), saves it, then writes
/// them.
fn write_files(
    files: &[Planned],
    part: Part,
    folders: &Folders,
    journal: &mut Journal,
    report: Report<'_>, // runfix-setup
) -> Result<(), String> {
    let failed =
        |path: &Path, e: io::Error| format!("pallago couldn't write {}: {e}", path.display());
    // 1. The record, and backups, before anything in the game folder changes.
    for file in files {
        let path = folders.path(&file.place)?;
        let sha = match &file.content {
            Content::Bytes(bytes, _) => Some(sha256_hex(bytes)),
            Content::Room => None,
        };
        if file.place.root == Root::Data {
            continue;
        }
        if let Some(known) = journal.files.iter_mut().find(|f| f.path == file.place.path) {
            known.sha256 = sha;
            continue;
        }
        for dir in parents(&file.place.path) {
            let there = safe_path(&folders.game, &dir)?.exists();
            if !there && !journal.dirs.contains(&dir) {
                journal.dirs.push(dir);
            }
        }
        let meta = fs::symlink_metadata(&path).ok();
        if meta.as_ref().is_some_and(|m| !m.is_file()) {
            return Err(format!(
                "{} is in the way: it isn't a file.",
                path.display()
            ));
        }
        let original = match meta {
            None => None,
            Some(_) => {
                let backup = format!("backup/{}", journal.files.len());
                let to = folders.data.join(&backup);
                fs::create_dir_all(folders.data.join("backup")).map_err(|e| failed(&to, e))?;
                fs::copy(&path, &to).map_err(|e| failed(&to, e))?;
                sync(&to).map_err(|e| failed(&to, e))?;
                Some(Original {
                    sha256: sha_file(&to).unwrap_or_default(),
                    backup,
                })
            }
        };
        journal.files.push(Written {
            path: file.place.path.clone(),
            part,
            sha256: sha,
            original,
        });
    }
    save_journal(&folders.data, journal)?;
    // 2. The files.
    for (n, file) in files.iter().enumerate() {
        tell(report, "Copying files", n as u64, files.len() as u64); // runfix-setup
        let Content::Bytes(bytes, mode) = &file.content else {
            continue;
        };
        let path = folders.path(&file.place)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
        }
        write_file(&path, bytes, *mode).map_err(|e| failed(&path, e))?;
        if file.place.root == Root::Data {
            journal
                .data
                .insert(file.place.path.clone(), sha256_hex(bytes));
        }
    }
    save_journal(&folders.data, journal)
}

/// "a", "a/b" for "a/b/c".
fn parents(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).map(|n| parts[..n].join("/")).collect()
}

fn write_file(path: &Path, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        // Keep the archive's bits, but never leave a file the player can't read or replace.
        fs::set_permissions(path, fs::Permissions::from_mode((mode & 0o777) | 0o600))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// Runs a program Pallago unpacked from a download, after checking it is still exactly that file.
async fn run_program(
    run: &Run,
    folders: &Folders,
    journal: &Journal,
    runner: &dyn Runner,
    log: &str,
) -> Result<(), String> {
    let name = run
        .program
        .path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let path = folders.path(&run.program)?;
    let expected = journal.data.get(&run.program.path);
    if expected.is_none() || sha_file(&path).as_ref() != expected {
        return Err(format!(
            "{name} isn't the file pallago unpacked, so it didn't run it."
        ));
    }
    let values = template_values(folders, None);
    let spec = RunSpec {
        args: run.args.iter().map(|a| fill(a, &values)).collect(),
        dir: path.parent().map(Path::to_path_buf).unwrap_or_default(),
        program: path,
        timeout: run.timeout,
    };
    let result = runner
        .run(spec.clone())
        .await
        .map_err(|e| format!("{name} couldn't start: {e}"))?;
    let log_path = folders.logs.join(format!("{log}.log"));
    let _ = fs::create_dir_all(&folders.logs);
    let mut text = format!("{} {}\n", spec.program.display(), spec.args.join(" ")).into_bytes();
    text.extend_from_slice(&result.output[..result.output.len().min(MAX_LOG)]);
    let _ = fs::write(&log_path, text);
    if result.timed_out {
        return Err(format!(
            "{name} didn't finish within {} seconds. Its output is in {}.",
            run.timeout.as_secs(),
            log_path.display()
        ));
    }
    if result.code != Some(0) {
        let code = result.code.map_or("none".to_string(), |c| c.to_string());
        return Err(format!(
            "{name} failed (exit code {code}). Its output is in {}.",
            log_path.display()
        ));
    }
    Ok(())
}

// ---------- Remove ----------

/// A path in the game folder Remove didn't put back, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub path: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// Files Pallago added and deleted again.
    pub removed: Vec<String>,
    /// Files Pallago replaced and put back.
    pub restored: Vec<String>,
    pub left: Vec<Left>,
    /// Why the undo program couldn't run or failed, when it did.
    pub problem: Option<String>,
    /// The game folder was compared with its fingerprint and nothing differs.
    pub matches: bool,
}

/// What Remove left in the game folder that wasn't there before setup, kept until the player
/// decides whether Pallago deletes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftovers {
    pub game: PathBuf,
    /// The fingerprint from before setup.
    pub before: BTreeMap<String, String>,
    /// The paths Remove found that `before` doesn't have; folders end with '/'.
    pub paths: Vec<String>,
    /// Each of those paths' fingerprint entry when Remove found it: a file that changed since,
    /// or was put there later, is never deleted.
    #[serde(default)]
    pub seen: BTreeMap<String, String>,
}

/// Puts the game folder back: Pallago's own files first, from its journal; then the recipe's
/// `undo_run`, if a run step ran; then compares the folder with its fingerprint. Deletes the
/// data folder last. Never touches a file the journal doesn't list.
pub async fn remove(
    recipe: &Recipe,
    folders: &Folders,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
    report: Report<'_>, // runfix-setup
) -> Removal {
    let mut out = Removal::default();
    if journal_unreadable(&folders.data) {
        out.problem = Some(UNREADABLE.into());
        return out;
    }
    let Some(journal) = load_journal(&folders.data) else {
        // An offer to delete leftovers waits for the player's answer.
        if pending_leftovers(&folders.data).is_none() {
            let _ = fs::remove_dir_all(&folders.data);
        }
        return out;
    };
    // The journal's own game folder, which the player may have changed since in settings.
    let folders = Folders {
        game: journal.game.clone(),
        ..folders.clone()
    };
    undo_files(&journal, &folders, &mut out, report);
    if journal.ran {
        tell(report, "Running the uninstaller", 0, 0); // runfix-setup
        if let Some(undo) = &recipe.undo_run
            && let Err(e) = undo_program(recipe, undo, &folders, &journal, downloads, runner).await
        {
            // Keep the record, the unpacked program and the backups, so Remove can be tried again.
            out.problem = Some(e);
            return out;
        }
        put_back_protected(&journal, &folders, &mut out);
        let before = fs::read(folders.data.join(FINGERPRINT))
            .ok()
            .and_then(|b| serde_json::from_slice::<BTreeMap<String, String>>(&b).ok());
        if before.is_none() {
            out.problem = Some(
                "pallago's record of the game folder from before setup is missing, so it can't say what is still different."
                    .into(),
            );
        }
        if let Some(before) = before {
            // runfix-setup:
            // runfix-setup: only on a record that saw the whole folder; else everything new asks.
            if folders.data.join(FINGERPRINT_COMPLETE).is_file() {
                remove_owned(&recipe.owns, &before, &folders.game, &mut out, report);
            }
            let after = fingerprint(&folders.game);
            compare(&before, &after, &mut out);
            let paths: Vec<String> = after
                .keys()
                .filter(|p| !before.contains_key(*p))
                .cloned()
                .collect();
            if !paths.is_empty() {
                let seen = paths
                    .iter()
                    .filter_map(|p| Some((p.clone(), after.get(p)?.clone())))
                    .collect();
                let record = Leftovers {
                    game: folders.game.clone(),
                    before,
                    paths,
                    seen,
                };
                // The record goes first, so a crash leaves it or the whole data folder.
                if save_record(&folders.data, LEFTOVERS, &record).is_ok() {
                    clear_data_except(&folders.data, LEFTOVERS);
                    return out;
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&folders.data);
    out
}

// runfix-setup:
/// Deletes what wasn't in the folder before setup inside the folders the recipe owns, never
/// through a link, never a name `before` has in any case and never a file Remove left; then
/// each owned folder, and each folder above it, that setup made and that is empty now.
fn remove_owned(
    owns: &[String],
    before: &BTreeMap<String, String>,
    game: &Path,
    out: &mut Removal,
    report: Report<'_>,
) {
    let before_names: BTreeSet<String> = before
        .keys()
        .map(|p| p.trim_end_matches('/').to_lowercase())
        .collect();
    // What Remove already left alone (a file pallago wrote that the player changed) stays too.
    let kept: BTreeSet<String> = out.left.iter().map(|l| l.path.to_lowercase()).collect();
    let new = |rel: &str| {
        let rel = rel.to_lowercase();
        !before_names.contains(&rel) && !kept.contains(&rel)
    };
    let owned = |rel: &str| {
        owns.iter().any(|o| {
            rel == o
                || rel
                    .strip_prefix(o.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
    };
    tell(report, CHECKING, 0, 0);
    // Deepest first, so a folder's files go before it does.
    // Names and kinds only: Remove hashes the folder once, after this.
    let mut paths: Vec<String> = walk(game, false)
        .0
        .into_keys()
        .filter(|p| {
            let rel = p.trim_end_matches('/');
            owned(rel) && new(rel)
        })
        .collect();
    paths.sort_by(|a, b| b.cmp(a));
    for (n, path) in paths.iter().enumerate() {
        tell(report, OWNED, n as u64, paths.len() as u64);
        let rel = path.trim_end_matches('/');
        let Ok(on_disk) = safe_path(game, rel) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&on_disk) else {
            continue;
        };
        // A link stays, so the player is asked about it; nothing behind it is touched.
        let gone = if meta.is_dir() {
            fs::remove_dir(&on_disk).is_ok()
        } else {
            meta.is_file() && fs::remove_file(&on_disk).is_ok()
        };
        if gone {
            out.removed.push(path.clone());
        }
    }
    let mut above: Vec<String> = owns.iter().flat_map(|o| parents(o)).collect();
    above.sort_by(|a, b| b.cmp(a));
    above.dedup();
    for rel in above.iter().filter(|rel| new(rel)) {
        if let Ok(on_disk) = safe_path(game, rel)
            && fs::symlink_metadata(&on_disk).is_ok_and(|m| m.is_dir())
            && fs::remove_dir(&on_disk).is_ok()
        {
            out.removed.push(format!("{rel}/"));
        }
    }
}

/// Adds every path that differs from the fingerprint to `out.left`, once each, and sets
/// `out.matches` when none does.
fn compare(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>, out: &mut Removal) {
    let push = |out: &mut Removal, path: &str, why: &str| {
        if !out.left.iter().any(|l| l.path == path) {
            out.left.push(Left {
                path: path.to_string(),
                why: why.to_string(),
            });
        }
    };
    for (path, was) in before {
        match after.get(path) {
            None => push(out, path, "missing since setup"),
            Some(now) if now != was => push(out, path, "changed since setup"),
            _ => {}
        }
    }
    for path in after.keys().filter(|p| !before.contains_key(*p)) {
        push(out, path, "left over from setup");
    }
    out.matches = out.left.is_empty() && out.problem.is_none();
}

/// Deletes everything in the data folder but `keep`, the journal first: a crash part way then
/// leaves no journal pointing at backups that are gone.
fn clear_data_except(data: &Path, keep: &str) {
    let _ = fs::remove_file(data.join(JOURNAL));
    for entry in fs::read_dir(data).into_iter().flatten().flatten() {
        if entry.file_name() == keep {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

/// What the last Remove left over, while the player hasn't decided.
pub fn pending_leftovers(data: &Path) -> Option<Leftovers> {
    if data.join(JOURNAL).exists() {
        return None;
    }
    let bytes = fs::read(data.join(LEFTOVERS)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The player keeps what was left over: the record goes, and with no journal beside it, the
/// rest of the data folder (anything a crash left there).
pub fn keep_leftovers(data: &Path) {
    let _ = fs::remove_file(data.join(LEFTOVERS));
    if !data.join(JOURNAL).exists() {
        let _ = fs::remove_dir_all(data);
    }
}

/// Deletes what the last Remove left over: only paths it listed that the fingerprint from before
/// setup doesn't have and that are still as Remove found them, never through a link, then folders
/// left empty. Then compares the folder again and drops the record, unless a file couldn't be
/// deleted: then the record keeps just those, so the player can try again.
pub fn delete_leftovers(data: &Path) -> Result<Removal, String> {
    let record = pending_leftovers(data).ok_or("Nothing is left over from setup.")?;
    // On a case-insensitive disk, "A" and "a" are one file: never delete a name the fingerprint
    // has in any case.
    let before_names: BTreeSet<String> = record
        .before
        .keys()
        .map(|p| p.trim_end_matches('/').to_lowercase())
        .collect();
    let now = fingerprint(&record.game);
    let mut paths = record.paths.clone();
    // Deepest first, so a folder's files go before it does.
    paths.sort_by(|a, b| b.cmp(a));
    let mut out = Removal::default();
    let mut failed: Vec<String> = Vec::new();
    for path in &paths {
        let rel = path.trim_end_matches('/');
        if rel.is_empty()
            || check_rel(rel, false).is_err()
            || record.before.contains_key(path)
            || before_names.contains(&rel.to_lowercase())
            || record
                .seen
                .get(path)
                .is_none_or(|seen| now.get(path) != Some(seen))
        {
            continue;
        }
        let Ok(on_disk) = safe_path(&record.game, rel) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&on_disk) else {
            continue;
        };
        let gone = if path.ends_with('/') {
            // Only when empty: anything added since stays, and so does its folder.
            meta.is_dir() && fs::remove_dir(&on_disk).is_ok()
        } else {
            meta.is_file() && fs::remove_file(&on_disk).is_ok()
        };
        if gone {
            out.removed.push(path.clone());
        } else if meta.is_file() {
            failed.push(path.clone());
        }
    }
    out.removed.reverse();
    compare(&record.before, &fingerprint(&record.game), &mut out);
    // The files that couldn't go, and the folders holding them.
    let retry: Vec<String> = record
        .paths
        .iter()
        .filter(|p| {
            failed
                .iter()
                .any(|f| f == *p || (p.ends_with('/') && f.starts_with(*p)))
        })
        .cloned()
        .collect();
    let kept = !retry.is_empty()
        && save_record(
            data,
            LEFTOVERS,
            &Leftovers {
                paths: retry,
                ..record
            },
        )
        .is_ok();
    if !kept {
        keep_leftovers(data);
    }
    Ok(out)
}

fn undo_files(journal: &Journal, folders: &Folders, out: &mut Removal, report: Report<'_>) {
    let left = |out: &mut Removal, path: &str, why: &str| {
        out.left.push(Left {
            path: path.to_string(),
            why: why.to_string(),
        })
    };
    for (n, file) in journal.files.iter().rev().enumerate() {
        tell(
            report,
            "Removing pallago's files",
            n as u64,
            journal.files.len() as u64,
        ); // runfix-setup
        let Ok(path) = safe_path(&folders.game, &file.path) else {
            left(out, &file.path, "now inside a link");
            continue;
        };
        let meta = fs::symlink_metadata(&path).ok();
        if meta.as_ref().is_some_and(|m| !m.is_file()) {
            left(out, &file.path, "no longer a file");
            continue;
        }
        let now = sha_file(&path);
        if meta.is_some() && now.is_none() {
            left(out, &file.path, "couldn't be read");
            continue;
        }
        // Pallago's own bytes, or anything at all when setup stopped part way (a crash can leave
        // a half-written file). A room file Pallago hasn't written yet (no sha) is never its own.
        let unchanged =
            now.is_some() && file.sha256.is_some() && (!journal.complete || now == file.sha256);
        match &file.original {
            None => {
                if now.is_none() {
                    continue;
                }
                if !unchanged {
                    left(out, &file.path, "changed since pallago added it");
                } else if fs::remove_file(&path).is_ok() {
                    out.removed.push(file.path.clone());
                } else {
                    left(out, &file.path, "couldn't be deleted");
                }
            }
            Some(original) => {
                if now.as_ref() == Some(&original.sha256) {
                    out.restored.push(file.path.clone());
                    continue;
                }
                let backup = folders.data.join(&original.backup);
                if sha_file(&backup).as_ref() != Some(&original.sha256) {
                    left(out, &file.path, "pallago's backup of it is missing");
                } else if !(unchanged || now.is_none()) {
                    left(out, &file.path, "changed since pallago replaced it");
                } else if restore(&backup, &path).is_ok() {
                    out.restored.push(file.path.clone());
                } else {
                    left(out, &file.path, "couldn't be put back");
                }
            }
        }
    }
    for dir in journal.dirs.iter().rev() {
        if let Ok(path) = safe_path(&folders.game, dir) {
            // Only when empty: a folder holding anything else is the player's now.
            let _ = fs::remove_dir(path);
        }
    }
}

/// Puts each `protect` file back as it was before the first run: restored when missing or
/// different, deleted when it didn't exist. What fails shows in the fingerprint comparison.
fn put_back_protected(journal: &Journal, folders: &Folders, out: &mut Removal) {
    for file in &journal.protected {
        let Ok(path) = safe_path(&folders.game, &file.path) else {
            continue;
        };
        let meta = fs::symlink_metadata(&path).ok();
        if meta.as_ref().is_some_and(|m| !m.is_file()) {
            continue;
        }
        match (&file.sha256, &file.backup) {
            (Some(sha), Some(backup)) => {
                if sha_file(&path).as_ref() == Some(sha) {
                    continue;
                }
                let backup = folders.data.join(backup);
                if sha_file(&backup).as_ref() != Some(sha) {
                    continue;
                }
                let parent_ok = path.parent().is_none_or(|p| fs::create_dir_all(p).is_ok());
                if parent_ok && restore(&backup, &path).is_ok() {
                    out.restored.push(file.path.clone());
                }
            }
            (None, None) if meta.is_some() => {
                let gone = fs::remove_file(&path).is_ok();
                if gone {
                    out.removed.push(file.path.clone());
                }
            }
            // A record that can't be read as either: change nothing.
            _ => {}
        }
    }
}

/// Flushes a copied file to disk. Windows only flushes through a handle opened for writing.
fn sync(path: &Path) -> io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// Copies the backup over the file through a temp file beside it.
fn restore(backup: &Path, path: &Path) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".pallago-restore");
    let temp = PathBuf::from(temp);
    fs::copy(backup, &temp)?;
    sync(&temp)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// Runs `undo_run`, unpacking its download again first when the program Pallago unpacked is
/// gone or changed.
async fn undo_program(
    recipe: &Recipe,
    undo: &Run,
    folders: &Folders,
    journal: &Journal,
    downloads: &BTreeMap<String, Vec<u8>>,
    runner: &dyn Runner,
) -> Result<(), String> {
    let mut journal = journal.clone();
    let path = folders.path(&undo.program)?;
    let unpacked = journal.data.get(&undo.program.path);
    if unpacked.is_none_or(|want| sha_file(&path).as_ref() != Some(want)) {
        for step in &recipe.steps {
            if let Action::Unpack { into, .. } = &step.action
                && undo.program.is_in(into)
            {
                let mut kept = Vec::new();
                let files = plan_step(
                    &step.action,
                    step.part,
                    folders,
                    downloads,
                    &[],
                    &BTreeSet::new(),
                    &mut kept,
                )?;
                write_files(&files, step.part, folders, &mut journal, &|_| {})?;
            }
        }
    }
    run_program(undo, folders, &journal, runner, "undo").await
}

// ---------- Checking a setup ----------

/// How far setup got, as the checklist shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupCheck {
    pub journal: Option<Journal>,
    pub loader: Loader,
    /// Every file of the game's mod that Pallago wrote is still there, and any mod folder kept
    /// from the player has the pinned version.
    pub mod_ready: bool,
    /// Set up by this recipe, completely, and nothing in the record has gone missing.
    pub complete: bool,
}

/// Checks the record against the game folder: each time the checklist opens, so a game update
/// that removed the loader shows as needing setup again.
pub fn check(recipe: &Recipe, recipe_hash: &str, folders: &Folders) -> SetupCheck {
    let journal = load_journal(&folders.data).filter(|j| j.game == folders.game);
    let loader = loader_state(recipe, folders, journal.as_ref());
    let Some(j) = journal.as_ref() else {
        return SetupCheck {
            journal: None,
            loader,
            mod_ready: false,
            complete: false,
        };
    };
    let present = |path: &str| {
        safe_path(&folders.game, path)
            .is_ok_and(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
    };
    let files_there = j
        .files
        .iter()
        .filter(|f| f.sha256.is_some())
        .all(|f| present(&f.path));
    let kept_ok = j.kept.iter().all(|k| {
        let version = safe_path(&folders.game, &k.folder)
            .ok()
            .and_then(|p| fs::read(p.join("manifest.json")).ok())
            .and_then(|b| manifest_version(&b));
        version.is_some() && version == k.wanted
    });
    let mod_files = j.files.iter().any(|f| f.part == Part::Mod);
    let mod_ready = (mod_files || !j.kept.is_empty()) && files_there && kept_ok;
    let loader_ok = matches!(
        loader,
        Loader::NotNeeded | Loader::Ours | Loader::Theirs { ok: true, .. }
    );
    let complete = j.complete && j.recipe == recipe_hash && files_there && loader_ok;
    SetupCheck {
        journal,
        loader,
        mod_ready,
        complete,
    }
}

// ---------- Launch ----------

/// Writes the files that carry the room's details (recorded first), then says how to start
/// the game.
pub fn prepare_launch(
    recipe: &Recipe,
    folders: &Folders,
    room: &Room,
) -> Result<LaunchSpec, String> {
    let values = template_values(folders, Some(room));
    let mut journal = load_journal(&folders.data).ok_or("pallago hasn't set this game up yet.")?;
    for step in &recipe.steps {
        let Action::Write { to, text } = &step.action else {
            continue;
        };
        if !uses_room(text) {
            continue;
        }
        let file = Planned {
            place: to.clone(),
            content: Content::Bytes(fill(text, &values).into_bytes(), None),
        };
        write_files(&[file], step.part, folders, &mut journal, &|_| {})?;
    }
    let program = folders.path(&recipe.program)?;
    if !program.is_file() {
        return Err(format!(
            "{} is missing. Set the game up again.",
            program.display()
        ));
    }
    Ok(LaunchSpec {
        args: recipe.args.iter().map(|a| fill(a, &values)).collect(),
        dir: program.parent().map(Path::to_path_buf).unwrap_or_default(),
        program,
    })
}

#[cfg(test)]
#[path = "recipe_setup_tests.rs"]
pub(crate) mod tests;
