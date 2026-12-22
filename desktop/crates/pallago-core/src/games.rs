//! flows: the games pallago remembers, kept in `games.json` beside `settings.json`, each with its
//! own folder `games/<id>/` in the data folder (its settings file, generated game and patch).
use crate::api::{Friend, GameStart, SavedGame};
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
    /// What the run is called on Continue; empty in old files, which load fills in.
    #[serde(default)]
    pub title: String,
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
    // friends:
    /// The friends a game set up here is shuffled with; `None` for a game played alone or joined.
    #[serde(default)]
    pub friends: Option<Vec<FriendRecord>>,
    /// It runs on archipelago.gg rather than this computer.
    #[serde(default)]
    pub website: bool,
    /// The archipelago.gg room link, once its room was opened.
    #[serde(default)]
    pub link: Option<String>,
    /// The session reached its goal at least once; never unset.
    #[serde(default)]
    pub finished: bool,
}

// friends:
/// A friend's settings file, copied into the game's folder as `file`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FriendRecord {
    pub name: String,
    pub game: String,
    pub file: String,
    /// rom-warning: their game can't be shuffled without its base ROM (host.py inspect's `needs_rom`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_rom: bool,
}

impl GameRecord {
    pub fn view(&self, starting: bool) -> SavedGame {
        SavedGame {
            id: self.id.clone(),
            game: self.game.clone(),
            start: self.start.clone(),
            name: self.name.clone(),
            title: self.title.clone(),
            created_ms: self.created_ms,
            played_ms: self.played_ms,
            done: self.done,
            total: self.total,
            starting,
            joined: self.joined.is_some(),
            // friends:
            friends: self.friends.as_ref().map(|friends| {
                friends
                    .iter()
                    .map(|f| Friend {
                        name: f.name.clone(),
                        game: f.game.clone(),
                        missing: false,
                        needs_rom: false,
                        rom_addable: false,
                    })
                    .collect()
            }),
            collecting: self.collecting(),
            website: self.website,
            link: self.link.clone(),
            finished: self.finished,
            live: false,
            running: false,
        }
    }

    // friends:
    /// A game with friends whose players can still change: it hasn't been shuffled, or its
    /// archipelago.gg room never opened (so no one can have played it).
    pub fn collecting(&self) -> bool {
        self.friends.is_some() && (self.zip.is_none() || (self.website && self.link.is_none()))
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

/// Two players' names give the same file name, so pallago can't tell whose file is whose.
pub(crate) const SAME_NAMES: &str = "Two players in this game have names pallago can't tell apart.";

/// Copies the game's patch file out of the zip into `folder`; an existing copy is reused. A zip
/// with one patch file gives that one. With several (a friends' game), it gives the patch for
/// `name`, the local player's name in the game, and fails rather than guess when two match.
pub(crate) fn extract_patch(zip: &Path, folder: &Path, name: &str) -> Result<PathBuf, String> {
    let (mut archive, patches) = open_patches(zip)?;
    let entry = match patches.as_slice() {
        [only] => only.clone(),
        _ => patch_for(&patches, name)?.ok_or_else(|| NO_PATCH.to_string())?,
    };
    write_member(&mut archive, &entry, folder)
}

// friends:
/// Copies the patch file the shuffle made for player `name` (a friend) into `folder`; `None`
/// when their game needs none. Never guesses: two matching files is an error.
pub(crate) fn extract_patch_for(
    zip: &Path,
    folder: &Path,
    name: &str,
) -> Result<Option<PathBuf>, String> {
    let (mut archive, patches) = open_patches(zip)?;
    match patch_for(&patches, name)? {
        Some(entry) => write_member(&mut archive, &entry, folder).map(Some),
        None => Ok(None),
    }
}

type Archive = zip::ZipArchive<fs::File>;

/// The zip, and the names of its patch files.
fn open_patches(zip: &Path) -> Result<(Archive, Vec<String>), String> {
    let file = fs::File::open(zip).map_err(|_| UNREADABLE.to_string())?;
    let archive = zip::ZipArchive::new(file).map_err(|_| UNREADABLE.to_string())?;
    let patches = archive
        .file_names()
        .filter(|n| crate::room_link::is_patch_file(Path::new(n)))
        .map(str::to_string)
        .collect();
    Ok((archive, patches))
}

/// The one patch file for `name`; an error when more than one matches.
fn patch_for(patches: &[String], name: &str) -> Result<Option<String>, String> {
    let mut found = patches.iter().filter(|n| is_patch_for(n, name));
    match (found.next(), found.next()) {
        (Some(_), Some(_)) => Err(SAME_NAMES.to_string()),
        (one, _) => Ok(one.cloned()),
    }
}

/// Writes zip member `entry` into `folder` under its own last name component. A plain file
/// already there is reused; anything else there (a link) is replaced, never written through:
/// the bytes go to a new temporary file that is renamed into place.
fn write_member(archive: &mut Archive, entry: &str, folder: &Path) -> Result<PathBuf, String> {
    let file_name = Path::new(entry)
        .file_name()
        .ok_or_else(|| NO_PATCH.to_string())?;
    let target = folder.join(file_name);
    if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_file()) {
        return Ok(target);
    }
    let mut member = archive.by_name(entry).map_err(|_| UNREADABLE.to_string())?;
    let mut bytes = Vec::new();
    member
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE.to_string())?;
    fs::create_dir_all(folder).map_err(|_| NOT_WRITTEN.to_string())?;
    let temp = folder.join(format!("{INCOMING}{}", uuid::Uuid::new_v4().simple()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut f| f.write_all(&bytes).and_then(|_| f.sync_all()))
        .and_then(|_| fs::rename(&temp, &target));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(NOT_WRITTEN.to_string());
    }
    Ok(target)
}

