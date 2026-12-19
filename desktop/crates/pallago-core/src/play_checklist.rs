//! The checklist a player works through before a patch file's game can start (the former Swift
//! `PlayChecklist`): what the game needs, and whether each piece is in place.

use crate::api::{ChecklistItem, ChecklistRow};
use crate::game_files::{self, MadeFrom};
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
    // rom-onboarding: every base ROM MD5 the patch accepts; base_checksum is the first.
    #[serde(default)]
    pub base_checksums: Vec<String>,
    #[serde(default)]
    pub result_file_ending: String,
}

/// How Archipelago's client for a game reaches the emulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    /// The shared BizHawk client, through pallago's bridge.
    Bridge,
    /// SNI, the Super Nintendo interface program.
    Sni,
    /// The game's own client program.
    Own,
}

/// A game Pallago can start: which RetroArch core runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayGame {
    /// The core's file name in RetroArch's cores folder.
    pub core_file: String,
    /// What the player sees, like "mGBA".
    pub core_name: String,
    /// The console, as the player says it, like "Game Boy Advance".
    pub console: String,
    /// The core's name in RetroArch's own core downloader, for the manual fix.
    pub downloader: String,
    /// How the game's Archipelago client reaches the emulator.
    pub link: Link,
}

/// A ROM game pallago can start, from its file in `games/` (see `game_files.rs`).
pub fn supported_game(game: &str, os: Os) -> Option<PlayGame> {
    let file = game_files::find(game)?;
    let &(stem, core_name, downloader) = game_files::CORES.iter().find(|c| c.0 == file.core)?;
    Some(PlayGame {
        core_file: platform::core_file(os, stem),
        core_name: core_name.into(),
        console: file.console.clone(),
        downloader: downloader.into(),
        link: file.link,
    })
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
            format!("The part of RetroArch that plays {} games.", game.console)
        } else {
            "Installed".into()
        },
    });
    // finished-rom: a game finished on its website names that site, and the file to choose.
    let finished = game_files::find(&patch.game).and_then(|f| f.finished_rom.as_ref());
    let (done, detail) = match &setup.rom {
        RomCheck::None => (
            false,
            match finished {
                Some(f) if f.made_from == MadeFrom::Settings => format!(
                    "The {} file the website gave you with your settings file.",
                    f.rom.extension
                ),
                Some(_) => "On the website, choose your own ROM and this game's file, then Generate. Choose the ROM it gives you here.".to_string(),
                None => "Your own copy of the game. pallago asks once and remembers it.".to_string(),
            },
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
        title: match game_files::site_step(&patch.game) {
            Some(site) => format!("Your {} ROM from {}", patch.game, site.site_name),
            None => format!("Your {} ROM", patch.game),
        },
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
            base_checksums: vec!["605b89b67018abcea91e693a4dd25be3".into()],
            result_file_ending: ".gba".into(),
        }
    }

    fn rows(items: &[ChecklistItem]) -> Vec<ChecklistRow> {
        items.iter().map(|item| item.row).collect()
    }

    #[test]
    fn decodes_play_info() {
        let line = r#"{"game": "Pokemon Emerald", "player_name": "Bridge", "server": "", "base_checksum": "605b89b67018abcea91e693a4dd25be3", "base_checksums": ["605b89b67018abcea91e693a4dd25be3"], "result_file_ending": ".gba"}"#;
        assert_eq!(serde_json::from_str::<PatchInfo>(line).unwrap(), emerald());
    }

    // rom-onboarding: a patch that accepts two base ROMs decodes both, with the first as base_checksum.
    #[test]
    fn decodes_every_base_checksum() {
        let line = r#"{"game": "Castlevania - Circle of the Moon", "player_name": "Bridge", "server": "", "base_checksum": "50a1089600603a94e15ecf287f8d5a1f", "base_checksums": ["50a1089600603a94e15ecf287f8d5a1f", "87a1bd6577b6702f97a60fc55772ad74"], "result_file_ending": ".gba"}"#;
        let patch = serde_json::from_str::<PatchInfo>(line).unwrap();
        assert_eq!(patch.base_checksum, "50a1089600603a94e15ecf287f8d5a1f");
        assert_eq!(
            patch.base_checksums,
            [
                "50a1089600603a94e15ecf287f8d5a1f",
                "87a1bd6577b6702f97a60fc55772ad74"
            ]
        );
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
            game: "Super Mario Land 2".into(),
            player_name: "Kirby".into(),
            server: String::new(),
            base_checksum: String::new(),
            base_checksums: vec![],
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
            own_dir: None,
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
            own_dir: None,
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

    // rom-games: today's result for every ROM game on every OS, pinned before the table moved to games/.
    #[test]
    fn supported_game_results_are_pinned() {
        let names = [
            "Pokemon Emerald",
            "Castlevania - Circle of the Moon",
            "Mario & Luigi Superstar Saga",
            "Yu-Gi-Oh! 2006",
            "Pokemon Red and Blue",
            "Mega Man 2",
            "Mega Man 3",
            "Castlevania 64",
            "Links Awakening DX",
            "MegaMan Battle Network 3",
            "Gauntlet Legends",
            "A Link to the Past",
            "Super Metroid",
            "Super Mario World",
            "EarthBound",
            "Lufia II Ancient Cave",
            "SMZ3",
            "Kirby's Dream Land 3",
            "Yoshi's Island",
            "Ocarina of Time",
            "The Legend of Zelda",
            "",
        ];
        let mut got = String::new();
        for name in names {
            for os in [Os::MacOs, Os::Windows, Os::Linux] {
                got += &format!("{name} | {os:?} | {:?}\n", supported_game(name, os));
            }
        }
        assert_eq!(got, PINNED, "\n{got}");
    }

    #[test]
    fn supported_game_uses_the_platform_core() {
        assert_eq!(
            supported_game("Pokemon Emerald", Os::Windows)
                .unwrap()
                .core_file,
            "mgba_libretro.dll"
        );
        assert_eq!(
            supported_game("Kirby's Dream Land 3", Os::Linux)
                .unwrap()
                .core_file,
            "snes9x2010_libretro.so"
        );
    }

    #[test]
    fn every_listed_game_is_supported_with_its_core() {
        let cases = [
            ("Pokemon Emerald", "Game Boy Advance", "mgba_libretro"),
            (
                "Castlevania - Circle of the Moon",
                "Game Boy Advance",
                "mgba_libretro",
            ),
            (
                "Mario & Luigi Superstar Saga",
                "Game Boy Advance",
                "mgba_libretro",
            ),
            ("Yu-Gi-Oh! 2006", "Game Boy Advance", "mgba_libretro"),
            ("Pokemon Red and Blue", "Game Boy", "gambatte_libretro"),
        ];
        for (game, console, stem) in cases {
            for (os, ext) in [
                (Os::MacOs, "dylib"),
                (Os::Windows, "dll"),
                (Os::Linux, "so"),
            ] {
                let found = supported_game(game, os).unwrap_or_else(|| panic!("{game}"));
                assert_eq!(found.console, console, "{game}");
                assert_eq!(found.core_file, format!("{stem}.{ext}"), "{game}");
            }
        }
        let red = supported_game("Pokemon Red and Blue", Os::Windows).unwrap();
        assert_eq!(red.core_file, "gambatte_libretro.dll");
        assert_eq!(red.core_name, "Gambatte");
        assert_eq!(red.downloader, "Nintendo - Game Boy / Color (Gambatte)");
        assert_eq!(supported_game("Super Mario Land 2", Os::Linux), None);
    }

    // snes-sni: the SNES rows run through SNI on the bsnes-mercury core; the GBA and Game Boy rows
    // keep the bridge.
    #[test]
    fn snes_games_link_through_sni_on_bsnes_mercury() {
        for game in [
            "A Link to the Past",
            "Super Metroid",
            "Super Mario World",
            "EarthBound",
            "Lufia II Ancient Cave",
            "SMZ3",
        ] {
            for os in [Os::MacOs, Os::Windows, Os::Linux] {
                let found = supported_game(game, os).unwrap_or_else(|| panic!("{game}"));
                assert_eq!(found.link, Link::Sni, "{game}");
                assert_eq!(found.console, "Super Nintendo", "{game}");
                assert_eq!(
                    found.core_file,
                    platform::core_file(os, "bsnes_mercury_performance"),
                    "{game}"
                );
            }
        }
        assert_eq!(
            supported_game("Pokemon Emerald", Os::MacOs).unwrap().link,
            Link::Bridge
        );
    }

    // The SA-1 and Super FX games run SNI on snes9x2010: the bsnes cores crash RetroArch on their chips' memory.
    #[test]
    fn chip_games_link_through_sni_on_snes9x2010() {
        for game in ["Kirby's Dream Land 3", "Yoshi's Island"] {
            for os in [Os::MacOs, Os::Windows, Os::Linux] {
                let found = supported_game(game, os).unwrap_or_else(|| panic!("{game}"));
                assert_eq!(found.link, Link::Sni, "{game}");
                assert_eq!(found.core_file, platform::core_file(os, "snes9x2010"));
            }
        }
    }

    // own-clients:
    #[test]
    fn own_client_games_link_their_own_client() {
        for (game, stem) in [
            ("Links Awakening DX", "sameboy"),
            ("MegaMan Battle Network 3", "mgba"),
            ("Gauntlet Legends", "mupen64plus_next"),
            ("Zillion", "genesis_plus_gx"),
            ("Secret of Evermore", "bsnes_mercury_performance"),
            ("Ocarina of Time", "mupen64plus_next"),
            ("The Legend of Zelda", "fceumm"),
        ] {
            for os in [Os::MacOs, Os::Windows, Os::Linux] {
                let found = supported_game(game, os).unwrap_or_else(|| panic!("{game}"));
                assert_eq!(found.link, Link::Own, "{game}");
                assert_eq!(found.core_file, platform::core_file(os, stem), "{game}");
            }
        }
        let emerald = supported_game("Pokemon Emerald", Os::MacOs).unwrap();
        assert_eq!(emerald.link, Link::Bridge);
    }

    #[test]
    fn game_boy_core_row_names_the_console() {
        let patch = PatchInfo {
            game: "Pokemon Red and Blue".into(),
            player_name: "Red".into(),
            server: "archipelago.gg:38281".into(),
            base_checksum: String::new(),
            base_checksums: vec![],
            result_file_ending: String::new(),
        };
        let items = play_checklist(&patch, &PlaySetup::default(), Os::MacOs);
        let core = items.iter().find(|i| i.row == ChecklistRow::Core).unwrap();
        assert_eq!(
            core.detail,
            "The part of RetroArch that plays Game Boy games."
        );
    }

    // bridge-consoles: NES and N64 rows name their cores, and each core has an info file.
    #[test]
    fn nes_and_n64_games_use_their_cores() {
        let mega2 = supported_game("Mega Man 2", Os::MacOs).unwrap();
        assert_eq!(mega2.core_file, "fceumm_libretro.dylib");
        assert_eq!(mega2.core_name, "FCEUmm");
        assert_eq!(mega2.console, "NES");
        assert_eq!(mega2.downloader, "Nintendo - NES / Famicom (FCEUmm)");
        assert_eq!(
            supported_game("Mega Man 3", Os::Linux).unwrap().core_file,
            "fceumm_libretro.so"
        );
        let castlevania = supported_game("Castlevania 64", Os::Windows).unwrap();
        assert_eq!(castlevania.core_file, "mupen64plus_next_libretro.dll");
        assert_eq!(castlevania.console, "Nintendo 64");
        assert_eq!(castlevania.core_name, "Mupen64Plus-Next");
        assert_eq!(
            platform::core_info_file("mupen64plus_next_libretro.dylib"),
            "mupen64plus_next_libretro.info"
        );
    }

    const PINNED: &str = r#"Pokemon Emerald | MacOs | Some(PlayGame { core_file: "mgba_libretro.dylib", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Pokemon Emerald | Windows | Some(PlayGame { core_file: "mgba_libretro.dll", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Pokemon Emerald | Linux | Some(PlayGame { core_file: "mgba_libretro.so", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Castlevania - Circle of the Moon | MacOs | Some(PlayGame { core_file: "mgba_libretro.dylib", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Castlevania - Circle of the Moon | Windows | Some(PlayGame { core_file: "mgba_libretro.dll", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Castlevania - Circle of the Moon | Linux | Some(PlayGame { core_file: "mgba_libretro.so", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Mario & Luigi Superstar Saga | MacOs | Some(PlayGame { core_file: "mgba_libretro.dylib", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Mario & Luigi Superstar Saga | Windows | Some(PlayGame { core_file: "mgba_libretro.dll", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Mario & Luigi Superstar Saga | Linux | Some(PlayGame { core_file: "mgba_libretro.so", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Yu-Gi-Oh! 2006 | MacOs | Some(PlayGame { core_file: "mgba_libretro.dylib", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Yu-Gi-Oh! 2006 | Windows | Some(PlayGame { core_file: "mgba_libretro.dll", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Yu-Gi-Oh! 2006 | Linux | Some(PlayGame { core_file: "mgba_libretro.so", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Bridge })
Pokemon Red and Blue | MacOs | Some(PlayGame { core_file: "gambatte_libretro.dylib", core_name: "Gambatte", console: "Game Boy", downloader: "Nintendo - Game Boy / Color (Gambatte)", link: Bridge })
Pokemon Red and Blue | Windows | Some(PlayGame { core_file: "gambatte_libretro.dll", core_name: "Gambatte", console: "Game Boy", downloader: "Nintendo - Game Boy / Color (Gambatte)", link: Bridge })
Pokemon Red and Blue | Linux | Some(PlayGame { core_file: "gambatte_libretro.so", core_name: "Gambatte", console: "Game Boy", downloader: "Nintendo - Game Boy / Color (Gambatte)", link: Bridge })
Mega Man 2 | MacOs | Some(PlayGame { core_file: "fceumm_libretro.dylib", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Mega Man 2 | Windows | Some(PlayGame { core_file: "fceumm_libretro.dll", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Mega Man 2 | Linux | Some(PlayGame { core_file: "fceumm_libretro.so", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Mega Man 3 | MacOs | Some(PlayGame { core_file: "fceumm_libretro.dylib", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Mega Man 3 | Windows | Some(PlayGame { core_file: "fceumm_libretro.dll", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Mega Man 3 | Linux | Some(PlayGame { core_file: "fceumm_libretro.so", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Bridge })
Castlevania 64 | MacOs | Some(PlayGame { core_file: "mupen64plus_next_libretro.dylib", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Bridge })
Castlevania 64 | Windows | Some(PlayGame { core_file: "mupen64plus_next_libretro.dll", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Bridge })
Castlevania 64 | Linux | Some(PlayGame { core_file: "mupen64plus_next_libretro.so", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Bridge })
Links Awakening DX | MacOs | Some(PlayGame { core_file: "sameboy_libretro.dylib", core_name: "SameBoy", console: "Game Boy Color", downloader: "Nintendo - Game Boy / Color (SameBoy)", link: Own })
Links Awakening DX | Windows | Some(PlayGame { core_file: "sameboy_libretro.dll", core_name: "SameBoy", console: "Game Boy Color", downloader: "Nintendo - Game Boy / Color (SameBoy)", link: Own })
Links Awakening DX | Linux | Some(PlayGame { core_file: "sameboy_libretro.so", core_name: "SameBoy", console: "Game Boy Color", downloader: "Nintendo - Game Boy / Color (SameBoy)", link: Own })
MegaMan Battle Network 3 | MacOs | Some(PlayGame { core_file: "mgba_libretro.dylib", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Own })
MegaMan Battle Network 3 | Windows | Some(PlayGame { core_file: "mgba_libretro.dll", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Own })
MegaMan Battle Network 3 | Linux | Some(PlayGame { core_file: "mgba_libretro.so", core_name: "mGBA", console: "Game Boy Advance", downloader: "Nintendo - Game Boy Advance (mGBA)", link: Own })
Gauntlet Legends | MacOs | Some(PlayGame { core_file: "mupen64plus_next_libretro.dylib", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
Gauntlet Legends | Windows | Some(PlayGame { core_file: "mupen64plus_next_libretro.dll", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
Gauntlet Legends | Linux | Some(PlayGame { core_file: "mupen64plus_next_libretro.so", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
A Link to the Past | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
A Link to the Past | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
A Link to the Past | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Metroid | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Metroid | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Metroid | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Mario World | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Mario World | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Super Mario World | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
EarthBound | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
EarthBound | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
EarthBound | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Lufia II Ancient Cave | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Lufia II Ancient Cave | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Lufia II Ancient Cave | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
SMZ3 | MacOs | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dylib", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
SMZ3 | Windows | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.dll", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
SMZ3 | Linux | Some(PlayGame { core_file: "bsnes_mercury_performance_libretro.so", core_name: "bsnes-mercury", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (bsnes-mercury Performance)", link: Sni })
Kirby's Dream Land 3 | MacOs | Some(PlayGame { core_file: "snes9x2010_libretro.dylib", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Kirby's Dream Land 3 | Windows | Some(PlayGame { core_file: "snes9x2010_libretro.dll", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Kirby's Dream Land 3 | Linux | Some(PlayGame { core_file: "snes9x2010_libretro.so", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Yoshi's Island | MacOs | Some(PlayGame { core_file: "snes9x2010_libretro.dylib", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Yoshi's Island | Windows | Some(PlayGame { core_file: "snes9x2010_libretro.dll", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Yoshi's Island | Linux | Some(PlayGame { core_file: "snes9x2010_libretro.so", core_name: "Snes9x 2010", console: "Super Nintendo", downloader: "Nintendo - SNES / SFC (Snes9x 2010)", link: Sni })
Ocarina of Time | MacOs | Some(PlayGame { core_file: "mupen64plus_next_libretro.dylib", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
Ocarina of Time | Windows | Some(PlayGame { core_file: "mupen64plus_next_libretro.dll", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
Ocarina of Time | Linux | Some(PlayGame { core_file: "mupen64plus_next_libretro.so", core_name: "Mupen64Plus-Next", console: "Nintendo 64", downloader: "Nintendo - Nintendo 64 (Mupen64Plus-Next)", link: Own })
The Legend of Zelda | MacOs | Some(PlayGame { core_file: "fceumm_libretro.dylib", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Own })
The Legend of Zelda | Windows | Some(PlayGame { core_file: "fceumm_libretro.dll", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Own })
The Legend of Zelda | Linux | Some(PlayGame { core_file: "fceumm_libretro.so", core_name: "FCEUmm", console: "NES", downloader: "Nintendo - NES / Famicom (FCEUmm)", link: Own })
 | MacOs | None
 | Windows | None
 | Linux | None
"#;

    // finished-rom: a game finished on its website names the site and the file to choose.
    #[test]
    fn finished_rom_row_names_the_site() {
        let mut patch = PatchInfo {
            game: "Final Fantasy".into(),
            player_name: "Bridge".into(),
            server: "archipelago.gg:38281".into(),
            base_checksum: String::new(),
            base_checksums: vec![],
            result_file_ending: ".nes".into(),
        };
        let rom_row = |patch: &PatchInfo| {
            play_checklist(patch, &PlaySetup::default(), Os::MacOs)
                .pop()
                .unwrap()
        };
        let item = rom_row(&patch);
        assert_eq!(
            item.title,
            "Your Final Fantasy ROM from finalfantasyrandomizer.com"
        );
        assert_eq!(
            item.detail,
            "The .nes file the website gave you with your settings file."
        );
        patch.game = "Final Fantasy Mystic Quest".into();
        let item = rom_row(&patch);
        assert_eq!(
            item.title,
            "Your Final Fantasy Mystic Quest ROM from ap.ffmqrando.net"
        );
        assert_eq!(
            item.detail,
            "On the website, choose your own ROM and this game's file, then Generate. Choose the ROM it gives you here."
        );
    }
}
