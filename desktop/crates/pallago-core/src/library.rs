//! The Library: every game Archipelago patches a ROM for (`catalog.py roms`), and which of their base
//! ROMs sit in the player's ROM folders, plain, zipped, headered or in another byte order. Scanning
//! only reads the folders: it never writes, copies, moves or renames a file there, and never follows
//! a symlink. A ROM Play can't use as is (zipped or fixed) is copied into Pallago's own data folder.

use crate::api::{LibraryFile, LibraryGame, LibraryView, Platform};
use crate::catalog::{CatalogError, CatalogRun};
use crate::play_checklist::supported_game;
use crate::seams::Os;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Files bigger than this are not hashed. The largest cartridge Archipelago patches is an N64 one
/// (at most 64 MiB); disc images are not patched this way, so hashing them would only cost time.
pub const MAX_ROM_SIZE: u64 = 64 * 1024 * 1024;
/// The Library lists at most this many unrecognised files; the rest are only counted.
pub const UNRECOGNISED_LIMIT: usize = 100;
pub const NO_HELPER: &str =
    "pallago's copy of Archipelago isn't installed, so it can't list games.";

/// One game from `catalog.py roms`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomGame {
    pub game: String,
    /// The base ROM's MD5s, lowercase hex; empty when Archipelago can't check it.
    pub hashes: Vec<String>,
    pub patch_file_endings: Vec<String>,
    /// Like ".sfc".
    pub rom_file_ending: String,
}

#[derive(Serialize, Deserialize)]
struct RomGames {
    version: String,
    games: Vec<RomGame>,
}

/// Asks catalog.py for the games, through `cache` (one file per Archipelago version) when given.
pub async fn rom_games(
    run: &CatalogRun,
    cache: Option<&Path>,
) -> Result<Vec<RomGame>, CatalogError> {
    let cached = cache
        .and_then(|file| fs::read(file).ok())
        .and_then(|data| serde_json::from_slice::<RomGames>(&data).ok());
    if let Some(cached) = cached {
        return Ok(cached.games);
    }
    let data = run(vec!["roms".to_string()], None).await?;
    let reply: RomGames = serde_json::from_slice(&data).map_err(|_| {
        let head = &data[..data.len().min(300)];
        CatalogError::Failed(format!("bad reply: {}", String::from_utf8_lossy(head)))
    })?;
    if let Some(file) = cache {
        // A cache that can't be written only costs a second run next time.
        if let Some(parent) = file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(&reply) {
            let _ = fs::write(file, bytes);
        }
    }
    Ok(reply.games)
}

/// Zips bigger than this are not opened: a zipped full cartridge set fits, and anything larger is
/// almost certainly a disc image or a backup, which would only cost time.
pub const MAX_ZIP_SIZE: u64 = 1024 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

/// How a file's bytes become the ROM Archipelago hashes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fix {
    /// The bytes as they are.
    #[default]
    None,
    /// Without a header of this many bytes: a SNES copier header (512) or an iNES header (16).
    Skip(u64),
    /// N64 byte-swapped (.v64): swap each pair of bytes.
    Swap16,
    /// N64 little-endian (.n64): reverse each 4-byte word.
    Swap32,
}

impl Fix {
    /// What the Library says about it, if anything.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Fix::None => None,
            Fix::Skip(_) => Some("header removed"),
            Fix::Swap16 | Fix::Swap32 => Some("byte order fixed"),
        }
    }
}

// library-frontend:
/// The console a ROM's file ending belongs to; anything unknown (or no ending) is Other.
pub fn platform_of(rom_file_ending: &str) -> Platform {
    match rom_file_ending.to_ascii_lowercase().as_str() {
        ".nes" => Platform::Nes,
        ".sfc" | ".smc" => Platform::Snes,
        ".z64" | ".n64" | ".v64" => Platform::N64,
        ".gb" => Platform::Gb,
        ".gbc" => Platform::Gbc,
        ".gba" => Platform::Gba,
        _ => Platform::Other,
    }
}

/// Where a ROM came from: a file in a ROM folder, or an entry inside a zip there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RomSource {
    /// The file in the folder: the zip itself for a zip entry.
    pub file: PathBuf,
    /// The entry's name inside the zip; None for a plain file.
    pub entry: Option<String>,
    pub fix: Fix,
}

impl RomSource {
    /// Play needs a plain file with the exact bytes, so a zipped or fixed ROM is copied first.
    pub fn needs_copy(&self) -> bool {
        self.entry.is_some() || self.fix != Fix::None
    }
}

/// What a scan looks for.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    /// File endings to read, lowercase with the dot: the games' ROM endings and the other names
    /// the same ROMs go by (.smc for .sfc; .v64 and .n64 for .z64).
    pub endings: BTreeSet<String>,
    /// Known MD5 (lowercase hex) -> the ROM ending of its game, for naming a copy.
    pub hashes: BTreeMap<String, String>,
}

