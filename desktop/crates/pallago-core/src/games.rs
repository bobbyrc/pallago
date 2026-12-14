//! flows: the games pallago remembers, kept in `games.json` beside `settings.json`, each with its
//! own folder `games/<id>/` in the data folder (its settings file, generated game and patch).
use crate::api::{GameStart, SavedGame};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const UNREADABLE: &str = "pallago couldn't read the shuffled game.";
pub(crate) const NO_PATCH: &str = "The shuffled game is missing a file pallago needs.";
pub(crate) const NOT_WRITTEN: &str = "pallago couldn't save a file the game needs.";

/// The length of the ids pallago makes: lowercase hex, from a UUID.
pub(crate) const ID_LEN: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GameRecord {
    pub id: String,
    pub game: String,
    pub start: GameStart,
    pub name: String,
    pub created_ms: i64,
    #[serde(default)]
    pub played_ms: Option<i64>,
    #[serde(default)]
    pub done: usize,
    #[serde(default)]
    pub total: usize,
    /// The generated game, once shuffled.
    #[serde(default)]
    pub zip: Option<PathBuf>,
    /// "" for none.
    #[serde(default)]
    pub password: String,
    /// The port its room last ran on.
    #[serde(default)]
    pub port: Option<u16>,
    // invited:
    /// The link or address of the room someone else runs; `None` when pallago runs it here.
    #[serde(default)]
    pub joined: Option<String>,
}

impl GameRecord {
    pub fn view(&self, starting: bool) -> SavedGame {
        SavedGame {
            id: self.id.clone(),
            game: self.game.clone(),
            start: self.start.clone(),
            name: self.name.clone(),
            created_ms: self.created_ms,
            played_ms: self.played_ms,
            done: self.done,
            total: self.total,
            starting,
            joined: self.joined.is_some(),
        }
    }
}

/// Missing, unreadable or corrupt files start empty, as settings do.
pub(crate) fn load(path: &Path) -> Vec<GameRecord> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// For a read-then-write: only a missing file counts as empty. A corrupt or unreadable file is an
/// error, so the write that follows cannot replace it.
pub(crate) fn load_for_edit(path: &Path) -> io::Result<Vec<GameRecord>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub(crate) fn save(path: &Path, games: &[GameRecord]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let bytes = serde_json::to_vec_pretty(games).map_err(io::Error::other)?;
    let mut file = fs::File::create(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}

/// Most recent first, by when a start last reached the end, else when the game was made.
pub(crate) fn sorted(mut games: Vec<GameRecord>) -> Vec<GameRecord> {
    games.sort_by_key(|g| std::cmp::Reverse(g.played_ms.unwrap_or(g.created_ms)));
    games
}

/// The game's own folder. Only an id of the shape pallago makes gives one, so a record edited
/// by hand ("../x", an absolute path) can never point a write or a delete outside `games/`.
pub(crate) fn folder(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    let made_here = id.len() == ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if made_here {
        Ok(data_dir.join("games").join(id))
    } else {
        Err("pallago can't open this game's files.".into())
    }
}

/// The seed in a generated game's name: `AP_123.zip` gives "123".
pub(crate) fn seed(zip: &Path) -> String {
    zip.file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.strip_prefix("AP_").unwrap_or(stem).to_string())
        .unwrap_or_default()
}

// invited:
/// The prefix of a friend's file while it is being copied in; never taken for the kept file.
const INCOMING: &str = ".incoming-";

/// A plain file (not a link) in the folder with a patch file's name.
fn is_kept_patch(path: &Path) -> bool {
    let named = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| !n.starts_with(INCOMING));
    named
        && crate::room_link::is_patch_file(path)
        && fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// The patch file kept in the game's folder, if there is one.
