//! The Library: every game Archipelago patches a ROM for (`catalog.py roms`), and which of their base
//! ROMs sit in the player's ROM folders. Scanning only reads: it never writes, copies, moves or
//! renames a file, and never follows a symlink.

use crate::api::{LibraryGame, LibraryView};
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
    "Pallago's copy of Archipelago isn't installed, so it can't list games.";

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

/// What one pass over the folders found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// The first file found per known MD5.
    pub found: BTreeMap<String, PathBuf>,
    /// Files with a ROM ending whose MD5 matches no game.
    pub unrecognised: Vec<PathBuf>,
}

/// Walks every folder and its subfolders. `endings` are lowercase with the dot; `hashes` lowercase hex.
/// Symlinks are skipped, so nothing outside the folders is read. Unreadable files and folders are skipped.
pub fn scan(folders: &[PathBuf], endings: &BTreeSet<String>, hashes: &BTreeSet<String>) -> Scan {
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
                } else if kind.is_file() && has_ending(&path, endings) && seen.insert(path.clone())
                {
                    let small = entry.metadata().is_ok_and(|m| m.len() <= MAX_ROM_SIZE);
                    let Some(md5) = small.then(|| md5_file(&path).ok()).flatten() else {
                        continue;
                    };
                    if hashes.contains(&md5) {
                        result.found.entry(md5).or_insert(path);
                    } else {
                        result.unrecognised.push(path);
                    }
                }
            }
        }
    }
    result.unrecognised.sort();
    result
}

fn has_ending(path: &Path, endings: &BTreeSet<String>) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| endings.contains(&format!(".{}", e.to_ascii_lowercase())))
}

/// Streams the file through MD5, 64 KiB at a time.
fn md5_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// The settings key Play remembers a ROM under (`app.rs` `rom_key`).
pub fn rom_key(md5: &str) -> String {
    format!("rom.{md5}")
}

/// Remembers each found ROM still inside one of `folders` (one may have been removed while the
/// scan ran), unless a remembered ROM for that MD5 still exists.
pub fn remember(
    roms: &mut BTreeMap<String, String>,
    found: &BTreeMap<String, PathBuf>,
    folders: &[String],
) {
    for (md5, path) in found {
        if !folders.iter().any(|folder| path.starts_with(folder)) {
            continue;
        }
        let key = rom_key(md5);
        if !roms.get(&key).is_some_and(|p| Path::new(p).is_file()) {
            roms.insert(key, path.to_string_lossy().into_owned());
        }
    }
}

/// Forgets remembered ROMs inside `folder`, when the player removes it.
pub fn forget_under(roms: &mut BTreeMap<String, String>, folder: &Path) {
    roms.retain(|_, path| !Path::new(path).starts_with(folder));
}