/// The endings and hashes a scan looks for.
pub fn targets(games: &[RomGame]) -> Targets {
    let mut targets = Targets::default();
    for game in games.iter().filter(|g| !g.rom_file_ending.is_empty()) {
        let ending = game.rom_file_ending.to_ascii_lowercase();
        let aliases: &[&str] = match ending.as_str() {
            ".sfc" => &[".smc"],
            ".z64" => &[".v64", ".n64"],
            _ => &[],
        };
        targets
            .endings
            .extend(aliases.iter().map(|a| a.to_string()));
        for md5 in &game.hashes {
            targets
                .hashes
                .insert(md5.to_ascii_lowercase(), ending.clone());
        }
        targets.endings.insert(ending);
    }
    targets
}

/// What one pass over the folders found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// One source per known MD5, preferring a plain file that needs no copy.
    pub found: BTreeMap<String, RomSource>,
    /// Files and zip entries with a ROM ending whose MD5 matches no game.
    pub unrecognised: Vec<RomSource>,
}

impl Scan {
    fn add(&mut self, source: RomSource, forms: Vec<(Fix, String)>, targets: &Targets) {
        let Some((fix, md5)) = forms
            .into_iter()
            .find(|(_, md5)| targets.hashes.contains_key(md5))
        else {
            self.unrecognised.push(source);
            return;
        };
        let source = RomSource { fix, ..source };
        match self.found.get(&md5) {
            Some(kept) if !kept.needs_copy() || source.needs_copy() => {}
            _ => {
                self.found.insert(md5, source);
            }
        }
    }
}

/// Walks every folder and its subfolders, and the zips in them (not zips inside zips).
/// Symlinks are skipped, so nothing outside the folders is read. Unreadable files, folders, zips
/// and entries are skipped. Never writes.
pub fn scan(folders: &[PathBuf], targets: &Targets) -> Scan {
    let mut result = Scan::default();
    let mut seen = BTreeSet::new();
    for folder in folders {
        let mut stack = vec![folder.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(|e| e.file_name());
            // Reversed onto the stack, so subfolders are walked in name order.
            for entry in entries.into_iter().rev() {
                let path = entry.path();
                // DirEntry::file_type does not follow symlinks.
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Some(ending) = ending_of(&path.to_string_lossy()) else {
                    continue;
                };
                if !kind.is_file() || !seen.insert(path.clone()) {
                    continue;
                }
                let Ok(len) = entry.metadata().map(|m| m.len()) else {
                    continue;
                };
                if ending == ".zip" {
                    if len <= MAX_ZIP_SIZE {
                        scan_zip(&path, targets, &mut result);
                    }
                } else if targets.endings.contains(&ending) && len <= MAX_ROM_SIZE {
                    let Ok(file) = fs::File::open(&path) else {
                        continue;
                    };
                    if let Some(forms) = hash_forms(file, &ending, len) {
                        let source = RomSource {
                            file: path,
                            ..Default::default()
                        };
                        result.add(source, forms, targets);
                    }
                }
            }
        }
    }
    result
        .unrecognised
        .sort_by(|a, b| (&a.file, &a.entry).cmp(&(&b.file, &b.entry)));
    result
}

/// Hashes every entry with a ROM ending. Encrypted entries and ones in a compression this build
/// can't read fail to open or to read, and are skipped.
fn scan_zip(path: &Path, targets: &Targets, result: &mut Scan) {
    let Ok(mut archive) = fs::File::open(path)
        .map(zip::ZipArchive::new)
        .and_then(|a| a.map_err(io::Error::other))
    else {
        return;
    };
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else {
            continue;
        };
        let name = entry.name().to_string();
        let Some(ending) = ending_of(&name).filter(|e| targets.endings.contains(e)) else {
            continue;
        };
        if entry.is_dir() || entry.encrypted() || entry.size() > MAX_ROM_SIZE {
            continue;
        }
        let len = entry.size();
        if let Some(forms) = hash_forms(entry, &ending, len) {
            let source = RomSource {
                file: path.to_path_buf(),
                entry: Some(name),
                fix: Fix::None,
            };
            result.add(source, forms, targets);
        }
    }
}

/// ".sfc" for "Game (USA).SFC" or "roms/Game.sfc"; None without an ending.
fn ending_of(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next()?;
    let (_, ext) = base.rsplit_once('.')?;
    Some(format!(".{}", ext.to_ascii_lowercase()))
}

/// The ways these bytes could be the ROM Archipelago hashes, given the ending and the first bytes.
/// Each is there because a registered game needs it: SNES worlds hash without a 512-byte copier
/// header; The Legend of Zelda hashes the iNES file with its header, Mega Man 2 and 3 without it;
/// the N64 worlds hash the big-endian (.z64) order.
fn fixes(ending: &str, head: &[u8], len: u64) -> Vec<Fix> {
    match ending {
        ".sfc" | ".smc" if len % 1024 == 512 => vec![Fix::None, Fix::Skip(512)],
        ".nes" if head.starts_with(b"NES\x1a") => vec![Fix::None, Fix::Skip(16)],
        ".z64" | ".v64" | ".n64" => match head.get(..4) {
            Some([0x37, 0x80, 0x40, 0x12]) => vec![Fix::Swap16],
            Some([0x40, 0x12, 0x37, 0x80]) => vec![Fix::Swap32],
            _ => vec![Fix::None],
        },
        _ => vec![Fix::None],
    }
}