pub(crate) fn kept_patch(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_kept_patch(path))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Copies a friend's patch file into the game's folder, in place of any kept before. The name
/// is the file's own last component, so it stays inside `folder`. The copy goes to a new
/// temporary file first and is renamed into place, so a failed copy leaves the old file, and a
/// link already in the folder is replaced rather than written through.
pub(crate) fn keep_patch(source: &Path, folder: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .filter(|_| crate::room_link::is_patch_file(source))
        .ok_or_else(|| "pallago can't use that file here.".to_string())?;
    fs::create_dir_all(folder).map_err(|_| NOT_WRITTEN.to_string())?;
    let target = folder.join(name);
    let same = is_kept_patch(&target)
        && matches!((fs::canonicalize(source), fs::canonicalize(&target)), (Ok(a), Ok(b)) if a == b);
    if !same {
        let temp = folder.join(format!("{INCOMING}{}", uuid::Uuid::new_v4().simple()));
        let copied = copy_new(source, &temp).and_then(|_| fs::rename(&temp, &target));
        if copied.is_err() {
            let _ = fs::remove_file(&temp);
            return Err("pallago couldn't read that file.".to_string());
        }
    }
    let others = fs::read_dir(folder).map_err(|_| NOT_WRITTEN.to_string())?;
    for old in others.flatten().map(|entry| entry.path()) {
        if old != target && is_kept_patch(&old) {
            fs::remove_file(old).map_err(|_| NOT_WRITTEN.to_string())?;
        }
    }
    Ok(target)
}

/// Copies `source` into a file that must not exist yet (so never through a link), synced.
fn copy_new(source: &Path, temp: &Path) -> io::Result<()> {
    let mut from = fs::File::open(source)?;
    let mut to = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)?;
    io::copy(&mut from, &mut to)?;
    to.sync_all()
}

