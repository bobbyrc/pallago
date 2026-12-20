//! The Library: every game Archipelago patches a ROM for (`catalog.py roms`), and which of their base
//! ROMs sit in the player's ROM folders, plain, zipped, headered or in another byte order. Scanning
//! only reads the folders: it never writes, copies, moves or renames a file there, and never follows
//! a symlink. A ROM Play can't use as is (zipped or fixed) is copied into Pallago's own data folder.

use crate::api::{LibraryFile, LibraryGame, LibraryPart, LibraryView, Platform};
use crate::catalog::{CatalogError, CatalogRun};
use crate::game_files;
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
    /// The world's docstring as Archipelago ships it; empty when there is none.
    #[serde(default)]
    pub description: String,
    // smz3:
    /// The ROMs Archipelago builds this game's base ROM from (SMZ3); empty for a one-ROM game.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<RomPart>,
}

// smz3:
/// One of the ROMs a game's base ROM is built from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomPart {
    /// What a player calls it, like "Super Metroid (Japan, USA)".
    pub label: String,
    /// Its MD5s, lowercase hex.
    pub hashes: Vec<String>,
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
    /// A NES 2.0 header rewritten as the iNES 1.0 header older dumps carry, which some worlds hash:
    /// bytes 0 to 6 and byte 7's mapper nibble kept, everything else in the 16 bytes zero.
    Ines1,
}

impl Fix {
    /// What the Library says about it, if anything.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Fix::None => None,
            Fix::Skip(_) => Some("header removed"),
            Fix::Swap16 | Fix::Swap32 => Some("byte order fixed"),
            Fix::Ines1 => Some("header converted"),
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
        ".sms" => Platform::Sms,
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
    // smz3: a part is looked for like any other game's ROM.
    let parts = games
        .iter()
        .flat_map(|g| &g.parts)
        .map(|p| (&p.rom_file_ending, &p.hashes));
    let wholes = games.iter().map(|g| (&g.rom_file_ending, &g.hashes));
    for (ending, hashes) in wholes.chain(parts).filter(|(e, _)| !e.is_empty()) {
        let ending = ending.to_ascii_lowercase();
        let aliases: &[&str] = match ending.as_str() {
            ".sfc" => &[".smc"],
            ".z64" => &[".v64", ".n64"],
            _ => &[],
        };
        targets
            .endings
            .extend(aliases.iter().map(|a| a.to_string()));
        for md5 in hashes {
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

/// The scan reports progress to the screens once per this many files.
pub const PROGRESS_EVERY: usize = 25;

/// Bumped when the cache file's shape changes; any other version is ignored.
const CACHE_VERSION: u32 = 2; // 2: NES 2.0 files are hashed with a classic header too

/// What the last scan read, kept between launches in `rom-scan.json` so an unchanged file is not
/// opened again. It holds every hashed form, not the matched game, so a changed game list needs
/// no re-read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCache {
    version: u32,
    /// The endings the zips were read for: a zip's record lacks entries with any other ending.
    endings: BTreeSet<String>,
    files: BTreeMap<String, FileRecord>,
}

/// One file as last read, valid while its length and modified time are the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileRecord {
    len: u64,
    /// Nanoseconds since the Unix epoch.
    modified: u64,
    /// Each ROM in it: the file itself, or each zip entry.
    roms: Vec<RomRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RomRecord {
    entry: Option<String>,
    forms: Vec<(Fix, String)>,
}

impl ScanCache {
    /// A missing, unreadable, corrupt or other-version file is an empty cache.
    pub fn load(file: &Path) -> Self {
        fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|cache| cache.version == CACHE_VERSION)
            .unwrap_or_default()
    }

    /// Writes a temp file, then renames it over the cache.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let temp = file.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec(self).map_err(io::Error::other)?)?;
        fs::rename(&temp, file).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
    }
}

/// A file the scan will read, found by the walk.
struct Candidate {
    path: PathBuf,
    ending: String,
    len: u64,
    modified: Option<u64>,
}

