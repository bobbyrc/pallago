//! Versions before the lowercase rename kept settings in "Pallago"; this moves that folder to "pallago" once. Losing or hiding a user's settings is the one unacceptable outcome, so every doubt keeps the old folder.

use serde_json::{Map, Value};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folder to use, given the old and new folder, which share a parent and differ only in name.
pub fn adopt_legacy(old: &Path, new: &Path) -> PathBuf {
    adopt_with(old, new, |a, b| fs::rename(a, b))
}

fn adopt_with(old: &Path, new: &Path, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> PathBuf {
    // Exact names, not `exists()`: on a case-insensitive file system "Pallago" and "pallago" are
    // both found by `exists()` even when only one is really there.
    let Some(names) = old.parent().and_then(names_in) else {
        return fallback(old, new);
    };
    let listed = |name: Option<&OsStr>| names.iter().any(|n| Some(n.as_os_str()) == name);
    let has_old = listed(old.file_name());
    let has_new = listed(new.file_name());
    if !has_old || !old.is_dir() {
        return new.to_path_buf();
    }
    if has_new {
        // Two folders on a case-sensitive file system: pick one, touch neither.
        let (chosen, other) = if settings_time(old) > settings_time(new) {
            (old, new)
        } else {
            (new, old)
        };
        log(
            chosen,
            &format!(
                "both {} and {} exist; using {}, which has the newer settings.json, and leaving {} untouched",
                old.display(),
                new.display(),
                chosen.display(),
                other.display()
            ),
        );
        return chosen.to_path_buf();
    }
    match rename(old, new) {
        Err(e) => {
            // Another launch may have moved the folder between our check and our rename.
            // Exact names again: `is_dir()` cannot tell "Pallago" from "pallago" on case-insensitive disks.
            let moved_elsewhere = old.parent().and_then(names_in).is_some_and(|names| {
                let listed =
                    |name: Option<&OsStr>| names.iter().any(|n| Some(n.as_os_str()) == name);
                !listed(old.file_name()) && listed(new.file_name())
            });
            if moved_elsewhere {
                log(
                    new,
                    &format!(
                        "{} was already moved to {}; using {}",
                        old.display(),
                        new.display(),
                        new.display()
                    ),
                );
                return new.to_path_buf();
            }
            log(
                old,
                &format!(
                    "couldn't rename {} to {} ({e}); keeping {}",
                    old.display(),
                    new.display(),
                    old.display()
                ),
            );
            old.to_path_buf()
        }
        Ok(()) => {
            if !rewrite_settings(&new.join("settings.json"), old, new) {
                // Old paths would be left in settings.json, so put the folder back.
                return match rename(new, old) {
                    Ok(()) => {
                        log(
                            old,
                            &format!(
                                "couldn't update settings.json after moving; moved {} back to {}",
                                new.display(),
                                old.display()
                            ),
                        );
                        old.to_path_buf()
                    }
                    Err(e) => {
                        log(
                            new,
                            &format!(
                                "couldn't update settings.json or move {} back ({e})",
                                new.display()
                            ),
                        );
                        new.to_path_buf()
                    }
                };
            }
            log(
                new,
                &format!("moved {} to {}", old.display(), new.display()),
            );
            new.to_path_buf()
        }
    }
}

/// When the parent folder cannot be listed: use the folder with the newer settings.json, never a
/// missing one.
fn fallback(old: &Path, new: &Path) -> PathBuf {
    if !old.is_dir() {
        return new.to_path_buf();
    }
    if new.is_dir() && settings_time(old) <= settings_time(new) {
        return new.to_path_buf();
    }
    old.to_path_buf()
}

/// The exact file names in `parent`, or None when it cannot be listed.
fn names_in(parent: &Path) -> Option<Vec<OsString>> {
    fs::read_dir(parent)
        .ok()?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<Vec<_>>>()
        .ok()
}

fn settings_time(dir: &Path) -> Option<SystemTime> {
    fs::metadata(dir.join("settings.json"))
        .and_then(|m| m.modified())
        .ok()
}

/// settings.json stores absolute paths into the data folder, so point them at the new folder.
/// Returns false only when the rewrite could not be saved, so the caller can undo the move.
fn rewrite_settings(file: &Path, old: &Path, new: &Path) -> bool {
    let Ok(bytes) = fs::read(file) else {
        return true;
    };
    let mut value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(e) => {
            log(
                new,
                &format!(
                    "left {} as it was: it isn't valid JSON ({e})",
                    file.display()
                ),
            );
            return true;
        }
    };
    if !rewrite_value(&mut value, old, new) {
        return true;
    }
    match write_atomic(file, &value) {
        Ok(()) => true,
        Err(e) => {
            log(
                new,
                &format!("couldn't update the paths in {} ({e})", file.display()),
            );
            false
        }
    }
}