/// A name as Archipelago writes it into a file name: `<>:"/\|?*` dropped, spaces as `_`. Two
/// players whose names give the same file name can't be told apart by their files.
pub(crate) fn file_safe(name: &str) -> String {
    name.chars()
        .filter(|c| !"<>:\"/\\|?*".contains(*c))
        .map(|c| if c == ' ' { '_' } else { c })
        .collect()
}

/// Whether a patch file's stem is `AP_<digits>_P<digits>_<file_safe(name)>`.
fn is_patch_for(entry: &str, name: &str) -> bool {
    fn digits(s: &str) -> Option<&str> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (n > 0).then(|| &s[n..])
    }
    let safe = file_safe(name);
    let stem = Path::new(entry)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    stem.strip_prefix("AP_")
        .and_then(digits)
        .and_then(|rest| rest.strip_prefix("_P"))
        .and_then(digits)
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|rest| rest == safe)
}

// friends:
/// Deletes `path` only when it sits directly in `folder`, so a games.json edited by hand can
/// never point a delete elsewhere. A link there is removed, never what it points to.
pub(crate) fn remove_own(folder: &Path, path: &Path) {
    let inside = path.file_name().is_some()
        && path.parent().is_some_and(|parent| {
            matches!((fs::canonicalize(parent), fs::canonicalize(folder)), (Ok(a), Ok(b)) if a == b)
        });
    if inside {
        let _ = fs::remove_file(path);
    }
}

// friends:
/// Copies a friend's file into the game's folder under a new temporary name (never through a
/// link, never touching the source), so it can be checked before it is kept.
pub(crate) fn friend_copy(source: &Path, folder: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(folder).map_err(|_| NOT_WRITTEN.to_string())?;
    let temp = folder.join(format!("{INCOMING}{}", uuid::Uuid::new_v4().simple()));
    if copy_new(source, &temp).is_err() {
        let _ = fs::remove_file(&temp);
        return Err("pallago couldn't read that file.".into());
    }
    Ok(temp)
}

// friends:
/// Keeps a checked copy under a name pallago makes, `friend-<32 hex>.yaml`; returns that name.
pub(crate) fn friend_keep(temp: &Path, folder: &Path) -> Result<String, String> {
    let name = format!("friend-{}.yaml", uuid::Uuid::new_v4().simple());
    if fs::rename(temp, folder.join(&name)).is_err() {
        let _ = fs::remove_file(temp);
        return Err(NOT_WRITTEN.to_string());
    }
    Ok(name)
}