/// Walks every folder and its subfolders, and the zips in them (not zips inside zips).
/// Symlinks are skipped, so nothing outside the folders is read. Unreadable files, folders, zips
/// and entries are skipped. Never writes.
fn walk(folders: &[PathBuf], targets: &Targets) -> Vec<Candidate> {
    let mut found = Vec::new();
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
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let len = meta.len();
                let wanted = if ending == ".zip" {
                    len <= MAX_ZIP_SIZE
                } else {
                    targets.endings.contains(&ending) && len <= MAX_ROM_SIZE
                };
                if wanted {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos() as u64);
                    found.push(Candidate {
                        path,
                        ending,
                        len,
                        modified,
                    });
                }
            }
        }
    }
    found
}

/// Lists the files to read, then reads them, calling `progress(done, total)` once the list is
/// known (done 0) and after each file. A file whose length and modified time match its record in
/// `cache` is not opened: the recorded hashes are used. Returns the new cache, which holds only
/// the files found now. Never writes.
pub fn scan(
    folders: &[PathBuf],
    targets: &Targets,
    cache: ScanCache,
    mut progress: impl FnMut(usize, usize),
) -> (Scan, ScanCache) {
    let candidates = walk(folders, targets);
    let total = candidates.len();
    progress(0, total);
    let mut old = if cache.endings == targets.endings {
        cache.files
    } else {
        BTreeMap::new()
    };
    let mut next = ScanCache {
        version: CACHE_VERSION,
        endings: targets.endings.clone(),
        files: BTreeMap::new(),
    };
    let mut result = Scan::default();
    for (index, candidate) in candidates.into_iter().enumerate() {
        let key = candidate.path.to_string_lossy().into_owned();
        let record = match (old.remove(&key), candidate.modified) {
            (Some(record), Some(modified))
                if record.len == candidate.len && record.modified == modified =>
            {
                Some(record)
            }
            (_, modified) => read_file(&candidate, targets).map(|roms| FileRecord {
                len: candidate.len,
                modified: modified.unwrap_or_default(),
                roms,
            }),
        };
        if let Some(record) = record {
            for rom in &record.roms {
                let source = RomSource {
                    file: candidate.path.clone(),
                    entry: rom.entry.clone(),
                    fix: Fix::None,
                };
                result.add(source, rom.forms.clone(), targets);
            }
            if candidate.modified.is_some() {
                next.files.insert(key, record);
            }
        }
        progress(index + 1, total);
    }
    result
        .unrecognised
        .sort_by(|a, b| (&a.file, &a.entry).cmp(&(&b.file, &b.entry)));
    (result, next)
}

/// Reads one file: its ROMs and their hashes. None when it can't be read.
fn read_file(candidate: &Candidate, targets: &Targets) -> Option<Vec<RomRecord>> {
    if candidate.ending == ".zip" {
        return read_zip(&candidate.path, targets);
    }
    let file = fs::File::open(&candidate.path).ok()?;
    let forms = hash_forms(file, &candidate.ending, candidate.len)?;
    Some(vec![RomRecord { entry: None, forms }])
}

/// Hashes every entry with a ROM ending. Encrypted entries and ones in a compression this build
/// can't read fail to open or to read, and are skipped.
fn read_zip(path: &Path, targets: &Targets) -> Option<Vec<RomRecord>> {
    let mut archive = fs::File::open(path)
        .map(zip::ZipArchive::new)
        .and_then(|a| a.map_err(io::Error::other))
        .ok()?;
    let mut roms = Vec::new();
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
            roms.push(RomRecord {
                entry: Some(name),
                forms,
            });
        }
    }
    Some(roms)
}

/// ".sfc" for "Game (USA).SFC" or "roms/Game.sfc"; None without an ending.
fn ending_of(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next()?;
    let (_, ext) = base.rsplit_once('.')?;
    Some(format!(".{}", ext.to_ascii_lowercase()))
}

