//! rom-games: every ROM game pallago can start is one JSON file in `games/` at the repository root,
//! built into the app here and read by `helper/play.py` too. The format is in `games/README.md`.

use crate::play_checklist::Link;
use serde::Deserialize;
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
    "gauntlet-legends",
    "kirbys-dream-land-3",
    "links-awakening-dx",
    "lufia-ii-ancient-cave",
    "mario-and-luigi-superstar-saga",
    "mega-man-2",
    "mega-man-3",
    "megaman-battle-network-3",
    "pokemon-emerald",
    "pokemon-red-and-blue",
    "secret-of-evermore",
    "smz3",
    "super-mario-world",
    "super-metroid",
    "yoshis-island",
    "yu-gi-oh-2006",
    "zillion",
];

/// One game file. `client`, `ready_line`, `parts` and `base` are read by `helper/play.py`; they are
/// parsed here only so a mistake in them fails the Rust tests too.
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
    /// RetroArch core options pallago sets for this game's session only.
    #[serde(default)]
    pub core_options: BTreeMap<String, String>,
    /// evermore: the game's own client is the native program `client` in the runtime, and it reaches
    /// the game through SNI, which runs beside it.
    #[serde(default)]
    pub needs_sni: bool,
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
    let bad = |s: &String| s.is_empty() || s.contains(['"', '\n', '\r']);
    if file.core_options.iter().any(|(k, v)| bad(k) || bad(v)) {
        return Err("a core option is empty or holds a quote or a line break".into());
    }
    Ok(file)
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
    fn core_options_are_only_for_games_that_set_them() {
        assert_eq!(
            core_options("Gauntlet Legends").as_deref(),
            Some("mupen64plus-CountPerOp = \"1\"\n")
        );
        assert_eq!(core_options("Links Awakening DX"), None);
        assert_eq!(core_options("Not A Game"), None);
    }
}