// friends:
/// The kept friend's file `file` in `folder`. Only a name of the shape `friend_keep` makes, and a
/// plain file (not a link), so a record edited by hand can never point outside the folder.
pub(crate) fn friend_file(folder: &Path, file: &str) -> Option<PathBuf> {
    let middle = file.strip_prefix("friend-")?.strip_suffix(".yaml")?;
    let shaped = middle.len() == 32
        && middle
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let path = folder.join(file);
    let plain = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
    (shaped && plain).then_some(path)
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
            title: "Run".into(),
            created_ms,
            played_ms,
            done: 0,
            total: 0,
            zip: None,
            password: String::new(),
            port: None,
            joined: None,
            // friends:
            friends: None,
            website: false,
            link: None,
            finished: false,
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
    fn a_game_saved_before_finished_loads_unfinished_and_the_view_keeps_the_link_not_the_password()
    {
        let dir = temp_dir("games-finished");
        let path = dir.join("games.json");
        fs::write(
            &path,
            r#"[{"id":"a","game":"G","start":{"kind":"rom"},"name":"N","createdMs":1}]"#,
        )
        .unwrap();
        assert!(!load(&path)[0].finished);
        let done = GameRecord {
            finished: true,
            website: true,
            link: Some("https://archipelago.gg/room/abc".into()),
            password: "pw-secret".into(),
            ..record("b", 2, None)
        };
        let view = done.view(false);
        assert!(view.finished);
        assert_eq!(
            view.link.as_deref(),
            Some("https://archipelago.gg/room/abc")
        );
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("pw-secret"), "{json}");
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
        let patch = extract_patch(&zip, &folder, "Bridge").unwrap();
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
            extract_patch(&zip, &dir.join("games"), "Bridge"),
            Err(NO_PATCH.to_string())
        );
    }

    // friends:
    #[test]
    fn a_friends_game_round_trips_and_an_old_record_loads_without_the_new_keys() {
        let dir = temp_dir("games-friends-round-trip");
        let path = dir.join("games.json");
        let friended = GameRecord {
            friends: Some(vec![FriendRecord {
                name: "Mara".into(),
                game: "Stardew Valley".into(),
                file: "friend-0123456789abcdef0123456789abcdef.yaml".into(),
                needs_rom: true,
            }]),
            website: true,
            link: Some("https://archipelago.gg/room/abc".into()),
            ..record("a", 1, None)
        };
        save(&path, std::slice::from_ref(&friended)).unwrap();
        assert_eq!(load(&path), vec![friended]);
        fs::write(
            &path,
            r#"[{"id":"a","game":"G","start":{"kind":"rom"},"name":"N","createdMs":1}]"#,
        )
        .unwrap();
        let old = &load(&path)[0];
        assert_eq!(
            (old.friends.is_none(), old.website, old.link.is_none()),
            (true, false, true)
        );
    }

    // friends:
    #[test]
    fn collecting_is_true_only_until_the_players_are_fixed() {
        let friends = Some(vec![]);
        let shuffled = GameRecord {
            friends: friends.clone(),
            zip: Some(PathBuf::from("/g/AP_1.zip")),
            ..record("a", 1, None)
        };
        assert!(!shuffled.collecting());
        assert!(
            GameRecord {
                zip: None,
                friends: friends.clone(),
                ..record("a", 1, None)
            }
            .collecting()
        );
        let website = |link: Option<&str>| GameRecord {
            friends: friends.clone(),
            zip: Some(PathBuf::from("/g/AP_1.zip")),
            website: true,
            link: link.map(str::to_string),
            ..record("a", 1, None)
        };
        assert!(website(None).collecting());
        assert!(!website(Some("https://archipelago.gg/room/abc")).collecting());
        assert!(
            !GameRecord {
                zip: None,
                ..record("a", 1, None)
            }
            .collecting()
        );
    }

    // friends:
    #[test]
    fn a_friend_copy_kept_under_a_new_name_leaves_the_source_alone() {
        let dir = temp_dir("games-friend-copy");
        let folder = dir.join("games").join("1");
        let source = dir.join("Mara.yaml");
        fs::write(&source, "name: Mara").unwrap();
        let temp = friend_copy(&source, &folder).unwrap();
        let file = friend_keep(&temp, &folder).unwrap();
        assert!(file.starts_with("friend-") && file.ends_with(".yaml"));
        assert_eq!(fs::read(folder.join(&file)).unwrap(), b"name: Mara");
        assert_eq!(fs::read(&source).unwrap(), b"name: Mara");
        let names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [file]);
    }

    // friends:
    #[test]
    fn a_friend_copy_of_a_missing_file_fails_and_leaves_nothing() {
        let dir = temp_dir("games-friend-missing");
        let folder = dir.join("games").join("1");
        assert!(friend_copy(&dir.join("nowhere.yaml"), &folder).is_err());
        let left = fs::read_dir(&folder).unwrap().flatten().count();
        assert_eq!(left, 0);
    }

    // friends:
    #[test]
    fn friend_file_accepts_only_a_kept_name_as_a_plain_file() {
        let dir = temp_dir("games-friend-file");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let source = dir.join("Mara.yaml");
        fs::write(&source, "name: Mara").unwrap();
        let temp = friend_copy(&source, &folder).unwrap();
        let file = friend_keep(&temp, &folder).unwrap();
        assert_eq!(friend_file(&folder, &file), Some(folder.join(&file)));
        for bad in [
            "../x.yaml",
            "friend-abc.yaml",
            "player.yaml",
            "/etc/passwd.yaml",
        ] {
            assert_eq!(friend_file(&folder, bad), None, "{bad}");
        }
        assert_eq!(
            friend_file(&folder, &dir.join("Mara.yaml").to_string_lossy()),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn friend_file_refuses_a_link_with_a_valid_name() {
        let dir = temp_dir("games-friend-link");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let outside = dir.join("outside.yaml");
        fs::write(&outside, "x").unwrap();
        let name = "friend-0123456789abcdef0123456789abcdef.yaml";
        std::os::unix::fs::symlink(&outside, folder.join(name)).unwrap();
        assert_eq!(friend_file(&folder, name), None);
    }

    // friends:
    #[test]
    fn extract_patch_picks_the_patch_for_the_player_name() {
        let dir = temp_dir("games-patch-by-name");
        let zip = dir.join("AP_4711.zip");
        fs::write(
            &zip,
            zip_with_entries(&[
                ("AP_4711_P1_Bridge.apemerald", b"one"),
                ("AP_4711_P2_Mara_Lee.apemerald", b"two"),
            ]),
        )
        .unwrap();
        let folder = dir.join("games").join("4711");
        let mara = extract_patch(&zip, &folder, "Mara Lee").unwrap();
        assert_eq!(fs::read(&mara).unwrap(), b"two");
        let bridge = extract_patch(&zip, &dir.join("other"), "Bridge").unwrap();
        assert_eq!(fs::read(&bridge).unwrap(), b"one");
        assert_eq!(
            extract_patch(&zip, &dir.join("none"), "Sam"),
            Err(NO_PATCH.to_string())
        );
    }

    // friends: review fixes.
    #[test]
    fn names_that_give_the_same_file_name_are_told_apart_by_file_safe() {
        assert_eq!(file_safe("Bob?"), file_safe("Bob"));
        assert_eq!(file_safe("A B"), file_safe("A_B"));
        assert_ne!(file_safe("Bob"), file_safe("Rob"));
    }

    #[test]
    fn extract_patch_refuses_to_guess_between_two_matching_files() {
        let dir = temp_dir("games-patch-ambiguous");
        let zip = dir.join("AP_1.zip");
        let bytes = zip_with_entries(&[
            ("AP_1_P1_Bob.apemerald", b"friend"),
            ("AP_1_P2_Bob.apemerald", b"mine"),
        ]);
        fs::write(&zip, bytes).unwrap();
        let folder = dir.join("g");
        assert_eq!(
            extract_patch(&zip, &folder, "Bob"),
            Err(SAME_NAMES.to_string())
        );
        assert_eq!(
            extract_patch_for(&zip, &folder, "Bob?"),
            Err(SAME_NAMES.to_string())
        );
        assert!(!folder.exists());
    }

    #[test]
    fn extract_patch_for_gives_a_friends_file_or_none() {
        let dir = temp_dir("games-patch-friend");
        let zip = dir.join("AP_1.zip");
        let bytes = zip_with_entries(&[
            ("AP_1_P1_Ash.apemerald", b"mine"),
            ("AP_1_P2_Mara_Lee.aplttp", b"hers"),
        ]);
        fs::write(&zip, bytes).unwrap();
        let folder = dir.join("g");
        let hers = extract_patch_for(&zip, &folder, "Mara Lee")
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&hers).unwrap(), b"hers");
        assert_eq!(extract_patch_for(&zip, &folder, "Sam").unwrap(), None);
        let names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["AP_1_P2_Mara_Lee.aplttp"],
            "no temporary file is left"
        );
    }

    #[cfg(unix)]
    #[test]
    fn extract_patch_never_writes_through_a_link() {
        let dir = temp_dir("games-patch-link");
        let zip = dir.join("AP_1.zip");
        fs::write(
            &zip,
            zip_with_entries(&[("AP_1_P1_Ash.apemerald", b"patch")]),
        )
        .unwrap();
        let folder = dir.join("g");
        fs::create_dir_all(&folder).unwrap();
        let outside = dir.join("outside.txt");
        fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("AP_1_P1_Ash.apemerald")).unwrap();
        let patch = extract_patch(&zip, &folder, "Ash").unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        assert!(fs::symlink_metadata(&patch).unwrap().file_type().is_file());
        assert_eq!(fs::read(&patch).unwrap(), b"patch");
    }

    #[test]
    fn remove_own_deletes_only_inside_the_folder() {
        let dir = temp_dir("games-remove-own");
        let folder = dir.join("games").join("1");
        fs::create_dir_all(&folder).unwrap();
        let inside = folder.join("AP_1.zip");
        let outside = dir.join("AP_2.zip");
        fs::write(&inside, "z").unwrap();
        fs::write(&outside, "z").unwrap();
        remove_own(&folder, &outside);
        remove_own(&folder, &folder.join("..").join("..").join("AP_2.zip"));
        assert!(outside.exists());
        remove_own(&folder, &inside);
        assert!(!inside.exists());
    }
}