/// Copies the game's patch file out of the zip into `folder`; an existing copy is reused.
pub(crate) fn extract_patch(zip: &Path, folder: &Path) -> Result<PathBuf, String> {
    let file = fs::File::open(zip).map_err(|_| UNREADABLE.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| UNREADABLE.to_string())?;
    let names: Vec<String> = archive.file_names().map(str::to_string).collect();
    let entry = names
        .iter()
        .find(|name| crate::room_link::is_patch_file(Path::new(name)))
        .ok_or_else(|| NO_PATCH.to_string())?;
    let file_name = Path::new(entry)
        .file_name()
        .ok_or_else(|| NO_PATCH.to_string())?;
    let target = folder.join(file_name);
    if target.exists() {
        return Ok(target);
    }
    let mut member = archive.by_name(entry).map_err(|_| UNREADABLE.to_string())?;
    let mut bytes = Vec::new();
    member
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE.to_string())?;
    fs::create_dir_all(folder).map_err(|_| NOT_WRITTEN.to_string())?;
    fs::write(&target, bytes).map_err(|_| NOT_WRITTEN.to_string())?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::io::Cursor;

    fn record(id: &str, created_ms: i64, played_ms: Option<i64>) -> GameRecord {
        GameRecord {
            id: id.into(),
            game: "Pokemon Emerald".into(),
            start: GameStart::Rom,
            name: "Bridge".into(),
            created_ms,
            played_ms,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
            joined: None,
        }
    }

    fn zip_with_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("games-round-trip");
        let path = dir.join("nested").join("games.json");
        let second = GameRecord {
            start: GameStart::Recipe {
                id: "pokemon-emerald".into(),
            },
            zip: Some(PathBuf::from("/g/AP_1.zip")),
            password: "pw".into(),
            port: Some(38281),
            joined: Some("https://archipelago.gg/room/abc".into()),
            played_ms: Some(5),
            done: 2,
            total: 7,
            ..record("b", 2, None)
        };
        let games = vec![record("a", 1, None), second];
        save(&path, &games).unwrap();
        assert_eq!(load(&path), games);
    }

    #[test]
    fn missing_or_corrupt_files_load_as_empty() {
        let dir = temp_dir("games-load-empty");
        let path = dir.join("games.json");
        assert!(load(&path).is_empty());
        fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_empty());
    }

    #[test]
    fn load_for_edit_treats_only_a_missing_file_as_empty() {
        let dir = temp_dir("games-load-for-edit");
        let path = dir.join("games.json");
        assert!(load_for_edit(&path).unwrap().is_empty());
        fs::create_dir_all(&path).unwrap();
        assert!(load_for_edit(&path).is_err());
    }

    #[test]
    fn an_edit_of_a_corrupt_games_file_leaves_it_unchanged() {
        let dir = temp_dir("games-edit-corrupt");
        let path = dir.join("games.json");
        fs::write(&path, "not json").unwrap();
        // The same steps as flows' edit_games: read, change, save.
        let edit = || -> io::Result<()> {
            let mut list = load_for_edit(&path)?;
            list.push(record("a", 1, None));
            save(&path, &list)
        };
        assert!(edit().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not json");
    }

    #[test]
    fn sorted_puts_a_later_play_ahead_of_a_newer_unplayed_game() {
        let games = sorted(vec![
            record("new", 300, None),
            record("played", 100, Some(400)),
        ]);
        let ids: Vec<&str> = games.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["played", "new"]);
    }

    #[test]
    fn seed_drops_the_archipelago_prefix() {
        assert_eq!(seed(Path::new("/x/AP_4711.zip")), "4711");
    }

    #[test]
    fn extract_patch_writes_the_patch_into_the_folder() {
        let dir = temp_dir("games-patch");
        let zip = dir.join("AP_4711.zip");
        let bytes = zip_with_entries(&[
            ("AP_4711.archipelago", b"config"),
            ("AP_4711_P1_Bridge.apemerald", b"patch"),
        ]);
        fs::write(&zip, bytes).unwrap();
        let folder = dir.join("games").join("4711");
        let patch = extract_patch(&zip, &folder).unwrap();
        assert_eq!(patch, folder.join("AP_4711_P1_Bridge.apemerald"));
        assert_eq!(fs::read(&patch).unwrap(), b"patch");
    }

    // invited:
    #[test]
    fn keep_patch_replaces_the_kept_file_and_ignores_others() {
        let dir = temp_dir("games-keep-patch");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("player.yaml"), "x").unwrap();
        fs::write(folder.join("old.apemerald"), "old").unwrap();
        let source = dir.join("AP_9_P2_Mara.apemerald");
        fs::write(&source, "new").unwrap();
        let kept = keep_patch(&source, &folder).unwrap();
        assert_eq!(kept, folder.join("AP_9_P2_Mara.apemerald"));
        assert_eq!(kept_patch(&folder), Some(kept));
        assert!(!folder.join("old.apemerald").exists());
        assert!(folder.join("player.yaml").exists());
        assert!(keep_patch(&dir.join("notes.txt"), &folder).is_err());
        assert_eq!(kept_patch(&dir.join("nowhere")), None);
    }

    #[test]
    fn keep_patch_of_the_kept_file_itself_leaves_it_whole() {
        let dir = temp_dir("games-keep-same");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let kept = folder.join("AP_1_P1_Bridge.apemerald");
        fs::write(&kept, "patch").unwrap();
        assert_eq!(keep_patch(&kept, &folder).unwrap(), kept);
        assert_eq!(fs::read(&kept).unwrap(), b"patch");
    }

    #[cfg(unix)]
    #[test]
    fn keep_patch_never_writes_through_a_link_in_the_folder() {
        let dir = temp_dir("games-keep-link");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let outside = dir.join("outside.txt");
        fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("AP_1_P1_Bridge.apemerald")).unwrap();
        let source = dir.join("AP_1_P1_Bridge.apemerald");
        fs::write(&source, "patch").unwrap();
        let kept = keep_patch(&source, &folder).unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        assert!(fs::symlink_metadata(&kept).unwrap().file_type().is_file());
        assert_eq!(fs::read(&kept).unwrap(), b"patch");
    }

    #[test]
    fn a_copy_that_fails_half_way_keeps_the_good_file_and_leaves_nothing() {
        let dir = temp_dir("games-keep-partial");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let good = folder.join("B_good.apemerald");
        fs::write(&good, "good").unwrap();
        // A folder with a patch name opens but cannot be read: the copy fails after it began.
        let unreadable = dir.join("A_broken.apemerald");
        fs::create_dir_all(&unreadable).unwrap();
        assert!(keep_patch(&unreadable, &folder).is_err());
        let names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["B_good.apemerald"]);
        // A leftover from a crash mid-copy is never taken for the kept file.
        fs::write(folder.join(".incoming-x.apemerald"), "part").unwrap();
        assert_eq!(kept_patch(&folder), Some(good));
    }

    #[test]
    fn a_record_from_before_joined_games_loads_as_hosted_here() {
        let dir = temp_dir("games-old-record");
        let path = dir.join("games.json");
        fs::write(
            &path,
            r#"[{"id":"a","game":"G","start":{"kind":"rom"},"name":"N","createdMs":1}]"#,
        )
        .unwrap();
        assert_eq!(load(&path)[0].joined, None);
    }

    #[test]
    fn extract_patch_without_a_patch_says_so() {
        let dir = temp_dir("games-no-patch");
        let zip = dir.join("AP_4711.zip");
        fs::write(
            &zip,
            zip_with_entries(&[("AP_4711.archipelago", b"config")]),
        )
        .unwrap();
        assert_eq!(
            extract_patch(&zip, &dir.join("games")),
            Err(NO_PATCH.to_string())
        );
    }
}