/// Reads up to `buffer.len()` bytes; fewer only at the end.
fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Streams the bytes once, 64 KiB at a time, and feeds each fix's form of them to `sink`. `len` is
/// the size the file system or the zip reports. `wanted` keeps one fix only (for writing a copy).
/// Fails past `MAX_ROM_SIZE`, so a zip entry that lies about its size can't run on.
fn stream(
    mut reader: impl Read,
    ending: &str,
    len: u64,
    wanted: Option<Fix>,
    mut sink: impl FnMut(Fix, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut buffer = vec![0; CHUNK];
    let mut read = fill(&mut reader, &mut buffer)?;
    let mut fixes = fixes(ending, &buffer[..read], len);
    if let Some(wanted) = wanted {
        fixes.retain(|f| *f == wanted);
    }
    if fixes.is_empty() {
        return Err(io::Error::other("the bytes no longer need that fix"));
    }
    let mut skipped = vec![0; fixes.len()];
    let mut scratch = Vec::new();
    let mut total = 0;
    while read > 0 {
        total += read as u64;
        if total > MAX_ROM_SIZE {
            return Err(io::Error::other("bigger than a ROM"));
        }
        // Every chunk but the last is full, and CHUNK is a multiple of 4, so swaps never split a word.
        for (fix, skipped) in fixes.iter().zip(skipped.iter_mut()) {
            sink(
                *fix,
                transform(*fix, &buffer[..read], skipped, &mut scratch),
            )?;
        }
        read = fill(&mut reader, &mut buffer)?;
    }
    Ok(())
}

/// One fix's form of a chunk. `skipped` counts header bytes already left out.
fn transform<'a>(
    fix: Fix,
    chunk: &'a [u8],
    skipped: &mut u64,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    match fix {
        Fix::None => chunk,
        Fix::Skip(header) => {
            let skip = (header - *skipped).min(chunk.len() as u64) as usize;
            *skipped += skip as u64;
            &chunk[skip..]
        }
        Fix::Swap16 | Fix::Swap32 => {
            let width = if fix == Fix::Swap16 { 2 } else { 4 };
            scratch.clear();
            scratch.extend_from_slice(chunk);
            for word in scratch.chunks_exact_mut(width) {
                word.reverse();
            }
            scratch
        }
    }
}

// library-frontend: shared with library_art.rs
pub(crate) fn hex(hasher: Md5) -> String {
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The MD5 of each form the bytes could take, in order: as they are first. None for an empty,
/// unreadable or oversized file.
fn hash_forms(reader: impl Read, ending: &str, len: u64) -> Option<Vec<(Fix, String)>> {
    let mut hashers: Vec<(Fix, Md5)> = Vec::new();
    stream(reader, ending, len, None, |fix, bytes| {
        match hashers.iter_mut().find(|(f, _)| *f == fix) {
            Some((_, hasher)) => hasher.update(bytes),
            None => hashers.push((fix, Md5::new_with_prefix(bytes))),
        }
        Ok(())
    })
    .ok()?;
    let forms: Vec<_> = hashers
        .into_iter()
        .map(|(fix, hasher)| (fix, hex(hasher)))
        .collect();
    (!forms.is_empty()).then_some(forms)
}

/// Streams the file through MD5, 64 KiB at a time.
fn md5_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(hasher))
}

