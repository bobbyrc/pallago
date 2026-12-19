//! rom-games: every ROM game pallago can start is one JSON file in `games/` at the repository root,
//! built into the app here and read by `helper/play.py` too. The format is in `games/README.md`.

use crate::api::SiteStep;
use crate::play_checklist::Link;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const FORMAT: u32 = 1;

/// The RetroArch cores the game files name: (file stem, name the player sees, name in RetroArch's
/// own core downloader).
pub(crate) const CORES: &[(&str, &str, &str)] = &[
    ("mgba", "mGBA", "Nintendo - Game Boy Advance (mGBA)"),
    (
        "gambatte",
        "Gambatte",
        "Nintendo - Game Boy / Color (Gambatte)",
    ),
    ("fceumm", "FCEUmm", "Nintendo - NES / Famicom (FCEUmm)"),
    (
        "mupen64plus_next",
        "Mupen64Plus-Next",
        "Nintendo - Nintendo 64 (Mupen64Plus-Next)",
    ),
    (
        "sameboy",
        "SameBoy",
        "Nintendo - Game Boy / Color (SameBoy)",
    ),
    (
        "bsnes_mercury_performance",
        "bsnes-mercury",
        "Nintendo - SNES / SFC (bsnes-mercury Performance)",
    ),
    (
        "snes9x2010",
        "Snes9x 2010",
        "Nintendo - SNES / SFC (Snes9x 2010)",
    ),
    (
        "genesis_plus_gx",
        "Genesis Plus GX",
        "Sega - MS/GG/MD/CD (Genesis Plus GX)",
    ),
];

macro_rules! bundled {
    ($($id:literal),* $(,)?) => {
        &[$(($id, include_str!(concat!("../../../../games/", $id, ".json")))),*]
    };
}

/// (id, file text) for every file in `games/`; a test fails when one is missing here.
pub const BUNDLED: &[(&str, &str)] = bundled![
    "a-link-to-the-past",
    "castlevania-64",
    "castlevania-circle-of-the-moon",
    "earthbound",
    "final-fantasy",
    "final-fantasy-mystic-quest",
    "gauntlet-legends",
    "kirbys-dream-land-3",
    "links-awakening-dx",
    "lufia-ii-ancient-cave",
    "mario-and-luigi-superstar-saga",
    "mega-man-2",
    "mega-man-3",
    "megaman-battle-network-3",
    "ocarina-of-time",
    "pokemon-emerald",
    "pokemon-red-and-blue",
    "secret-of-evermore",
    "smz3",
    "super-mario-world",
    "super-metroid",
    "the-legend-of-zelda",
    "yoshis-island",
    "yu-gi-oh-2006",
    "zillion",
];

// finished-rom: some games are finished on the game's own website. `Settings`: the website makes
// the ROM and the player's settings file; `Patch`: pallago makes a patch and the website makes the ROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MadeFrom {
    Settings,
    Patch,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinishedRom {
    /// An https address; pallago opens it only when the player presses the button.
    pub site: String,
    pub made_from: MadeFrom,
    pub about: String,
    pub rom: FinishedRomCheck,
}

/// How to tell a finished ROM is the right game and player: the header and name bytes to read.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
// The fields are read by `helper/play.py`; they are parsed here only so a mistake in them fails the
// Rust tests too.
pub struct FinishedRomCheck {
    pub extension: String,
    pub skip: u64,
    pub title_at: u64,
    pub title: String,
    pub name_at: u64,
    pub name_length: u64,
    pub original_sizes: Vec<u64>,
    #[serde(default)]
    pub patch_name: Option<Vec<String>>,
}