/// The Library's scan state, kept by the app between calls.
#[derive(Debug, Default)]
pub struct LibraryState {
    pub scanning: bool,
    /// A rescan was asked for while one ran: run once more at the end.
    pub dirty: bool,
    pub games: Option<Vec<RomGame>>,
    pub error: Option<String>,
    pub unrecognised: Vec<PathBuf>,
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

/// The Library as the screen shows it. Remembered ROMs and patches count only while they exist.
pub fn view(
    state: &LibraryState,
    folders: &[String],
    roms: &BTreeMap<String, String>,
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
                .cloned();
            LibraryGame {
                name: game.game.clone(),
                checkable: !game.hashes.is_empty(),
                play_ready: rom.is_some() && supported_game(&game.game, os).is_some(),
                rom,
                patch: patches.get(&game.game).filter(|p| exists(p)).cloned(),
                patch_file_endings: game.patch_file_endings.clone(),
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
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        unrecognised_count: state.unrecognised.len(),
    }
}

/// The endings and hashes a scan looks for.
pub fn targets(games: &[RomGame]) -> (BTreeSet<String>, BTreeSet<String>) {
    let endings = games
        .iter()
        .filter(|g| !g.rom_file_ending.is_empty())
        .map(|g| g.rom_file_ending.to_ascii_lowercase())
        .collect();
    let hashes = games
        .iter()
        .flat_map(|g| &g.hashes)
        .map(|h| h.to_ascii_lowercase())
        .collect();
    (endings, hashes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    // MD5s of the test files' contents.
    const LIBRARY_ROM: &str = "6f2dacf5bcb6d453fb8fc0490f89697f"; // "library rom"

    fn emerald() -> RomGame {
        RomGame {
            game: "Pokemon Emerald".into(),
            hashes: vec![LIBRARY_ROM.into()],
            patch_file_endings: vec![".apemerald".into()],
            rom_file_ending: ".gba".into(),
        }
    }

    fn scan_one(folder: &Path) -> Scan {
        let (endings, hashes) = targets(&[emerald()]);
        scan(&[folder.to_path_buf()], &endings, &hashes)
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
                dir.join("gba/deep/Emerald (U).GBA")
            )])
        );
        assert_eq!(result.unrecognised, vec![dir.join("gba/hack.gba")]);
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
        let (endings, hashes) = targets(&[emerald()]);
        let result = scan(&[dir.clone(), dir.join("sub")], &endings, &hashes);
        assert_eq!(result.unrecognised, vec![dir.join("sub/hack.gba")]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remember_keeps_an_existing_rom_and_replaces_a_missing_one() {
        let dir = temp_dir("library-remember");
        let kept = dir.join("kept.gba");
        fs::write(&kept, "x").unwrap();
        let found = BTreeMap::from([
            ("aa".to_string(), dir.join("new-a.gba")),
            ("bb".to_string(), dir.join("new-b.gba")),
            ("cc".to_string(), PathBuf::from("/removed/c.gba")),
        ]);
        let mut roms = BTreeMap::from([
            ("rom.aa".to_string(), kept.to_string_lossy().into_owned()),
            ("rom.bb".to_string(), "/gone.gba".to_string()),
        ]);
        remember(&mut roms, &found, &[dir.to_string_lossy().into_owned()]);
        assert!(
            !roms.contains_key("rom.cc"),
            "its folder was removed during the scan"
        );
        assert_eq!(roms["rom.aa"], kept.to_string_lossy());
        assert_eq!(roms["rom.bb"], dir.join("new-b.gba").to_string_lossy());
        forget_under(&mut roms, &dir);
        assert!(roms.is_empty());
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
        let patch = dir.join("Bridge.apemerald");
        fs::write(&rom, "x").unwrap();
        fs::write(&patch, "x").unwrap();
        let alttp = RomGame {
            game: "A Link to the Past".into(),
            hashes: vec!["cc".into()],
            patch_file_endings: vec![".aplttp".into()],
            rom_file_ending: ".sfc".into(),
        };
        let unchecked = RomGame {
            game: "Mystery".into(),
            hashes: vec![],
            ..alttp.clone()
        };
        let state = LibraryState {
            games: Some(vec![emerald(), alttp, unchecked]),
            unrecognised: (0..150)
                .map(|i| PathBuf::from(format!("/r/{i}.gba")))
                .collect(),
            ..Default::default()
        };
        let roms = BTreeMap::from([
            (rom_key(LIBRARY_ROM), rom.to_string_lossy().into_owned()),
            ("rom.cc".to_string(), rom.to_string_lossy().into_owned()),
        ]);
        let patches = BTreeMap::from([
            (
                "Pokemon Emerald".to_string(),
                patch.to_string_lossy().into_owned(),
            ),
            ("A Link to the Past".to_string(), "/gone.aplttp".to_string()),
        ]);
        let view = view(&state, &["/roms".into()], &roms, &patches, Os::MacOs);
        let [emerald, alttp, mystery] = &view.games[..] else {
            panic!("{view:?}")
        };
        assert!(emerald.play_ready && emerald.checkable);
        assert_eq!(emerald.patch.as_deref(), Some(&*patch.to_string_lossy()));
        assert_eq!(alttp.rom.as_deref(), Some(&*rom.to_string_lossy()));
        assert!(!alttp.play_ready, "Play doesn't support ALttP yet");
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