/// Rewrites every string and object key under `value`; true when anything changed.
fn rewrite_value(value: &mut Value, old: &Path, new: &Path) -> bool {
    match value {
        Value::String(s) => match moved(s, old, new) {
            Some(replacement) => {
                *s = replacement;
                true
            }
            None => false,
        },
        Value::Array(items) => items.iter_mut().fold(false, |changed, item| {
            rewrite_value(item, old, new) | changed
        }),
        Value::Object(map) => {
            let mut changed = false;
            let mut rebuilt = Map::new();
            for (key, mut item) in std::mem::replace(map, Map::new()) {
                changed |= rewrite_value(&mut item, old, new);
                let key = match moved(&key, old, new) {
                    Some(replacement) => {
                        changed = true;
                        replacement
                    }
                    None => key,
                };
                rebuilt.insert(key, item);
            }
            *map = rebuilt;
            changed
        }
        _ => false,
    }
}

/// Writes to a temp file, syncs it, then renames it over `file`, so a failure never leaves a
/// half-written settings file.
fn write_atomic(file: &Path, value: &Value) -> io::Result<()> {
    let mut temp = file.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let result = (|| {
        let mut out = fs::File::create(&temp)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        fs::rename(&temp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// `s` with the `old` folder replaced by `new`, when `s` is `old` or a path inside it.
fn moved(s: &str, old: &Path, new: &Path) -> Option<String> {
    let rest = Path::new(s).strip_prefix(old).ok()?;
    if rest.as_os_str().is_empty() {
        Some(new.to_string_lossy().into_owned())
    } else {
        Some(new.join(rest).to_string_lossy().into_owned())
    }
}

/// Prints the message and appends it to the folder's log. Logging is best effort.
fn log(folder: &Path, message: &str) {
    eprintln!("pallago: {message}");
    let dir = folder.join("logs");
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut file) = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join("data-folder.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use serde_json::json;
    use std::time::Duration;

    fn names(base: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(base)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Whether `base` tells "Probe" and "PROBE" apart.
    fn case_sensitive(base: &Path) -> bool {
        fs::write(base.join("probe"), b"").unwrap();
        let insensitive = base.join("PROBE").exists();
        fs::remove_file(base.join("probe")).unwrap();
        !insensitive
    }

    /// Makes `file` look an hour old.
    fn age(file: &Path) {
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
    }

    #[test]
    fn no_old_folder_uses_new() {
        let base = temp_dir("data-folder-no-old");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        assert_eq!(adopt_legacy(&old, &new), new);
        assert!(names(&base).is_empty());
    }

    #[test]
    fn only_new_is_left_alone() {
        let base = temp_dir("data-folder-only-new");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("settings.json"), "{}").unwrap();
        assert_eq!(adopt_legacy(&old, &new), new);
        assert_eq!(fs::read_to_string(new.join("settings.json")).unwrap(), "{}");
    }

    #[test]
    fn old_folder_is_renamed_with_its_contents() {
        let base = temp_dir("data-folder-renamed");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(old.join("roms")).unwrap();
        fs::write(old.join("settings.json"), r#"{"clientUuid":"u"}"#).unwrap();
        fs::write(old.join("roms").join("a.gba"), b"rom").unwrap();
        assert_eq!(adopt_legacy(&old, &new), new);
        assert_eq!(names(&base), ["pallago"]);
        assert_eq!(fs::read(new.join("roms").join("a.gba")).unwrap(), b"rom");
        let settings: Value =
            serde_json::from_slice(&fs::read(new.join("settings.json")).unwrap()).unwrap();
        assert_eq!(settings["clientUuid"], "u");
    }

    #[test]
    fn settings_paths_follow_the_folder() {
        let base = temp_dir("data-folder-paths");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        let old_rom = old
            .join("roms")
            .join("a.gba")
            .to_string_lossy()
            .into_owned();
        let new_rom = new
            .join("roms")
            .join("a.gba")
            .to_string_lossy()
            .into_owned();
        let sibling = base
            .join("Pallago2")
            .join("x")
            .to_string_lossy()
            .into_owned();
        let settings = json!({
            "roms": {"k": old_rom.clone()},
            "romCopies": {old_rom.clone(): {"file": "/elsewhere/x.zip"}},
            "romFolders": ["/elsewhere", sibling.clone()],
        });
        fs::write(old.join("settings.json"), settings.to_string()).unwrap();

        adopt_legacy(&old, &new);

        let moved: Value =
            serde_json::from_slice(&fs::read(new.join("settings.json")).unwrap()).unwrap();
        assert_eq!(moved["roms"]["k"], new_rom);
        assert_eq!(moved["romCopies"][&new_rom]["file"], "/elsewhere/x.zip");
        assert!(moved["romCopies"].get(&old_rom).is_none());
        assert_eq!(moved["romFolders"], json!(["/elsewhere", sibling]));
    }

    #[test]
    fn unreadable_settings_are_moved_but_not_rewritten() {
        let base = temp_dir("data-folder-bad-json");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("settings.json"), b"not json {").unwrap();
        assert_eq!(adopt_legacy(&old, &new), new);
        assert_eq!(fs::read(new.join("settings.json")).unwrap(), b"not json {");
    }

    #[test]
    fn failed_rename_keeps_the_old_folder() {
        let base = temp_dir("data-folder-failed-rename");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("settings.json"), "{}").unwrap();
        let chosen = adopt_with(&old, &new, |_, _| Err(io::Error::other("busy")));
        assert_eq!(chosen, old);
        assert_eq!(fs::read_to_string(old.join("settings.json")).unwrap(), "{}");
        assert_eq!(names(&base), ["Pallago"]);
    }

    #[test]
    fn both_folders_newer_old_wins() {
        let base = temp_dir("data-folder-both-old-wins");
        if !case_sensitive(&base) {
            eprintln!("skipped: case-insensitive file system");
            return;
        }
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        age(&new.join("settings.json"));
        assert_eq!(adopt_legacy(&old, &new), old);
        assert_eq!(
            fs::read_to_string(old.join("settings.json")).unwrap(),
            "old"
        );
        assert_eq!(
            fs::read_to_string(new.join("settings.json")).unwrap(),
            "new"
        );
        assert_eq!(names(&base), ["Pallago", "pallago"]);
    }

    #[test]
    fn both_folders_newer_new_wins() {
        let base = temp_dir("data-folder-both-new-wins");
        if !case_sensitive(&base) {
            eprintln!("skipped: case-insensitive file system");
            return;
        }
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        age(&old.join("settings.json"));
        assert_eq!(adopt_legacy(&old, &new), new);
        assert_eq!(
            fs::read_to_string(old.join("settings.json")).unwrap(),
            "old"
        );
        assert_eq!(
            fs::read_to_string(new.join("settings.json")).unwrap(),
            "new"
        );
        assert_eq!(names(&base), ["Pallago", "pallago"]);
    }

    #[test]
    fn both_folders_missing_settings_counts_as_oldest() {
        let base = temp_dir("data-folder-both-missing-a");
        if !case_sensitive(&base) {
            eprintln!("skipped: case-insensitive file system");
            return;
        }
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        assert_eq!(adopt_legacy(&old, &new), old);

        let base = temp_dir("data-folder-both-missing-b");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        assert_eq!(adopt_legacy(&old, &new), new);
    }

    #[test]
    fn moved_matches_whole_components() {
        let (old, new) = (PathBuf::from("/a/Pallago"), PathBuf::from("/a/pallago"));
        let inside = old.join("x").to_string_lossy().into_owned();
        assert_eq!(
            moved(&inside, &old, &new),
            Some(new.join("x").to_string_lossy().into_owned())
        );
        let sibling = PathBuf::from("/a/Pallago2")
            .join("x")
            .to_string_lossy()
            .into_owned();
        assert_eq!(moved(&sibling, &old, &new), None);
        let exact = old.to_string_lossy().into_owned();
        assert_eq!(
            moved(&exact, &old, &new),
            Some(new.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn rename_lost_to_another_launch_uses_new() {
        let base = temp_dir("data-folder-rename-lost");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("settings.json"), "{}").unwrap();
        let chosen = adopt_with(&old, &new, |a, b| {
            fs::rename(a, b)?;
            Err(io::Error::other("raced"))
        });
        assert_eq!(chosen, new);
        assert!(new.join("settings.json").exists());
    }

    #[test]
    fn fallback_prefers_newer_settings() {
        let base = temp_dir("data-folder-fallback-new-older");
        if !case_sensitive(&base) {
            eprintln!("skipped: case-insensitive file system");
            return;
        }
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        age(&new.join("settings.json"));
        assert_eq!(fallback(&old, &new), old);

        let base = temp_dir("data-folder-fallback-old-older");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("settings.json"), "old").unwrap();
        fs::write(new.join("settings.json"), "new").unwrap();
        age(&old.join("settings.json"));
        assert_eq!(fallback(&old, &new), new);
    }

    #[test]
    fn fallback_with_one_folder_or_none() {
        let base = temp_dir("data-folder-fallback-only-old");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        if case_sensitive(&base) {
            assert_eq!(fallback(&old, &new), old);
        } else {
            eprintln!("skipped: case-insensitive file system");
        }

        let base = temp_dir("data-folder-fallback-none");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        assert_eq!(fallback(&old, &new), new);
    }

    #[test]
    fn failed_settings_rewrite_moves_the_folder_back() {
        let base = temp_dir("data-folder-rewrite-fails");
        let (old, new) = (base.join("Pallago"), base.join("pallago"));
        fs::create_dir_all(&old).unwrap();
        let rom = old
            .join("roms")
            .join("a.gba")
            .to_string_lossy()
            .into_owned();
        let settings = json!({"roms": {"k": rom}}).to_string();
        fs::write(old.join("settings.json"), &settings).unwrap();
        // A directory where the temp file goes makes write_atomic fail on every OS.
        fs::create_dir(old.join("settings.json.tmp")).unwrap();

        assert_eq!(adopt_with(&old, &new, |a, b| fs::rename(a, b)), old);
        assert_eq!(names(&base), ["Pallago"]);
        assert_eq!(
            fs::read_to_string(old.join("settings.json")).unwrap(),
            settings
        );
    }
}