/// Writes the source's fixed bytes to `<dir>/<md5><ending>` for Play, unless that file is already
/// there with the right MD5, and checks what it wrote. Reads the source; never writes beside it.
pub fn ensure_copy(source: &RomSource, md5: &str, ending: &str, dir: &Path) -> io::Result<PathBuf> {
    let path = dir.join(format!("{md5}{ending}"));
    if md5_file(&path).is_ok_and(|have| have == md5) {
        return Ok(path);
    }
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{md5}{ending}.tmp"));
    let result = write_copy(source, &temp).and_then(|written| {
        if written == md5 {
            fs::rename(&temp, &path)
        } else {
            Err(io::Error::other(format!(
                "the copy's MD5 is {written}, not {md5}"
            )))
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map(|()| path)
}

/// Writes the source's fixed bytes to `to` and returns their MD5. The zip crate keeps one entry per
/// name, so looking the entry up by name finds the same one the scan hashed.
fn write_copy(source: &RomSource, to: &Path) -> io::Result<String> {
    let mut out = io::BufWriter::new(fs::File::create(to)?);
    let mut hasher = Md5::new();
    let ending = ending_of(
        &source
            .entry
            .clone()
            .unwrap_or_else(|| source.file.to_string_lossy().into_owned()),
    )
    .unwrap_or_default();
    let sink = |_: Fix, bytes: &[u8]| {
        hasher.update(bytes);
        io::Write::write_all(&mut out, bytes)
    };
    let file = fs::File::open(&source.file)?;
    match &source.entry {
        None => {
            let len = file.metadata()?.len();
            stream(file, &ending, len, Some(source.fix), sink)?
        }
        Some(name) => {
            let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
            let entry = archive.by_name(name).map_err(io::Error::other)?;
            let len = entry.size();
            stream(entry, &ending, len, Some(source.fix), sink)?
        }
    };
    io::Write::flush(&mut out)?;
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(hex(hasher))
}

/// The file Play uses for each found ROM: the player's own for a plain match, else a checked copy
/// in `copies_dir`. A ROM whose copy can't be made is left out.
pub fn resolve(
    found: BTreeMap<String, RomSource>,
    targets: &Targets,
    copies_dir: &Path,
) -> BTreeMap<String, (PathBuf, RomSource)> {
    found
        .into_iter()
        .filter_map(|(md5, source)| {
            if !source.needs_copy() {
                return Some((md5, (source.file.clone(), source)));
            }
            let ending = targets.hashes.get(&md5)?;
            match ensure_copy(&source, &md5, ending, copies_dir) {
                Ok(path) => Some((md5, (path, source))),
                Err(error) => {
                    eprintln!("pallago: couldn't copy {}: {error}", source.file.display());
                    None
                }
            }
        })
        .collect()
}

// snes-sni:
/// Each game's ROM file that still exists, from the remembered ROMs (`rom.<md5>` -> the file Play
/// uses: the player's own, or pallago's checked copy of a zipped or headered one).
pub fn found_roms(games: &[RomGame], roms: &BTreeMap<String, String>) -> BTreeMap<String, PathBuf> {
    games
        .iter()
        .filter_map(|game| {
            let path = game
                .hashes
                .iter()
                .filter_map(|md5| roms.get(&rom_key(md5)))
                .map(PathBuf::from)
                .find(|path| path.is_file())?;
            Some((game.game.clone(), path))
        })
        .collect()
}

/// The settings key Play remembers a ROM under (`app.rs` `rom_key`).
pub fn rom_key(md5: &str) -> String {
    format!("rom.{md5}")
}

/// Remembers each found ROM whose source is still inside one of `folders` (one may have been
/// removed while the scan ran), unless a remembered ROM for that MD5 still exists. `found` holds
/// MD5 -> (the file Play uses, its source); a copy is also noted in `copies`.
pub fn remember(
    roms: &mut BTreeMap<String, String>,
    copies: &mut BTreeMap<String, RomSource>,
    found: &BTreeMap<String, (PathBuf, RomSource)>,
    folders: &[String],
) {
    for (md5, (path, source)) in found {
        if !folders.iter().any(|folder| source.file.starts_with(folder)) {
            // Its folder was removed during the scan: drop a copy the scan made, unless in use.
            let in_use = roms.values().any(|p| Path::new(p) == path);
            if source.needs_copy() && !in_use {
                let _ = fs::remove_file(path);
            }
            continue;
        }
        let key = rom_key(md5);
        if roms.get(&key).is_some_and(|p| Path::new(p).is_file()) {
            continue;
        }
        let path = path.to_string_lossy().into_owned();
        if source.needs_copy() {
            copies.insert(path.clone(), source.clone());
        }
        roms.insert(key, path);
    }
}

/// Forgets remembered ROMs inside `folder`, and deletes Pallago's copies of ROMs from there.
pub fn forget_under(
    roms: &mut BTreeMap<String, String>,
    copies: &mut BTreeMap<String, RomSource>,
    folder: &Path,
) {
    let mut deleted = BTreeSet::new();
    copies.retain(|copy, source| {
        let inside = source.file.starts_with(folder);
        if inside {
            let _ = fs::remove_file(copy);
            deleted.insert(copy.clone());
        }
        !inside
    });
    roms.retain(|_, path| !Path::new(path).starts_with(folder) && !deleted.contains(path));
}

/// The Library's scan state, kept by the app between calls.
#[derive(Debug, Default)]
pub struct LibraryState {
    pub scanning: bool,
    /// A rescan was asked for while one ran: run once more at the end.
    pub dirty: bool,
    pub games: Option<Vec<RomGame>>,
    pub error: Option<String>,
    pub unrecognised: Vec<RomSource>,
}

impl LibraryState {
    /// True when the caller should scan; false when a scan is running and will run once more.
    pub fn begin(&mut self) -> bool {
        if self.scanning {
            self.dirty = true;
            return false;
        }
        self.scanning = true;
        true
    }

    /// True when a rescan was asked for during this pass, so the caller scans again.
    pub fn finish(&mut self) -> bool {
        if std::mem::take(&mut self.dirty) {
            return true;
        }
        self.scanning = false;
        false
    }
}

/// How the screen names a ROM's source.
fn file_view(source: &RomSource) -> LibraryFile {
    LibraryFile {
        path: source.file.to_string_lossy().into_owned(),
        entry: source.entry.clone(),
        note: source.fix.note().map(str::to_string),
    }
}

/// The Library as the screen shows it. Remembered ROMs and patches count only while they exist;
/// a copy is shown as the file it came from.
pub fn view(
    state: &LibraryState,
    folders: &[String],
    roms: &BTreeMap<String, String>,
    copies: &BTreeMap<String, RomSource>,
    patches: &BTreeMap<String, String>,
    os: Os,
) -> LibraryView {
    let exists = |path: &String| Path::new(path).is_file();
    let games = state
        .games
        .iter()
        .flatten()
        .map(|game| {
            let rom = game
                .hashes
                .iter()
                .find_map(|md5| {
                    roms.get(&rom_key(&md5.to_ascii_lowercase()))
                        .filter(|p| exists(p))
                })
                .map(|path| match copies.get(path) {
                    Some(source) => file_view(source),
                    None => file_view(&RomSource {
                        file: PathBuf::from(path),
                        ..Default::default()
                    }),
                });
            let play_supported = supported_game(&game.game, os).is_some();
            LibraryGame {
                name: game.game.clone(),
                checkable: !game.hashes.is_empty(),
                play_ready: rom.is_some() && play_supported,
                play_supported,
                rom,
                patch: patches.get(&game.game).filter(|p| exists(p)).cloned(),
                patch_file_endings: game.patch_file_endings.clone(),
                // library-frontend:
                platform: platform_of(&game.rom_file_ending),
            }
        })
        .collect();
    LibraryView {
        folders: folders.to_vec(),
        scanning: state.scanning,
        games,
        error: state.error.clone(),
        unrecognised: state
            .unrecognised
            .iter()
            .take(UNRECOGNISED_LIMIT)
            .map(file_view)
            .collect(),
        unrecognised_count: state.unrecognised.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    // snes-sni:
    #[test]
    fn found_roms_names_each_game_with_a_remembered_file() {
        let dir = temp_dir("found-roms");
        let file = dir.join("sm.sfc");
        fs::write(&file, b"rom").unwrap();
        let game = |name: &str, hashes: &[&str]| RomGame {
            game: name.into(),
            hashes: hashes.iter().map(|h| h.to_string()).collect(),
            patch_file_endings: vec![],
            rom_file_ending: ".sfc".into(),
        };
        let games = [
            game("Super Metroid", &["aa", "bb"]),
            game("Gone", &["cc"]),
            game("Never found", &["dd"]),
        ];
        let roms = BTreeMap::from([
            (rom_key("bb"), file.to_string_lossy().into_owned()),
            (
                rom_key("cc"),
                dir.join("missing.sfc").to_string_lossy().into_owned(),
            ),
        ]);
        assert_eq!(
            found_roms(&games, &roms),
            BTreeMap::from([("Super Metroid".to_string(), file)])
        );
        fs::remove_dir_all(dir).unwrap();
    }

    // MD5s of the test files' contents.
    const LIBRARY_ROM: &str = "6f2dacf5bcb6d453fb8fc0490f89697f"; // "library rom"

    // library-frontend:
    #[test]
    fn platform_comes_from_the_rom_ending() {
        assert_eq!(platform_of(".nes"), Platform::Nes);
        assert_eq!(platform_of(".sfc"), Platform::Snes);
        assert_eq!(platform_of(".smc"), Platform::Snes);
        assert_eq!(platform_of(".SFC"), Platform::Snes);
        assert_eq!(platform_of(".z64"), Platform::N64);
        assert_eq!(platform_of(".n64"), Platform::N64);
        assert_eq!(platform_of(".v64"), Platform::N64);
        assert_eq!(platform_of(".gb"), Platform::Gb);
        assert_eq!(platform_of(".gbc"), Platform::Gbc);
        assert_eq!(platform_of(".gba"), Platform::Gba);
        assert_eq!(platform_of(".iso"), Platform::Other);
        assert_eq!(platform_of(""), Platform::Other);
    }

    fn emerald() -> RomGame {
        RomGame {
            game: "Pokemon Emerald".into(),
            hashes: vec![LIBRARY_ROM.into()],
            patch_file_endings: vec![".apemerald".into()],
            rom_file_ending: ".gba".into(),
        }
    }

    fn md5_of(bytes: &[u8]) -> String {
        hex(Md5::new_with_prefix(bytes))
    }

    fn game(name: &str, ending: &str, hashes: &[&str]) -> RomGame {
        RomGame {
            game: name.into(),
            hashes: hashes.iter().map(|h| h.to_string()).collect(),
            patch_file_endings: vec![".apx".into()],
            rom_file_ending: ending.into(),
        }
    }

    fn plain(path: PathBuf) -> RomSource {
        RomSource {
            file: path,
            ..Default::default()
        }
    }

    fn scan_one(folder: &Path) -> Scan {
        scan(&[folder.to_path_buf()], &targets(&[emerald()]))
    }

    /// A zip holding these (name, bytes) entries, deflated.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            io::Write::write_all(&mut zip, bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    /// Sets bytes in every local header (PK 3 4) and central header (PK 1 2) of a zip:
    /// `local` and `central` are the offsets inside each header.
    fn patch_zip_headers(path: &Path, local: usize, central: usize, value: &[u8]) {
        let mut data = fs::read(path).unwrap();
        for at in 0..data.len().saturating_sub(4) {
            let offset = match &data[at..at + 4] {
                b"PK\x03\x04" => local,
                b"PK\x01\x02" => central,
                _ => continue,
            };
            data[at + offset..at + offset + value.len()].copy_from_slice(value);
        }
        fs::write(path, data).unwrap();
    }

    #[test]
    fn matches_by_md5_in_nested_folders_and_lists_the_rest() {
        let dir = temp_dir("library-match");
        fs::create_dir_all(dir.join("gba/deep")).unwrap();
        fs::write(dir.join("gba/deep/Emerald (U).GBA"), "library rom").unwrap();
        fs::write(dir.join("gba/hack.gba"), "other rom").unwrap();
        fs::write(dir.join("notes.txt"), "library rom").unwrap(); // not a ROM ending
        let result = scan_one(&dir);
        assert_eq!(
            result.found,
            BTreeMap::from([(
                LIBRARY_ROM.to_string(),
                plain(dir.join("gba/deep/Emerald (U).GBA"))
            )])
        );
        assert_eq!(result.unrecognised, vec![plain(dir.join("gba/hack.gba"))]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_match_finds_nothing() {
        let dir = temp_dir("library-none");
        let result = scan_one(&dir);
        assert_eq!(result, Scan::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn skips_files_over_the_size_bound() {
        let dir = temp_dir("library-big");
        let big = fs::File::create(dir.join("big.gba")).unwrap();
        big.set_len(MAX_ROM_SIZE + 1).unwrap(); // sparse: costs no disk
        drop(big);
        assert_eq!(scan_one(&dir), Scan::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn skips_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("library-unreadable");
        let file = dir.join("locked.gba");
        fs::write(&file, "library rom").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        let readable = fs::File::open(&file).is_ok(); // root reads anything
        let result = scan_one(&dir);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        if !readable {
            assert_eq!(result, Scan::default());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks_out_of_the_folder() {
        let outside = temp_dir("library-outside");
        fs::write(outside.join("Emerald.gba"), "library rom").unwrap();
        let dir = temp_dir("library-links");
        std::os::unix::fs::symlink(&outside, dir.join("linked-folder")).unwrap();
        std::os::unix::fs::symlink(outside.join("Emerald.gba"), dir.join("linked.gba")).unwrap();
        assert_eq!(scan_one(&dir), Scan::default());
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn a_file_in_two_added_folders_counts_once() {
        let dir = temp_dir("library-twice");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/hack.gba"), "other rom").unwrap();
        let result = scan(&[dir.clone(), dir.join("sub")], &targets(&[emerald()]));
        assert_eq!(result.unrecognised, vec![plain(dir.join("sub/hack.gba"))]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_headered_snes_rom_matches_without_its_header() {
        let dir = temp_dir("library-snes");
        let body: Vec<u8> = (0..4096u32).map(|i| i as u8).collect();
        let mut headered = vec![0; 512];
        headered.extend(&body);
        fs::write(dir.join("Super Metroid.smc"), &headered).unwrap();
        let targets = targets(&[game("Super Metroid", ".sfc", &[&md5_of(&body)])]);
        let result = scan(std::slice::from_ref(&dir), &targets);
        assert_eq!(result.found[&md5_of(&body)].fix, Fix::Skip(512));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_ines_rom_matches_with_or_without_its_header() {
        let dir = temp_dir("library-nes");
        let body: Vec<u8> = (0..2048u32).map(|i| (i * 7) as u8).collect();
        let mut headered = b"NES\x1a\x08\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        headered.extend(&body);
        fs::write(dir.join("Zelda.nes"), &headered).unwrap();
        // The Legend of Zelda hashes the whole iNES file; Mega Man 2 hashes it without the header.
        for (hash, fix) in [
            (md5_of(&headered), Fix::None),
            (md5_of(&body), Fix::Skip(16)),
        ] {
            let result = scan(
                std::slice::from_ref(&dir),
                &targets(&[game("NES", ".nes", &[&hash])]),
            );
            assert_eq!(result.found[&hash].fix, fix);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn n64_roms_in_other_byte_orders_match_big_endian() {
        let dir = temp_dir("library-n64");
        let mut big = vec![0x80, 0x37, 0x12, 0x40];
        big.extend((0..CHUNK as u32 + 4092).map(|i| (i % 251) as u8)); // spans two chunks
        let swapped: Vec<u8> = big.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        let little: Vec<u8> = big
            .chunks(4)
            .flat_map(|w| [w[3], w[2], w[1], w[0]])
            .collect();
        let targets = targets(&[game("Castlevania 64", ".z64", &[&md5_of(&big)])]);
        for (name, bytes, fix) in [
            ("cv64.v64", &swapped, Fix::Swap16),
            ("cv64.n64", &little, Fix::Swap32),
        ] {
            let sub = dir.join(name.replace('.', "-"));
            fs::create_dir_all(&sub).unwrap();
            fs::write(sub.join(name), bytes).unwrap();
            let result = scan(std::slice::from_ref(&sub), &targets);
            assert_eq!(result.found[&md5_of(&big)].fix, fix, "{name}");
            // The copy Play gets is the big-endian ROM.
            let found = resolve(result.found, &targets, &dir.join("copies"));
            assert_eq!(fs::read(&found[&md5_of(&big)].0).unwrap(), big);
            fs::remove_file(&found[&md5_of(&big)].0).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rom_inside_a_zip_matches_and_is_copied_once() {
        let dir = temp_dir("library-zip");
        let roms = dir.join("roms");
        fs::create_dir_all(&roms).unwrap();
        write_zip(
            &roms.join("GBA.zip"),
            &[
                (
                    "Pokemon - Emerald Version (USA, Europe).gba",
                    b"library rom",
                ),
                ("readme.txt", b"library rom"),
                ("Hack.gba", b"other rom"),
                ("nested.zip", b"PK"),
            ],
        );
        let targets = targets(&[emerald()]);
        let result = scan(std::slice::from_ref(&roms), &targets);
        let source = RomSource {
            file: roms.join("GBA.zip"),
            entry: Some("Pokemon - Emerald Version (USA, Europe).gba".into()),
            fix: Fix::None,
        };
        assert_eq!(result.found[LIBRARY_ROM], source);
        assert_eq!(
            result.unrecognised,
            vec![RomSource {
                entry: Some("Hack.gba".into()),
                ..source.clone()
            }]
        );

        let copies = dir.join("data/roms");
        let found = resolve(result.found, &targets, &copies);
        let copy = copies.join(format!("{LIBRARY_ROM}.gba"));
        assert_eq!(found[LIBRARY_ROM], (copy.clone(), source.clone()));
        assert_eq!(md5_file(&copy).unwrap(), LIBRARY_ROM);
        let written = fs::metadata(&copy).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        resolve(
            BTreeMap::from([(LIBRARY_ROM.to_string(), source)]),
            &targets,
            &copies,
        );
        assert_eq!(
            fs::metadata(&copy).unwrap().modified().unwrap(),
            written,
            "reused, not rewritten"
        );
        assert_eq!(
            fs::read_dir(&roms).unwrap().count(),
            1,
            "nothing written beside the zip"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_plain_file_wins_over_a_zipped_copy_of_the_same_rom() {
        let dir = temp_dir("library-prefer");
        write_zip(&dir.join("a.zip"), &[("Emerald.gba", b"library rom")]);
        fs::write(dir.join("b.gba"), "library rom").unwrap();
        assert_eq!(scan_one(&dir).found[LIBRARY_ROM], plain(dir.join("b.gba")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn skips_encrypted_and_unsupported_zip_entries() {
        let dir = temp_dir("library-zip-skip");
        // General-purpose flag bit 0: encrypted.
        write_zip(&dir.join("locked.zip"), &[("Emerald.gba", b"library rom")]);
        patch_zip_headers(&dir.join("locked.zip"), 6, 8, &[1]);
        // Compression method 12 (bzip2), which this build can't read.
        write_zip(&dir.join("bzip.zip"), &[("Emerald.gba", b"library rom")]);
        patch_zip_headers(&dir.join("bzip.zip"), 8, 10, &[12, 0]);
        // Both zips still open; only their entry can't be read.
        let open =
            |name: &str| zip::ZipArchive::new(fs::File::open(dir.join(name)).unwrap()).unwrap();
        let error = |name: &str| open(name).by_index(0).err().map(|e| e.to_string());
        assert!(
            error("locked.zip").is_some_and(|e| e.contains("Password")),
            "{:?}",
            error("locked.zip")
        );
        assert!(
            error("bzip.zip").is_some_and(|e| e.contains("not supported")),
            "{:?}",
            error("bzip.zip")
        );
        assert_eq!(scan_one(&dir), Scan::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)] // a sparse gap costs no disk here
    #[test]
    fn skips_a_zip_over_the_size_bound() {
        use std::io::{Seek, SeekFrom, Write};
        let dir = temp_dir("library-zip-big");
        write_zip(&dir.join("small.zip"), &[("Emerald.gba", b"library rom")]);
        let zip = fs::read(dir.join("small.zip")).unwrap();
        // The same zip after a gap: readers find it from the end, so only the bound skips it.
        for (name, gap) in [("near.zip", 1024), ("big.zip", MAX_ZIP_SIZE)] {
            let mut file = fs::File::create(dir.join(name)).unwrap();
            file.seek(SeekFrom::Start(gap)).unwrap();
            file.write_all(&zip).unwrap();
        }
        fs::remove_file(dir.join("small.zip")).unwrap();
        fs::rename(dir.join("big.zip"), dir.join("big.zip.away")).unwrap();
        assert!(
            scan_one(&dir).found.contains_key(LIBRARY_ROM),
            "a zip after a gap is read"
        );
        fs::rename(dir.join("big.zip.away"), dir.join("big.zip")).unwrap();
        fs::remove_file(dir.join("near.zip")).unwrap();
        assert_eq!(scan_one(&dir), Scan::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remember_keeps_an_existing_rom_and_replaces_a_missing_one() {
        let dir = temp_dir("library-remember");
        let kept = dir.join("kept.gba");
        let copy = dir.join("data/cc.gba");
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(&kept, "x").unwrap();
        fs::write(&copy, "x").unwrap();
        let roms_dir = dir.join("roms");
        let zipped = RomSource {
            file: roms_dir.join("a.zip"),
            entry: Some("c.gba".into()),
            fix: Fix::None,
        };
        let found = BTreeMap::from([
            (
                "aa".to_string(),
                (
                    roms_dir.join("new-a.gba"),
                    plain(roms_dir.join("new-a.gba")),
                ),
            ),
            (
                "bb".to_string(),
                (
                    roms_dir.join("new-b.gba"),
                    plain(roms_dir.join("new-b.gba")),
                ),
            ),
            ("cc".to_string(), (copy.clone(), zipped.clone())),
            (
                "dd".to_string(),
                (
                    PathBuf::from("/removed/d.gba"),
                    plain("/removed/d.gba".into()),
                ),
            ),
        ]);
        let mut roms = BTreeMap::from([
            ("rom.aa".to_string(), kept.to_string_lossy().into_owned()),
            ("rom.bb".to_string(), "/gone.gba".to_string()),
            ("rom.ee".to_string(), "/unmounted/e.gba".to_string()),
        ]);
        let orphan = dir.join("data/ff.gba");
        fs::write(&orphan, "x").unwrap();
        let mut found = found;
        found.insert(
            "ff".to_string(),
            (
                orphan.clone(),
                RomSource {
                    file: "/removed/f.zip".into(),
                    entry: Some("f.gba".into()),
                    fix: Fix::None,
                },
            ),
        );
        let mut copies = BTreeMap::new();
        remember(
            &mut roms,
            &mut copies,
            &found,
            &[roms_dir.to_string_lossy().into_owned()],
        );
        assert!(
            !orphan.exists(),
            "a copy made for a folder removed mid-scan is deleted"
        );
        assert!(
            !roms.contains_key("rom.dd"),
            "its folder was removed during the scan"
        );
        assert_eq!(roms["rom.aa"], kept.to_string_lossy());
        assert_eq!(roms["rom.bb"], roms_dir.join("new-b.gba").to_string_lossy());
        assert_eq!(roms["rom.cc"], copy.to_string_lossy());
        assert_eq!(
            copies,
            BTreeMap::from([(copy.to_string_lossy().into_owned(), zipped)])
        );

        forget_under(&mut roms, &mut copies, &roms_dir);
        assert!(
            !copy.exists(),
            "the copy of a ROM from the removed folder is deleted"
        );
        assert!(copies.is_empty());
        assert_eq!(roms.keys().collect::<Vec<_>>(), ["rom.aa", "rom.ee"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rescan_during_a_scan_runs_once_more() {
        let mut state = LibraryState::default();
        assert!(state.begin());
        assert!(!state.begin(), "a second scan never runs alongside");
        assert!(!state.begin());
        assert!(state.finish(), "asked again while running: scan again");
        assert!(state.scanning);
        assert!(!state.finish());
        assert!(!state.scanning);
        assert!(state.begin());
    }

    #[test]
    fn view_marks_play_ready_only_for_supported_games_with_a_rom() {
        let dir = temp_dir("library-view");
        let rom = dir.join("e.gba");
        let copy = dir.join("cc.sfc");
        let patch = dir.join("Bridge.apemerald");
        for file in [&rom, &copy, &patch] {
            fs::write(file, "x").unwrap();
        }
        let alttp = game("A Link to the Past", ".sfc", &["cc"]);
        let unchecked = game("Mystery", ".sfc", &[]);
        let state = LibraryState {
            games: Some(vec![emerald(), alttp, unchecked]),
            unrecognised: (0..150)
                .map(|i| plain(PathBuf::from(format!("/r/{i}.gba"))))
                .collect(),
            ..Default::default()
        };
        let roms = BTreeMap::from([
            (rom_key(LIBRARY_ROM), rom.to_string_lossy().into_owned()),
            ("rom.cc".to_string(), copy.to_string_lossy().into_owned()),
        ]);
        let copies = BTreeMap::from([(
            copy.to_string_lossy().into_owned(),
            RomSource {
                file: "/roms/SNES.zip".into(),
                entry: Some("Zelda.smc".into()),
                fix: Fix::Skip(512),
            },
        )]);
        let patches = BTreeMap::from([
            (
                "Pokemon Emerald".to_string(),
                patch.to_string_lossy().into_owned(),
            ),
            ("A Link to the Past".to_string(), "/gone.aplttp".to_string()),
        ]);
        let view = view(
            &state,
            &["/roms".into()],
            &roms,
            &copies,
            &patches,
            Os::MacOs,
        );
        let [emerald, alttp, mystery] = &view.games[..] else {
            panic!("{view:?}")
        };
        assert!(emerald.play_ready && emerald.checkable);
        assert_eq!(emerald.rom.as_ref().unwrap().path, rom.to_string_lossy());
        assert_eq!(emerald.patch.as_deref(), Some(&*patch.to_string_lossy()));
        assert_eq!(
            alttp.rom,
            Some(LibraryFile {
                path: "/roms/SNES.zip".into(),
                entry: Some("Zelda.smc".into()),
                note: Some("header removed".into()),
            })
        );
        // snes-sni:
        assert!(
            alttp.play_supported && alttp.play_ready,
            "ALttP plays through SNI and has a ROM"
        );
        assert!(emerald.play_supported);
        assert_eq!(
            alttp.patch, None,
            "a remembered patch that is gone is dropped"
        );
        assert!(!mystery.checkable && mystery.rom.is_none());
        assert_eq!(view.unrecognised.len(), UNRECOGNISED_LIMIT);
        assert_eq!(view.unrecognised_count, 150);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn rom_games_are_cached_per_version() {
        let dir = temp_dir("library-cache");
        let cache = dir.join("cache/roms.json");
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = calls.clone();
        let run: CatalogRun = std::sync::Arc::new(move |_args, _input| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {
                Ok(
                    serde_json::json!({"version": "0.6.3", "games": [emerald()]})
                        .to_string()
                        .into_bytes(),
                )
            })
        });
        assert_eq!(
            rom_games(&run, Some(&cache)).await.unwrap(),
            vec![emerald()]
        );
        assert_eq!(
            rom_games(&run, Some(&cache)).await.unwrap(),
            vec![emerald()]
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
