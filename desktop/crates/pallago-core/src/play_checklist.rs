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
    // rom-onboarding: every base ROM MD5 the patch accepts; base_checksum is the first.
    #[serde(default)]
    pub base_checksums: Vec<String>,
    #[serde(default)]
    pub result_file_ending: String,
}

/// How Archipelago's client for a game reaches the emulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Every ROM game pallago can start: (Archipelago game, console, core file stem, core name,
/// downloader name, link). The GBA rows are every world in the pinned Archipelago whose BizHawk client
/// has `system = "GBA"`. Game Boy uses Gambatte, not mGBA, because RetroArch's GET_STATUS reports
/// the core's system id, and the bridge maps memory by it. The sixth element is the Link: how that
/// game's Archipelago client reaches the emulator.
const GAMES: &[(&str, &str, &str, &str, &str, Link)] = &[
    (
        "Pokemon Emerald",
        "Game Boy Advance",
        "mgba",
        "mGBA",
        "Nintendo - Game Boy Advance (mGBA)",
        Link::Bridge,
    ),
    (
        "Castlevania - Circle of the Moon",
        "Game Boy Advance",
        "mgba",
        "mGBA",
        "Nintendo - Game Boy Advance (mGBA)",
        Link::Bridge,
    ),
    (
        "Mario & Luigi Superstar Saga",
        "Game Boy Advance",
        "mgba",
        "mGBA",
        "Nintendo - Game Boy Advance (mGBA)",
        Link::Bridge,
    ),
    (
        "Yu-Gi-Oh! 2006",
        "Game Boy Advance",
        "mgba",
        "mGBA",
        "Nintendo - Game Boy Advance (mGBA)",
        Link::Bridge,
    ),
    (
        "Pokemon Red and Blue",
        "Game Boy",
        "gambatte",
        "Gambatte",
        "Nintendo - Game Boy / Color (Gambatte)",
        Link::Bridge,
    ),
    // bridge-consoles: NES and N64 games through the BizHawk bridge.
    (
        "Mega Man 2",
        "NES",
        "fceumm",
        "FCEUmm",
        "Nintendo - NES / Famicom (FCEUmm)",
        Link::Bridge,
    ),
    (
        "Mega Man 3",
        "NES",
        "fceumm",
        "FCEUmm",
        "Nintendo - NES / Famicom (FCEUmm)",
        Link::Bridge,
    ),
    (
        "Castlevania 64",
        "Nintendo 64",
        "mupen64plus_next",
        "Mupen64Plus-Next",
        "Nintendo - Nintendo 64 (Mupen64Plus-Next)",
        Link::Bridge,
    ),
    // own-clients:
    (
        "Links Awakening DX",
        "Game Boy Color",
        "sameboy",
        "SameBoy",
        "Nintendo - Game Boy / Color (SameBoy)",
        Link::Own,
    ),
    (
        "MegaMan Battle Network 3",
        "Game Boy Advance",
        "mgba",
        "mGBA",
        "Nintendo - Game Boy Advance (mGBA)",
        Link::Own,
    ),
    (
        "Gauntlet Legends",
        "Nintendo 64",
        "mupen64plus_next",
        "Mupen64Plus-Next",
        "Nintendo - Nintendo 64 (Mupen64Plus-Next)",
        Link::Own,
    ),
    // The Legend of Zelda is left out: its Lua connector holds game logic nothing here could prove (docs/superpowers/specs/2026-12-16-own-clients.md).
    // snes-sni: every SNES world of the pinned Archipelago whose client is SNIClient and that runs
    // in RetroArch, all on bsnes-mercury (the only cores that let SNI read the game, per their
    // setup guides). Left out: Kirby's Dream Land 3 and Yoshi's Island (their guides say RetroArch
    // is incompatible: SA-1 and Super FX chips) and Final Fantasy Mystic Quest (no patch handler in
    // the pinned Archipelago). SMZ3's base ROM is built from two ROMs: the Library builds it with
    // Archipelago's own code (`play.py base`) once it has found both.
    (
        "A Link to the Past",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
    (
        "Super Metroid",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
    (
        "Super Mario World",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
    (
        "EarthBound",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
    (
        "Lufia II Ancient Cave",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
    (
        "SMZ3",
        "Super Nintendo",
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
        Link::Sni,
    ),
];

pub fn supported_game(game: &str, os: Os) -> Option<PlayGame> {
    let &(_, console, stem, core_name, downloader, link) =
        GAMES.iter().find(|row| row.0 == game)?;
    Some(PlayGame {
        core_file: platform::core_file(os, stem),
        core_name: core_name.into(),
        console: console.into(),
        downloader: downloader.into(),
        link,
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
            game: "Kirby's Dream Land 3".into(),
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

    #[test]
    fn supported_game_uses_the_platform_core() {
        assert_eq!(
            supported_game("Pokemon Emerald", Os::Windows)
                .unwrap()
                .core_file,
            "mgba_libretro.dll"
        );
        assert_eq!(supported_game("Kirby's Dream Land 3", Os::Linux), None);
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
        assert_eq!(supported_game("Kirby's Dream Land 3", Os::MacOs), None);
    }

    // own-clients:
    #[test]
    fn own_client_games_link_their_own_client() {
        for (game, stem) in [
            ("Links Awakening DX", "sameboy"),
            ("MegaMan Battle Network 3", "mgba"),
            ("Gauntlet Legends", "mupen64plus_next"),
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
}