/// One game file. `client`, `ready_line`, `parts`, `base`, `patch`, `connector` and `lua_host` are read by
/// `helper/play.py`; they are parsed here only so a mistake in them fails the Rust tests too.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameFile {
    pub format: u32,
    pub game: String,
    pub console: String,
    /// A stem in `CORES`.
    pub core: String,
    pub link: Link,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub ready_line: Option<String>,
    #[serde(default)]
    pub parts: Option<Parts>,
    #[serde(default)]
    pub base: Option<Base>,
    /// Patching this game with pallago's own code, for a game Archipelago has no patch handler for.
    #[serde(default)]
    pub patch: Option<Patch>,
    /// The Archipelago Lua script pallago runs for this game; only with `"link": "own"`.
    #[serde(default)]
    pub connector: Option<String>,
    /// How pallago's Lua host runs `connector`; required with it, and only with it.
    #[serde(default)]
    pub lua_host: Option<LuaHost>,
    /// RetroArch core options pallago sets for this game's session only.
    #[serde(default)]
    pub core_options: BTreeMap<String, String>,
    /// evermore: the game's own client is the native program `client` in the runtime, and it reaches
    /// the game through SNI, which runs beside it.
    #[serde(default)]
    pub needs_sni: bool,
    #[serde(default)]
    pub finished_rom: Option<FinishedRom>,
}

/// The port the Lua script binds, and how the host knows the game is running before it loads the script.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LuaHost {
    pub port: u16,
    pub ready: Ready,
}

/// Ready once one byte at 0 of `domain` reads, or, with `pointer`, once its chain of pointers holds.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    pub domain: String,
    #[serde(default, deserialize_with = "present")]
    pub pointer: Option<Pointer>,
}

/// An optional key that, when present, must hold a value: `null` is refused, as `helper/play.py` does.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A 4-byte big-endian pointer at `at` must lie in `within` (low inclusive, high exclusive); each offset in
/// `then` reads the next one at the last pointer minus `within[0]` plus the offset, checked the same way.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub at: u64,
    pub within: [u64; 2],
    pub then: Vec<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub handler: PatchHandler,
    /// Starts with a dot.
    pub patch_file_ending: String,
    /// Lowercase hex MD5s of the base ROMs this patch accepts.
    pub base_checksums: Vec<String>,
    /// Starts with a dot.
    pub result_file_ending: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchHandler {
    Oot,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    pub module: String,
    pub roms: Vec<PartRom>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartRom {
    pub label: String,
    pub options: String,
    pub md5_constant: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Base {
    /// The world builds its base ROM itself, from its own `rom_file` setting.
    RomFile,
}

pub fn parse(text: &str) -> Result<GameFile, String> {
    let file: GameFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if file.format != FORMAT {
        return Err(format!("unknown format {}", file.format));
    }
    if !CORES.iter().any(|c| c.0 == file.core) {
        return Err(format!("unknown core {:?}", file.core));
    }
    let own = file.link == Link::Own;
    if own != file.client.is_some() || own != file.ready_line.is_some() {
        return Err("client and ready_line go with link \"own\", and only with it".into());
    }
    if file.needs_sni && !own {
        return Err("needs_sni goes with link \"own\", and only with it".into());
    }
    if let Some(connector) = &file.connector {
        if file.link != Link::Own {
            return Err("connector goes with link \"own\", and only with it".into());
        }
        if !connector.ends_with(".lua") {
            return Err(format!("connector {connector:?} does not end in .lua"));
        }
    }
    if file.connector.is_some() != file.lua_host.is_some() {
        return Err("lua_host goes with connector, and only with it".into());
    }
    if let Some(host) = &file.lua_host {
        if host.port < 1024 {
            return Err(format!("lua_host port {} is below 1024", host.port));
        }
        if host.ready.domain.is_empty() {
            return Err("lua_host ready domain is empty".into());
        }
        if let Some(pointer) = &host.ready.pointer
            && pointer.within[0] >= pointer.within[1]
        {
            return Err(
                "lua_host ready pointer within must be [low, high) with low below high".into(),
            );
        }
    }
    if let Some(patch) = &file.patch {
        let hex = |s: &String| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        if patch.base_checksums.is_empty() || !patch.base_checksums.iter().all(hex) {
            return Err(
                "base_checksums is empty or holds a value that is not 32 lowercase hex characters"
                    .into(),
            );
        }
        if !patch.patch_file_ending.starts_with('.') || !patch.result_file_ending.starts_with('.') {
            return Err("a patch file ending starts with a dot".into());
        }
    }
    let bad = |s: &String| s.is_empty() || s.contains(['"', '\n', '\r']);
    if file.core_options.iter().any(|(k, v)| bad(k) || bad(v)) {
        return Err("a core option is empty or holds a quote or a line break".into());
    }
    if let Some(finished) = &file.finished_rom {
        if !finished.site.starts_with("https://") {
            return Err("finished_rom.site must start with https://".into());
        }
        if finished.made_from == MadeFrom::Settings && finished.rom.patch_name.is_some() {
            return Err("patch_name goes with made_from \"patch\" only".into());
        }
    }
    Ok(file)
}

// finished-rom: the website a finished-ROM game is made on. The site name is the host, like
// "finalfantasyrandomizer.com".
pub fn site_step(game: &str) -> Option<SiteStep> {
    let finished = find(game)?.finished_rom.as_ref()?;
    let host = finished.site.strip_prefix("https://")?;
    let site_name = host.split('/').next().unwrap_or(host).to_string();
    Some(SiteStep {
        site: finished.site.clone(),
        site_name,
        made_from: finished.made_from,
        about: finished.about.clone(),
    })
}

fn all() -> &'static [GameFile] {
    static ALL: OnceLock<Vec<GameFile>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUNDLED
            .iter()
            .map(|(id, text)| parse(text).unwrap_or_else(|e| panic!("games/{id}.json: {e}")))
            .collect()
    })
}

