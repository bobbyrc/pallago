//! The checklist a player works through before a patch file's game can start (the former Swift
//! `PlayChecklist`): what the game needs, and whether each piece is in place.

use crate::api::{ChecklistItem, ChecklistRow};
use crate::platform;
use crate::seams::Os;
use serde::Deserialize;
use std::path::PathBuf;

/// What a patch file says about itself, as `helper/play.py info` reports it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PatchInfo {
    pub game: String,
    pub player_name: String,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub base_checksum: String,
    #[serde(default)]
    pub result_file_ending: String,
}

/// A game Pallago can start: which RetroArch core runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayGame {
    /// The core's file name in RetroArch's cores folder.
    pub core_file: String,
    /// What the player sees.
    pub core_name: String,
}

/// shortcut: Emerald only; other games need the bridge's memory map for their console first.
pub fn supported_game(game: &str, os: Os) -> Option<PlayGame> {
    match game {
        "Pokemon Emerald" => Some(PlayGame {
            core_file: platform::core_file(os),
            core_name: "mGBA".into(),
        }),
        _ => None,
    }
}

/// The ROM the player chose, as far as it has been checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RomCheck {
    #[default]
    None,
    Checking,
    Ok(PathBuf),
    Wrong(String),
}

/// What the checklist knows so far. The screens fill it in; `play_checklist` turns it into rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaySetup {
    pub retroarch: Option<PathBuf>,
    pub core: Option<PathBuf>,
    pub rom: RomCheck,
    /// Only asked for when the patch file names no server.
    pub room_address: String,
    /// The room's password, "" for none. Kept in memory only, never saved.
    pub password: String,
}