/// The ways these bytes could be the ROM Archipelago hashes, given the ending and the first bytes.
/// Each is there because a registered game needs it: SNES worlds hash without a 512-byte copier
/// header; The Legend of Zelda hashes the iNES file with its classic header (current No-Intro sets
/// carry NES 2.0 ones), Mega Man 2 and 3 without it; the N64 worlds hash the big-endian (.z64) order.
fn fixes(ending: &str, head: &[u8], len: u64) -> Vec<Fix> {
    match ending {
        ".sfc" | ".smc" if len % 1024 == 512 => vec![Fix::None, Fix::Skip(512)],
        // Byte 7's bits 2 and 3 are 10 only in a NES 2.0 header.
        ".nes" if head.starts_with(b"NES\x1a") && head.len() >= 16 && head[7] & 0x0C == 0x08 => {
            vec![Fix::None, Fix::Skip(16), Fix::Ines1]
        }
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
        // The first chunk holds the whole header: fixes() offers this only when it does.
        Fix::Ines1 if *skipped == 0 => {
            *skipped = 16;
            scratch.clear();
            scratch.extend_from_slice(chunk);
            scratch[7] &= 0xF0;
            scratch[8..16].fill(0);
            scratch
        }
        Fix::Ines1 => chunk,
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

// smz3:
/// A base ROM to build from its parts with `play.py base`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub game: String,
    /// The built ROM's MD5: the one the game's patches need.
    pub md5: String,
    /// One file per part, in the game's order.
    pub parts: Vec<PathBuf>,
    /// Where it goes: `<copies_dir>/<md5><ending>`.
    pub output: PathBuf,
}

// smz3:
/// For each game built from parts: the builds still needed (every part found, and its built ROM
/// missing or no longer matching its MD5). A built ROM in `copies_dir` that is stale, or whose
/// parts are no longer all found, is forgotten and deleted.
pub fn builds(
    games: &[RomGame],
    roms: &mut BTreeMap<String, String>,
    copies_dir: &Path,
) -> Vec<Build> {
    let mut builds = Vec::new();
    for game in games.iter().filter(|g| !g.parts.is_empty()) {
        let Some(md5) = game.hashes.first().map(|h| h.to_ascii_lowercase()) else {
            continue;
        };
        let key = rom_key(&md5);
        let parts: Option<Vec<PathBuf>> = game
            .parts
            .iter()
            .map(|part| {
                part.hashes
                    .iter()
                    .filter_map(|h| roms.get(&rom_key(&h.to_ascii_lowercase())))
                    .map(PathBuf::from)
                    .find(|path| path.is_file())
            })
            .collect();
        let valid = roms
            .get(&key)
            .is_some_and(|path| md5_file(Path::new(path)).is_ok_and(|have| have == md5));
        if valid && parts.is_some() {
            continue;
        }
        // A player's own file chosen in Play stays remembered; only pallago's built ROM goes.
        if let Some(path) = roms.get(&key).map(PathBuf::from)
            && (path.starts_with(copies_dir) || !valid)
        {
            roms.remove(&key);
            if path.starts_with(copies_dir) {
                let _ = fs::remove_file(&path);
            }
        }
        if let Some(parts) = parts {
            let output = copies_dir.join(format!(
                "{md5}{}",
                game.rom_file_ending.to_ascii_lowercase()
            ));
            builds.push(Build {
                game: game.game.clone(),
                md5,
                parts,
                output,
            });
        }
    }
    builds
}

// smz3:
/// True when the file's MD5 is `md5`: a built ROM is remembered only then.
pub fn has_md5(path: &Path, md5: &str) -> bool {
    md5_file(path).is_ok_and(|have| have.eq_ignore_ascii_case(md5))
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
    /// Files read so far and files to read, 0 until the walk has listed them.
    pub scan_done: usize,
    pub scan_total: usize,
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
        self.scan_done = 0;
        self.scan_total = 0;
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
/// a copy is shown as the file it came from. `pc_games` are the games with a recipe: the PC list
/// shows them, so they are left out here.
pub fn view(
    state: &LibraryState,
    pc_games: &BTreeSet<String>,
    folders: &[String],
    roms: &BTreeMap<String, String>,
    copies: &BTreeMap<String, RomSource>,
    patches: &BTreeMap<String, String>,
    os: Os,
) -> LibraryView {
    let exists = |path: &String| Path::new(path).is_file();
    let info = crate::library_info::overrides();
    let games = state
        .games
        .iter()
        .flatten()
        .filter(|game| !pc_games.contains(&game.game))
        .map(|game| {
            let (title, description) =
                crate::library_info::resolve(&info, &game.game, &game.description);
            let found = |hashes: &[String]| {
                hashes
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
                    })
            };
            let rom = found(&game.hashes);
            // smz3: each ROM the game is built from, found or not.
            let parts = game
                .parts
                .iter()
                .map(|part| LibraryPart {
                    label: part.label.clone(),
                    rom: found(&part.hashes),
                })
                .collect();
            let play_supported = supported_game(&game.game, os).is_some();
            // finished-rom: the player makes the ROM on the website, so the game is never Ready here; the
            // screens start it from `finished_rom` instead.
            let finished_rom = game_files::site_step(&game.game);
            LibraryGame {
                name: game.game.clone(),
                title,
                description,
                checkable: !game.hashes.is_empty(),
                play_ready: play_supported && finished_rom.is_none() && rom.is_some(),
                play_supported,
                rom,
                finished_rom,
                patch: patches.get(&game.game).filter(|p| exists(p)).cloned(),
                patch_file_endings: game.patch_file_endings.clone(),
                // library-frontend:
                platform: platform_of(&game.rom_file_ending),
                parts,
            }
        })
        .collect();
    LibraryView {
        folders: folders.to_vec(),
        scanning: state.scanning,
        scan_done: state.scan_done,
        scan_total: state.scan_total,
        games,
        error: state.error.clone(),
        unrecognised: state
            .unrecognised
            .iter()
            .take(UNRECOGNISED_LIMIT)
            .map(file_view)
            .collect(),
        unrecognised_count: state.unrecognised.len(),
        steam: BTreeMap::new(), // pc-installed: filled in by the app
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
            description: String::new(),
            parts: vec![],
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
        assert_eq!(platform_of(".sms"), Platform::Sms);
        assert_eq!(platform_of(".iso"), Platform::Other);
        assert_eq!(platform_of(""), Platform::Other);
    }

    fn emerald() -> RomGame {
        RomGame {
            game: "Pokemon Emerald".into(),
            hashes: vec![LIBRARY_ROM.into()],
            patch_file_endings: vec![".apemerald".into()],
            rom_file_ending: ".gba".into(),
            description: "Catch them all.".into(),
            parts: vec![],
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
            description: String::new(),
            parts: vec![],
        }
    }

    fn plain(path: PathBuf) -> RomSource {
        RomSource {
            file: path,
            ..Default::default()
        }
    }

    /// A scan with no cache and no progress.
    fn scan_plain(folders: &[PathBuf], targets: &Targets) -> Scan {
        scan(folders, targets, ScanCache::default(), |_, _| {}).0
    }

    fn scan_one(folder: &Path) -> Scan {
        scan_plain(&[folder.to_path_buf()], &targets(&[emerald()]))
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
        let result = scan_plain(&[dir.clone(), dir.join("sub")], &targets(&[emerald()]));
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
        let result = scan_plain(std::slice::from_ref(&dir), &targets);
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
            let result = scan_plain(
                std::slice::from_ref(&dir),
                &targets(&[game("NES", ".nes", &[&hash])]),
            );
            assert_eq!(result.found[&hash].fix, fix);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_nes2_rom_matches_a_classic_header_hash_and_play_gets_the_classic_copy() {
        let dir = temp_dir("library-nes2");
        let roms = dir.join("roms");
        fs::create_dir_all(&roms).unwrap();
        let body: Vec<u8> = (0..CHUNK as u32 + 300).map(|i| (i * 13) as u8).collect();
        // A current No-Intro dump: NES 2.0 (byte 7's bits 2-3 are 10), with fields in bytes 8 to 15.
        let mut nes2 = b"NES\x1a\x08\x00\x12\x48\x00\x00\x70\x07\x00\x00\x00\x01".to_vec();
        nes2.extend(&body);
        // What Archipelago hashes: the same game with the classic iNES 1.0 header (mapper nibble kept).
        let mut classic = b"NES\x1a\x08\x00\x12\x40\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        classic.extend(&body);
        write_zip(&roms.join("Zelda.zip"), &[("Zelda (USA).nes", &nes2[..])]);
        let zip_before = fs::read(roms.join("Zelda.zip")).unwrap();
        for (hash, fix, copy) in [
            (md5_of(&classic), Fix::Ines1, &classic),
            (md5_of(&body), Fix::Skip(16), &body), // Mega Man 2 and 3 hash without the header
        ] {
            let targets = targets(&[game("NES", ".nes", &[&hash])]);
            let result = scan_plain(std::slice::from_ref(&roms), &targets);
            assert_eq!(result.found[&hash].fix, fix);
            let found = resolve(result.found, &targets, &dir.join("copies"));
            assert_eq!(&fs::read(&found[&hash].0).unwrap(), copy);
        }
        assert_eq!(fs::read(roms.join("Zelda.zip")).unwrap(), zip_before);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_nes2_header_is_offered_as_classic() {
        let mut nes2 = b"NES\x1a\x02\x01\x01\x08\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        nes2.extend([7; 64]);
        assert_eq!(
            fixes(".nes", &nes2, 80),
            vec![Fix::None, Fix::Skip(16), Fix::Ines1]
        );
        let mut ines1 = nes2.clone();
        ines1[7] = 0x00;
        assert_eq!(fixes(".nes", &ines1, 80), vec![Fix::None, Fix::Skip(16)]);
        assert_eq!(
            fixes(".nes", &nes2[..10], 10),
            vec![Fix::None, Fix::Skip(16)]
        );
        assert_eq!(Fix::Ines1.note(), Some("header converted"));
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
            let result = scan_plain(std::slice::from_ref(&sub), &targets);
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
        let result = scan_plain(std::slice::from_ref(&roms), &targets);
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
            &BTreeSet::new(),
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

    #[test]
    fn a_finished_rom_game_is_never_ready_since_its_rom_comes_from_a_website() {
        let state = LibraryState {
            games: Some(vec![game("Final Fantasy", ".nes", &[])]),
            ..Default::default()
        };
        let view = view(
            &state,
            &BTreeSet::new(),
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            Os::MacOs,
        );
        let [fantasy] = &view.games[..] else {
            panic!("{view:?}")
        };
        // finished-rom: the player still makes the ROM on the website, so the Library must not say Ready.
        assert!(fantasy.play_supported && !fantasy.play_ready);
        assert_eq!(fantasy.rom, None);
        assert_eq!(
            fantasy.finished_rom.as_ref().map(|s| s.site_name.as_str()),
            Some("finalfantasyrandomizer.com")
        );
    }

    #[test]
    fn every_game_is_listed_with_its_title_and_description_and_only_startable_ones_are_supported() {
        let no_rom = |name: &str, text: &str| RomGame {
            game: name.into(),
            hashes: vec![],
            patch_file_endings: vec![],
            rom_file_ending: String::new(),
            description: text.into(),
            parts: vec![],
        };
        let mut smz3 = game("SMZ3", ".sfc", &["aa"]);
        smz3.description = "A developer note.".into();
        let state = LibraryState {
            games: Some(vec![
                emerald(),
                smz3,
                game("The Legend of Zelda", ".sfc", &["bb"]),
                game("Super Mario Land 2", ".gb", &[]),
                no_rom("Stardew Valley", "Farm."),
                no_rom("Hollow Knight", "A kingdom."),
            ]),
            ..Default::default()
        };
        let pc = BTreeSet::from(["Stardew Valley".to_string()]);
        let view = view(
            &state,
            &pc,
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            Os::MacOs,
        );
        let names: Vec<_> = view.games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Pokemon Emerald",
                "SMZ3",
                "The Legend of Zelda",
                "Super Mario Land 2",
                "Hollow Knight"
            ],
            "a game with a recipe is shown by the PC list, not twice"
        );
        let by = |n: &str| view.games.iter().find(|g| g.name == n).unwrap();
        assert_eq!(by("Pokemon Emerald").description, "Catch them all.");
        assert_eq!(by("Pokemon Emerald").title, "Pokemon Emerald");
        // The override wins over the helper's note, and the name stays the identifier.
        assert_eq!(
            by("SMZ3").title,
            "Super Metroid & A Link to the Past Crossover"
        );
        assert!(by("SMZ3").description.contains("both ROMs"));
        assert_eq!(by("Hollow Knight").description, "A kingdom.");
        assert!(by("Pokemon Emerald").play_supported);
        assert!(
            by("SMZ3").play_supported,
            "smz3: built from two ROMs, then started like any SNES game"
        );
        assert!(
            by("The Legend of Zelda").play_supported,
            "a ROM game with a games/ file is startable"
        );
        assert!(
            !by("Super Mario Land 2").play_supported,
            "a ROM game with no games/ file pallago can't start"
        );
        assert!(!by("Hollow Knight").play_supported);
        assert_eq!(by("Hollow Knight").platform, Platform::Other);
        assert!(!by("Hollow Knight").checkable && by("Hollow Knight").rom.is_none());
    }

    // smz3: SMZ3 with its combined MD5 and two parts, like catalog.py reports it.
    fn smz3(combined: &str) -> RomGame {
        let part = |label: &str, md5: &str| RomPart {
            label: label.into(),
            hashes: vec![md5.into()],
            rom_file_ending: ".sfc".into(),
        };
        RomGame {
            parts: vec![
                part("Super Metroid (Japan, USA)", "aa"),
                part("A Link to the Past (Japan 1.0)", "bb"),
            ],
            ..game("SMZ3", ".sfc", &[combined])
        }
    }

    // smz3:
    #[test]
    fn a_games_parts_are_scan_targets() {
        let t = targets(&[smz3("cc")]);
        assert_eq!(t.hashes.get("aa").map(String::as_str), Some(".sfc"));
        assert_eq!(t.hashes.get("bb").map(String::as_str), Some(".sfc"));
        assert!(t.endings.contains(".smc"));
    }

    // smz3:
    #[test]
    fn builds_need_every_part_and_drop_a_built_rom_whose_part_is_gone() {
        let dir = temp_dir("library-builds");
        let copies = dir.join("copies");
        fs::create_dir_all(&copies).unwrap();
        let (sm, lttp) = (dir.join("sm.sfc"), dir.join("lttp.sfc"));
        fs::write(&sm, "sm").unwrap();
        fs::write(&lttp, "lttp").unwrap();
        let combined = md5_of(b"built");
        let game = smz3(&combined);
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let mut roms = BTreeMap::from([(rom_key("aa"), path(&sm))]);

        assert_eq!(
            builds(std::slice::from_ref(&game), &mut roms, &copies),
            vec![],
            "one part only"
        );

        roms.insert(rom_key("bb"), path(&lttp));
        let output = copies.join(format!("{combined}.sfc"));
        let planned = builds(std::slice::from_ref(&game), &mut roms, &copies);
        assert_eq!(
            planned,
            vec![Build {
                game: "SMZ3".into(),
                md5: combined.clone(),
                parts: vec![sm.clone(), lttp.clone()],
                output: output.clone(),
            }]
        );

        // Built and remembered: nothing more to do, until the file no longer matches its MD5.
        fs::write(&output, "built").unwrap();
        roms.insert(rom_key(&combined), path(&output));
        assert_eq!(
            builds(std::slice::from_ref(&game), &mut roms, &copies),
            vec![]
        );
        fs::write(&output, "damaged").unwrap();
        assert_eq!(
            builds(std::slice::from_ref(&game), &mut roms, &copies),
            planned
        );
        assert!(
            !roms.contains_key(&rom_key(&combined)) && !output.exists(),
            "a damaged build is dropped"
        );

        // A part's folder forgotten: the built ROM goes with it.
        fs::write(&output, "built").unwrap();
        roms.insert(rom_key(&combined), path(&output));
        roms.remove(&rom_key("bb"));
        assert_eq!(
            builds(std::slice::from_ref(&game), &mut roms, &copies),
            vec![]
        );
        assert!(!roms.contains_key(&rom_key(&combined)));
        assert!(!output.exists());
        assert!(
            sm.exists() && lttp.exists(),
            "the player's ROMs are never touched"
        );

        // A combined ROM the player chose in Play, outside pallago's folder, stays.
        let own = dir.join("own.sfc");
        fs::write(&own, "built").unwrap();
        roms.insert(rom_key(&combined), path(&own));
        assert_eq!(
            builds(std::slice::from_ref(&game), &mut roms, &copies),
            vec![]
        );
        assert_eq!(roms.get(&rom_key(&combined)), Some(&path(&own)));
        fs::remove_dir_all(&dir).unwrap();
    }

    // smz3:
    #[test]
    fn view_names_each_part_found_or_missing_and_is_ready_only_once_built() {
        let dir = temp_dir("library-parts");
        let sm = dir.join("sm.sfc");
        let built = dir.join("cc.sfc");
        fs::write(&sm, "sm").unwrap();
        fs::write(&built, "built").unwrap();
        let state = LibraryState {
            games: Some(vec![smz3("cc")]),
            ..Default::default()
        };
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let show = |roms: &BTreeMap<String, String>| {
            view(
                &state,
                &BTreeSet::new(),
                &[],
                roms,
                &BTreeMap::new(),
                &BTreeMap::new(),
                Os::MacOs,
            )
            .games
            .remove(0)
        };
        let mut roms = BTreeMap::from([(rom_key("aa"), path(&sm))]);
        let one = show(&roms);
        assert_eq!(
            one.parts,
            vec![
                LibraryPart {
                    label: "Super Metroid (Japan, USA)".into(),
                    rom: Some(LibraryFile {
                        path: path(&sm),
                        entry: None,
                        note: None
                    }),
                },
                LibraryPart {
                    label: "A Link to the Past (Japan 1.0)".into(),
                    rom: None
                },
            ]
        );
        assert!(one.play_supported && !one.play_ready);
        roms.insert(rom_key("bb"), path(&sm));
        roms.insert(rom_key("cc"), path(&built));
        let both = show(&roms);
        assert!(both.parts.iter().all(|p| p.rom.is_some()));
        assert!(both.play_ready);
        assert!(emerald_view_has_no_parts());
        fs::remove_dir_all(&dir).unwrap();
    }

    fn emerald_view_has_no_parts() -> bool {
        let state = LibraryState {
            games: Some(vec![emerald()]),
            ..Default::default()
        };
        let v = view(
            &state,
            &BTreeSet::new(),
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            Os::MacOs,
        );
        v.games[0].parts.is_empty()
    }

    #[test]
    fn games_without_a_rom_add_no_scan_targets() {
        let games = [
            RomGame {
                game: "Hollow Knight".into(),
                hashes: vec![],
                patch_file_endings: vec![],
                rom_file_ending: String::new(),
                description: String::new(),
                parts: vec![],
            },
            emerald(),
        ];
        let t = targets(&games);
        assert_eq!(t.endings, BTreeSet::from([".gba".to_string()]));
        assert_eq!(t.hashes.len(), 1);
    }

    #[tokio::test]
    async fn an_old_games_cache_without_descriptions_is_a_different_file() {
        // The helper's reply grew descriptions and every game, so app.rs names the cache file
        // roms-2.json; an old roms.json is never read.
        let dir = temp_dir("library-cache-old");
        let old = dir.join("cache/roms.json");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, r#"{"version":"0.6.3","games":[{"game":"Old","hashes":[],"patch_file_endings":[],"rom_file_ending":""}]}"#).unwrap();
        let run: CatalogRun = std::sync::Arc::new(|_args, _input| {
            Box::pin(async {
                Ok(
                    serde_json::json!({"version": "0.6.3", "games": [emerald()]})
                        .to_string()
                        .into_bytes(),
                )
            })
        });
        let fresh = dir.join("cache/roms-2.json");
        assert_eq!(
            rom_games(&run, Some(&fresh)).await.unwrap(),
            vec![emerald()]
        );
        // And an old file read anyway still parses: the missing description is empty.
        let parsed = rom_games(&run, Some(&old)).await.unwrap();
        assert_eq!(parsed[0].description, "");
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

    fn scan_cached(dir: &Path, targets: &Targets, cache: ScanCache) -> (Scan, ScanCache) {
        scan(&[dir.to_path_buf()], targets, cache, |_, _| {})
    }

    #[test]
    fn progress_sees_every_file_once_and_ends_at_the_total() {
        let dir = temp_dir("scan-progress");
        fs::write(dir.join("a.gba"), b"a").unwrap();
        fs::write(dir.join("b.gba"), b"b").unwrap();
        write_zip(&dir.join("c.zip"), &[("c.gba", b"c")]);
        fs::write(dir.join("notes.txt"), b"skipped").unwrap();
        fs::write(dir.join("disc.iso"), b"skipped").unwrap();
        let mut calls = Vec::new();
        scan(
            std::slice::from_ref(&dir),
            &targets(&[emerald()]),
            ScanCache::default(),
            |done, total| calls.push((done, total)),
        );
        // The list is known first, then each file reports once.
        assert_eq!(calls, [(0, 3), (1, 3), (2, 3), (3, 3)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes `bytes` over `file` and gives it back its old modified time.
    fn overwrite_keeping_time(file: &Path, bytes: &[u8]) {
        let modified = fs::metadata(file).unwrap().modified().unwrap();
        fs::write(file, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    #[test]
    fn an_unchanged_file_is_not_read_again() {
        let dir = temp_dir("cache-hit");
        let rom = dir.join("a.gba");
        fs::write(&rom, b"original").unwrap();
        let targets = targets(&[emerald()]);
        let (first, cache) = scan_cached(&dir, &targets, ScanCache::default());
        assert_eq!(first.unrecognised.len(), 1);
        // Same length and time, other bytes: a re-read would see a different MD5.
        overwrite_keeping_time(&rom, b"tampered");
        let (_, again) = scan_cached(&dir, &targets, cache.clone());
        assert_eq!(again, cache, "the record was reused, so nothing was opened");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_changed_length_or_time_is_read_again() {
        let dir = temp_dir("cache-miss");
        let rom = dir.join("a.gba");
        fs::write(&rom, b"original").unwrap();
        let targets = targets(&[emerald()]);
        let (_, cache) = scan_cached(&dir, &targets, ScanCache::default());
        overwrite_keeping_time(&rom, b"tampered");
        let modified = fs::metadata(&rom).unwrap().modified().unwrap();
        // A later modified time.
        fs::File::options()
            .write(true)
            .open(&rom)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(5))
            .unwrap();
        let (_, newer) = scan_cached(&dir, &targets, cache.clone());
        assert_ne!(newer, cache, "a new modified time means a re-read");
        fs::write(&rom, b"a longer file than before").unwrap();
        let (_, longer) = scan_cached(&dir, &targets, newer.clone());
        assert_ne!(longer, newer, "a new length means a re-read");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_removed_files_record_is_dropped() {
        let dir = temp_dir("cache-drop");
        fs::write(dir.join("a.gba"), b"a").unwrap();
        fs::write(dir.join("b.gba"), b"b").unwrap();
        let targets = targets(&[emerald()]);
        let (_, cache) = scan_cached(&dir, &targets, ScanCache::default());
        assert_eq!(cache.files.len(), 2);
        fs::remove_file(dir.join("b.gba")).unwrap();
        let (_, cache) = scan_cached(&dir, &targets, cache);
        assert_eq!(cache.files.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zip_without_roms_is_recorded_too() {
        let dir = temp_dir("cache-empty-zip");
        write_zip(&dir.join("docs.zip"), &[("readme.txt", b"hi")]);
        let (_, cache) = scan_cached(&dir, &targets(&[emerald()]), ScanCache::default());
        assert_eq!(cache.files.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bad_cache_file_is_an_empty_cache() {
        let dir = temp_dir("cache-bad");
        let file = dir.join("rom-scan.json");
        assert_eq!(ScanCache::load(&file), ScanCache::default(), "missing");
        fs::write(&file, b"{ not json").unwrap();
        assert_eq!(ScanCache::load(&file), ScanCache::default(), "corrupt");
        fs::write(&file, br#"{"version":99,"endings":[],"files":{}}"#).unwrap();
        assert_eq!(
            ScanCache::load(&file),
            ScanCache::default(),
            "other version"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_saved_cache_loads_back() {
        let dir = temp_dir("cache-roundtrip");
        write_zip(&dir.join("a.zip"), &[("a.gba", b"abc")]);
        let (_, cache) = scan_cached(&dir, &targets(&[emerald()]), ScanCache::default());
        let file = dir.join("rom-scan.json");
        cache.save(&file).unwrap();
        assert_eq!(ScanCache::load(&file), cache);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hash_recorded_while_no_game_matched_is_found_once_the_targets_include_it() {
        let dir = temp_dir("cache-new-game");
        let rom = dir.join("a.gba");
        fs::write(&rom, b"original").unwrap();
        let (first, cache) = scan_cached(&dir, &targets(&[emerald()]), ScanCache::default());
        assert!(first.found.is_empty());
        // The file is unchanged and no longer readable as it was: only the record can answer.
        overwrite_keeping_time(&rom, b"tampered");
        let hash = md5_of(b"original");
        let (second, _) = scan_cached(&dir, &targets(&[game("GBA", ".gba", &[&hash])]), cache);
        assert_eq!(second.found[&hash], plain(rom));
        fs::remove_dir_all(&dir).unwrap();
    }
}