pub fn find(game: &str) -> Option<&'static GameFile> {
    all().iter().find(|f| f.game == game)
}

/// evermore: whether the game's own client is a native program that needs SNI beside it.
pub fn needs_sni(game: &str) -> bool {
    find(game).is_some_and(|f| f.needs_sni)
}

/// The text of a RetroArch core options file for this game, if it sets any.
pub fn core_options(game: &str) -> Option<String> {
    let options = &find(game)?.core_options;
    (!options.is_empty()).then(|| {
        options
            .iter()
            .map(|(key, value)| format!("{key} = \"{value}\"\n"))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_file_in_games_is_bundled() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../games");
        let mut on_disk: Vec<(String, String)> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .map(|p| {
                let id = p.file_stem().unwrap().to_string_lossy().into_owned();
                (id, std::fs::read_to_string(&p).unwrap())
            })
            .collect();
        on_disk.sort();
        let bundled: Vec<(String, String)> = BUNDLED
            .iter()
            .map(|(id, text)| (id.to_string(), text.to_string()))
            .collect();
        assert_eq!(
            on_disk.iter().map(|f| &f.0).collect::<Vec<_>>(),
            bundled.iter().map(|f| &f.0).collect::<Vec<_>>(),
            "add every games/*.json to BUNDLED in game_files.rs"
        );
        assert_eq!(on_disk, bundled);
    }

    #[test]
    fn every_bundled_file_parses_and_names_its_game_once() {
        let mut names: Vec<&str> = all().iter().map(|f| f.game.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), BUNDLED.len());
    }

    fn sample(edit: impl FnOnce(&mut serde_json::Value)) -> Result<GameFile, String> {
        let mut value = serde_json::json!({"format": 1, "game": "G", "console": "C", "core": "mgba", "link": "bridge"});
        edit(&mut value);
        parse(&value.to_string())
    }

    #[test]
    fn unknown_keys_formats_and_cores_are_refused() {
        assert!(sample(|_| {}).is_ok());
        let err = sample(|v| v["colour"] = "red".into()).unwrap_err();
        assert!(err.contains("unknown field `colour`"), "{err}");
        assert_eq!(
            sample(|v| v["format"] = 2.into()).unwrap_err(),
            "unknown format 2"
        );
        assert!(sample(|v| v["core"] = "snes9x".into()).is_err());
        assert!(sample(|v| v["base"] = "other".into()).is_err());
        assert!(
            sample(|v| v["parts"] = serde_json::json!({"module": "m", "roms": [{"label": "l"}]}))
                .is_err()
        );
    }

    #[test]
    fn client_and_ready_line_go_with_own_only() {
        assert!(sample(|v| v["link"] = "own".into()).is_err());
        assert!(sample(|v| v["client"] = "ladx".into()).is_err());
        assert!(
            sample(|v| {
                v["link"] = "own".into();
                v["client"] = "ladx".into();
                v["ready_line"] = "Connected".into();
            })
            .is_ok()
        );
        assert!(sample(|v| v["core_options"] = serde_json::json!({"k": "a\"b"})).is_err());
    }

    // evermore:
    #[test]
    fn needs_sni_goes_with_own_only() {
        assert!(sample(|v| v["needs_sni"] = true.into()).is_err());
        assert!(
            sample(|v| {
                v["link"] = "own".into();
                v["client"] = "soeclient".into();
                v["ready_line"] = "ready".into();
                v["needs_sni"] = true.into();
            })
            .is_ok()
        );
        assert!(needs_sni("Secret of Evermore"));
        for game in ["Super Metroid", "Links Awakening DX", "Not A Game"] {
            assert!(!needs_sni(game), "{game}");
        }
    }

    #[test]
    fn oot_patch_and_connector_are_read() {
        let oot = find("Ocarina of Time").unwrap();
        assert_eq!(oot.patch.as_ref().unwrap().handler, PatchHandler::Oot);
        assert_eq!(oot.connector.as_deref(), Some("connector_oot.lua"));
        let zelda = find("The Legend of Zelda").unwrap();
        assert!(zelda.patch.is_none());
        assert_eq!(zelda.connector.as_deref(), Some("connector_tloz.lua"));
        let host = oot.lua_host.as_ref().unwrap();
        assert_eq!(host.port, 28921);
        let pointer = host.ready.pointer.as_ref().unwrap();
        assert_eq!(
            (pointer.at, pointer.within, pointer.then.as_slice()),
            (0x1C6E90 + 0x15D4, [0x8000_0000, 0x8080_0000], &[0][..])
        );
        assert_eq!(zelda.lua_host.as_ref().unwrap().port, 52980);
        assert!(zelda.lua_host.as_ref().unwrap().ready.pointer.is_none());
    }

    fn patch_sample(edit: impl FnOnce(&mut serde_json::Value)) -> Result<GameFile, String> {
        sample(|v| {
            let mut patch = serde_json::json!({
                "handler": "oot",
                "patch_file_ending": ".apz5",
                "base_checksums": ["5bd1fe107bf8106b2ab6650abecd54d6"],
                "result_file_ending": ".z64"
            });
            edit(&mut patch);
            v["patch"] = patch;
        })
    }

    #[test]
    fn connector_goes_with_own_and_names_a_lua_file() {
        let own = |v: &mut serde_json::Value| {
            v["link"] = "own".into();
            v["client"] = "oot".into();
            v["ready_line"] = "Connected".into();
        };
        let host = serde_json::json!({"port": 52980, "ready": {"domain": "RAM"}});
        assert!(
            sample(|v| {
                own(v);
                v["connector"] = "connector_oot.lua".into();
                v["lua_host"] = host.clone();
            })
            .is_ok()
        );
        let err = sample(|v| {
            v["connector"] = "connector_oot.lua".into();
            v["lua_host"] = host.clone();
        })
        .unwrap_err();
        assert!(err.contains("connector"), "{err}");
        assert!(
            sample(|v| {
                own(v);
                v["connector"] = "connector_oot.py".into();
                v["lua_host"] = host.clone();
            })
            .is_err()
        );
    }

    fn lua_sample(edit: impl FnOnce(&mut serde_json::Value)) -> Result<GameFile, String> {
        sample(|v| {
            v["link"] = "own".into();
            v["client"] = "oot".into();
            v["ready_line"] = "Connected".into();
            v["connector"] = "connector_oot.lua".into();
            let mut host = serde_json::json!({"port": 28921, "ready": {"domain": "RDRAM",
                "pointer": {"at": 1868900, "within": [2147483648_u64, 2155872256_u64], "then": [0]}}});
            edit(&mut host);
            v["lua_host"] = host;
        })
    }

    #[test]
    fn lua_host_goes_with_connector_and_is_checked() {
        assert!(lua_sample(|_| {}).is_ok());
        assert!(lua_sample(|h| h["ready"] = serde_json::json!({"domain": "RAM"})).is_ok());
        let err = sample(|v| {
            v["link"] = "own".into();
            v["client"] = "oot".into();
            v["ready_line"] = "Connected".into();
            v["connector"] = "connector_oot.lua".into();
        })
        .unwrap_err();
        assert!(err.contains("lua_host goes with connector"), "{err}");
        let err = sample(|v| {
            v["lua_host"] = serde_json::json!({"port": 52980, "ready": {"domain": "RAM"}})
        })
        .unwrap_err();
        assert!(err.contains("lua_host goes with connector"), "{err}");
        for (edit, why) in [
            (serde_json::json!({"extra": 1}), "unknown field"),
            (serde_json::json!({"port": 80}), "port"),
            (serde_json::json!({"port": 65536}), "u16"),
            (serde_json::json!({"port": "28921"}), "invalid type"),
            (serde_json::json!({"ready": {"domain": ""}}), "domain"),
            (
                serde_json::json!({"ready": {"domain": "RAM", "colour": "red"}}),
                "unknown field",
            ),
            (
                serde_json::json!({"ready": {"pointer": {"at": 0, "within": [0, 1], "then": []}}}),
                "missing field `domain`",
            ),
            (
                serde_json::json!({"ready": {"domain": "RAM", "pointer": {"at": 0, "within": [0, 1]}}}),
                "missing field `then`",
            ),
            (
                serde_json::json!({"ready": {"domain": "RAM", "pointer": {"at": -1, "within": [0, 1], "then": []}}}),
                "u64",
            ),
            (
                serde_json::json!({"ready": {"domain": "RAM", "pointer": {"at": 0, "within": [1, 1], "then": []}}}),
                "within",
            ),
            (
                serde_json::json!({"ready": {"domain": "RAM", "pointer": {"at": 0, "within": [0], "then": []}}}),
                "length 2",
            ),
            (
                serde_json::json!({"ready": {"domain": "RAM", "pointer": {"at": 0, "within": [0, 1], "then": [-4]}}}),
                "u64",
            ),
        ] {
            let err = lua_sample(|h| {
                for (k, v) in edit.as_object().unwrap() {
                    h[k] = v.clone();
                }
            })
            .unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
        // As play.py: a pointer is an object or absent, never null.
        let err =
            lua_sample(|h| h["ready"] = serde_json::json!({"domain": "RAM", "pointer": null}))
                .unwrap_err();
        assert!(err.contains("invalid type: null"), "{err}");
        let removed = lua_sample(|h| {
            h.as_object_mut().unwrap().remove("ready");
        });
        assert!(removed.unwrap_err().contains("missing field `ready`"));
    }

    #[test]
    fn patch_keys_and_checksums_are_checked() {
        assert!(patch_sample(|_| {}).is_ok());
        let err = patch_sample(|p| p["colour"] = "red".into()).unwrap_err();
        assert!(err.contains("unknown field `colour`"), "{err}");
        assert!(patch_sample(|p| p["handler"] = "other".into()).is_err());
        assert!(patch_sample(|p| p["base_checksums"] = serde_json::json!([])).is_err());
        assert!(
            patch_sample(
                |p| p["base_checksums"] = serde_json::json!(["5BD1FE107BF8106B2AB6650ABECD54D6"])
            )
            .is_err()
        );
        assert!(
            patch_sample(
                |p| p["base_checksums"] = serde_json::json!(["5bd1fe107bf8106b2ab6650abecd54d"])
            )
            .is_err()
        );
        assert!(patch_sample(|p| p["result_file_ending"] = "z64".into()).is_err());
    }

    #[test]
    fn core_options_are_only_for_games_that_set_them() {
        assert_eq!(
            core_options("Gauntlet Legends").as_deref(),
            Some("mupen64plus-CountPerOp = \"1\"\n")
        );
        assert_eq!(core_options("Links Awakening DX"), None);
        assert_eq!(core_options("Not A Game"), None);
    }
}