/// Only what this game needs, in the order the player fixes them.
pub fn play_checklist(patch: &PatchInfo, setup: &PlaySetup, os: Os) -> Vec<ChecklistItem> {
    let Some(game) = supported_game(&patch.game, os) else {
        return vec![ChecklistItem {
            row: ChecklistRow::Unsupported,
            done: false,
            title: format!("pallago can't start {} yet", patch.game),
            detail: "You can still join the room to follow your checks.".into(),
        }];
    };
    let mut items = Vec::new();
    if patch.server.is_empty() {
        items.push(ChecklistItem {
            row: ChecklistRow::RoomAddress,
            done: !setup.room_address.trim().is_empty(),
            title: "Room address".into(),
            detail: "Your host can tell you this, for example archipelago.gg:38281.".into(),
        });
    }
    items.push(ChecklistItem {
        row: ChecklistRow::RetroArch,
        done: setup.retroarch.is_some(),
        title: "RetroArch".into(),
        detail: if setup.retroarch.is_none() {
            "The emulator that runs the game. It's free.".into()
        } else {
            "Found".into()
        },
    });
    items.push(ChecklistItem {
        row: ChecklistRow::Core,
        done: setup.core.is_some(),
        title: format!("{} for RetroArch", game.core_name),
        detail: if setup.core.is_none() {
            "The part of RetroArch that plays Game Boy Advance games.".into()
        } else {
            "Installed".into()
        },
    });
    let (done, detail) = match &setup.rom {
        RomCheck::None => (
            false,
            "Your own copy of the game. pallago asks once and remembers it.".to_string(),
        ),
        RomCheck::Checking => (false, "Checking…".to_string()),
        RomCheck::Ok(path) => (
            true,
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        RomCheck::Wrong(message) => (false, message.clone()),
    };
    items.push(ChecklistItem {
        row: ChecklistRow::Rom,
        done,
        title: format!("Your {} ROM", patch.game),
        detail,
    });
    items
}

/// Play is enabled only when there is at least one row and every row is done.
pub fn can_play(items: &[ChecklistItem]) -> bool {
    !items.is_empty() && items.iter().all(|item| item.done)
}

/// The room the game client and tracker join: the patch's own, else what the player typed.
pub fn play_address(patch: &PatchInfo, setup: &PlaySetup) -> String {
    if patch.server.is_empty() {
        setup.room_address.trim().to_string()
    } else {
        patch.server.clone()
    }
}

/// The helper's last output line says whether the step worked; if not, its error is the message.
pub fn play_script_error(lines: &[String]) -> Option<String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: Option<bool>,
        error: Option<String>,
    }
    const GENERIC: &str = "Something went wrong inside pallago.";
    let Some(last) = lines.last() else {
        return Some(GENERIC.into());
    };
    match serde_json::from_str::<Reply>(last) {
        Err(_) => Some(GENERIC.into()),
        Ok(reply) if reply.ok == Some(true) => None,
        Ok(reply) => Some(reply.error.unwrap_or_else(|| GENERIC.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::Arc;

    fn emerald() -> PatchInfo {
        PatchInfo {
            game: "Pokemon Emerald".into(),
            player_name: "Bridge".into(),
            server: String::new(),
            base_checksum: "605b89b67018abcea91e693a4dd25be3".into(),
            result_file_ending: ".gba".into(),
        }
    }

    fn rows(items: &[ChecklistItem]) -> Vec<ChecklistRow> {
        items.iter().map(|item| item.row).collect()
    }

    #[test]
    fn decodes_play_info() {
        let line = r#"{"game": "Pokemon Emerald", "player_name": "Bridge", "server": "", "base_checksum": "605b89b67018abcea91e693a4dd25be3", "result_file_ending": ".gba"}"#;
        assert_eq!(serde_json::from_str::<PatchInfo>(line).unwrap(), emerald());
    }

    #[test]
    fn missing_room_address_adds_a_row() {
        let mut setup = PlaySetup::default();
        assert_eq!(
            rows(&play_checklist(&emerald(), &setup, Os::MacOs)),
            [
                ChecklistRow::RoomAddress,
                ChecklistRow::RetroArch,
                ChecklistRow::Core,
                ChecklistRow::Rom
            ],
        );
        setup.room_address = "  127.0.0.1:38281 ".into();
        assert!(play_checklist(&emerald(), &setup, Os::MacOs)[0].done);
        assert_eq!(play_address(&emerald(), &setup), "127.0.0.1:38281");

        let mut hosted = emerald();
        hosted.server = "archipelago.gg:38281".into();
        assert_eq!(
            rows(&play_checklist(&hosted, &setup, Os::MacOs)),
            [
                ChecklistRow::RetroArch,
                ChecklistRow::Core,
                ChecklistRow::Rom
            ],
        );
        assert_eq!(play_address(&hosted, &setup), "archipelago.gg:38281");
    }

    #[test]
    fn play_enables_only_when_every_row_is_done() {
        let mut setup = PlaySetup {
            room_address: "127.0.0.1:38281".into(),
            retroarch: Some(PathBuf::from("/Applications/RetroArch.app")),
            core: Some(PathBuf::from("/cores/mgba_libretro.dylib")),
            rom: RomCheck::Checking,
            password: String::new(),
        };
        assert!(!can_play(&play_checklist(&emerald(), &setup, Os::MacOs)));
        setup.rom = RomCheck::Wrong("That ROM isn't the version Pokemon Emerald needs.".into());
        let items = play_checklist(&emerald(), &setup, Os::MacOs);
        assert!(!can_play(&items));
        assert_eq!(
            items.last().unwrap().detail,
            "That ROM isn't the version Pokemon Emerald needs."
        );
        setup.rom = RomCheck::Ok(PathBuf::from("/roms/Emerald.zip"));
        assert!(can_play(&play_checklist(&emerald(), &setup, Os::MacOs)));
        setup.core = None;
        assert!(!can_play(&play_checklist(&emerald(), &setup, Os::MacOs)));
    }

    #[test]
    fn unsupported_game_cannot_play() {
        let patch = PatchInfo {
            game: "A Link to the Past".into(),
            player_name: "Link".into(),
            server: String::new(),
            base_checksum: String::new(),
            result_file_ending: String::new(),
        };
        let items = play_checklist(&patch, &PlaySetup::default(), Os::MacOs);
        assert_eq!(rows(&items), [ChecklistRow::Unsupported]);
        assert!(!can_play(&items));
    }

    #[test]
    fn finds_retroarch_and_the_core() {
        let present: BTreeSet<PathBuf> = [
            "/Users/p/Applications/RetroArch.app/Contents/MacOS/RetroArch",
            "/Users/p/Library/Application Support/RetroArch/cores/mgba_libretro.dylib",
            "/Users/p/Library/Application Support/RetroArch/info/mgba_libretro.info",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let paths = platform::RetroArchPaths {
            os: Os::MacOs,
            home: PathBuf::from("/Users/p"),
            env: Default::default(),
            file_exists: Arc::new(move |p: &Path| present.contains(p)),
        };
        let found = paths.retroarch(None);
        assert_eq!(
            found.as_deref().and_then(Path::to_str),
            Some("/Users/p/Applications/RetroArch.app")
        );
        // A chosen app that's gone falls back to the usual places.
        assert_eq!(
            paths.retroarch(Some(Path::new("/Volumes/X/RetroArch.app"))),
            found
        );
        let game = supported_game("Pokemon Emerald", Os::MacOs).unwrap();
        assert_eq!(
            paths.core(&game, None).as_deref().and_then(Path::to_str),
            Some("/Users/p/Library/Application Support/RetroArch/cores/mgba_libretro.dylib"),
        );
        let nothing = platform::RetroArchPaths {
            os: Os::MacOs,
            home: PathBuf::from("/Users/p"),
            env: Default::default(),
            file_exists: Arc::new(|_: &Path| false),
        };
        assert_eq!(nothing.retroarch(None), None);
        assert!(
            platform::core_download_url(Os::MacOs, &game.core_file)
                .ends_with("mgba_libretro.dylib.zip")
        );
    }

    #[test]
    fn script_replies() {
        let lines = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        assert_eq!(
            play_script_error(&lines(&["log line", r#"{"ok": true}"#])),
            None
        );
        assert_eq!(
            play_script_error(&lines(&[r#"{"error": "That ROM isn't right."}"#])),
            Some("That ROM isn't right.".into()),
        );
        assert_eq!(
            play_script_error(&[]),
            Some("Something went wrong inside pallago.".into())
        );
    }

    #[test]
    fn supported_game_uses_the_platform_core() {
        assert_eq!(
            supported_game("Pokemon Emerald", Os::Windows)
                .unwrap()
                .core_file,
            "mgba_libretro.dll"
        );
        assert_eq!(supported_game("A Link to the Past", Os::Linux), None);
    }
}
