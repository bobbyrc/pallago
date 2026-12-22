//! Pallago's remembered choices (the former Swift `UserDefaults` and the per-view stores), kept in one JSON
//! file in the data folder. A save writes a temp file and renames it over the old one, so a
//! crash mid-write leaves the previous file intact.

use crate::api::{PlayerFileDraft, RecentRoom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Settings {
    pub client_uuid: Option<String>,
    pub retroarch_path: Option<String>,
    /// Remembered ROM paths, keyed by the patch's base checksum (or its game).
    pub roms: BTreeMap<String, String>,
    pub recent_rooms: Vec<RecentRoom>,
    /// The last player-file draft per game.
    pub player_files: BTreeMap<String, PlayerFileDraft>,
    // library:
    /// The Library's ROM folders, in the order added.
    pub rom_folders: Vec<String>,
    /// The last patch file opened per game, for the Library's Play button.
    pub recent_patches: BTreeMap<String, String>,
    /// Pallago's copies of zipped or fixed ROMs (in the data folder) -> where each came from.
    pub rom_copies: BTreeMap<String, crate::library::RomSource>,
    // community:
    /// Community worlds Pallago installed, keyed by file name in the worlds folder.
    pub installed_worlds: BTreeMap<String, crate::community::InstalledRecord>,
    /// Shows games the community list marks 18+ or unrated. Off unless the player turns it on.
    pub show_after_dark: bool,
    /// Shows listed worlds that aren't games (clients, trackers, tools). Off unless the player turns it on.
    pub show_non_games: bool,
    /// The Runs page's order. A value this version doesn't know means the default.
    #[serde(deserialize_with = "or_default")]
    pub runs_sort: crate::api::RunsSort,
    // overlay:
    /// The overlay's server runs; off until the streamer turns it on.
    pub overlay_on: bool,
    /// None: overlay_server::DEFAULT_PORT.
    pub overlay_port: Option<u16>,
    /// Each widget's theme and options, by widget.
    pub overlay_widgets: BTreeMap<String, crate::api::OverlayWidget>,
    // recipes:
    /// The game folder chosen for each PC game recipe, by recipe id.
    pub recipe_folders: BTreeMap<String, String>,
    // twitch:
    /// The Twitch login's name and scopes and the prediction settings. Never a token.
    pub twitch: crate::twitch::TwitchSaved,
}

/// Reads any JSON value, so one that doesn't fit `T` costs only itself, not the whole file.
fn or_default<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Missing, unreadable or corrupt settings all start from the defaults: a damaged file must not
/// stop the app from opening.
pub(crate) fn load(path: &Path) -> Settings {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

impl Settings {
    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let mut file = fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use serde_json::{Map, Value};

    #[test]
    fn round_trips_every_field() {
        let dir = temp_dir("settings-round-trip");
        let path = dir.join("nested").join("settings.json");
        let mut changes = Map::new();
        changes.insert("goal".into(), Value::from(1));
        let settings = Settings {
            client_uuid: Some("uuid-1".into()),
            retroarch_path: Some("/Apps/RetroArch.app".into()),
            roms: BTreeMap::from([("rom.abc".to_string(), "/roms/emerald.gba".to_string())]),
            recent_rooms: vec![RecentRoom {
                target: "archipelago.gg:38281".into(),
                name: "Bridge".into(),
                game: "Pokemon Emerald".into(),
            }],
            player_files: BTreeMap::from([(
                "Pokemon Emerald".to_string(),
                PlayerFileDraft {
                    name: "Bridge".into(),
                    changes,
                    saved_to: Some("/out/Bridge.yaml".into()),
                },
            )]),
            rom_folders: vec!["/roms".into()],
            recent_patches: BTreeMap::from([(
                "Pokemon Emerald".to_string(),
                "/p/Bridge.apemerald".to_string(),
            )]),
            rom_copies: BTreeMap::from([(
                "/data/roms/abc.sfc".to_string(),
                crate::library::RomSource {
                    file: "/roms/SNES.zip".into(),
                    entry: Some("Game.smc".into()),
                    fix: crate::library::Fix::Skip(512),
                },
            )]),
            installed_worlds: BTreeMap::from([(
                "tiny.apworld".to_string(),
                crate::community::InstalledRecord {
                    game: "Tiny".into(),
                    version: "1.0.0".into(),
                    sha256: "ab".repeat(32),
                    source: crate::community::WorldSource::List {
                        id: "tiny".into(),
                        repo: "o/tiny".into(),
                    },
                    changed_sha256: None,
                    unchecked: false,
                },
            )]),
            show_after_dark: true,
            show_non_games: true,
            runs_sort: crate::api::RunsSort::Name,
            overlay_on: true,
            overlay_port: Some(40000),
            overlay_widgets: BTreeMap::from([(
                "cards".to_string(),
                crate::api::OverlayWidget {
                    theme: "plain".into(),
                    options: BTreeMap::from([("seconds".to_string(), "9".to_string())]),
                },
            )]),
            recipe_folders: BTreeMap::from([(
                "stardew-valley".to_string(),
                "/Games/Stardew Valley".to_string(),
            )]),
            // twitch:
            twitch: crate::twitch::TwitchSaved {
                user_id: Some("100".into()),
                login: "bridgeplays".into(),
                display_name: "BridgePlays".into(),
                broadcaster_type: "affiliate".into(),
                scopes: vec!["channel:manage:predictions".into()],
                predictions: crate::api::PredictionSettings {
                    window_seconds: 120,
                    gap_seconds: 60,
                    check_count: 12,
                },
                auto: std::collections::BTreeSet::from([crate::api::TwitchQuestion::Pace]),
                paused: true,
                open_prediction: Some("pred-1".into()),
            },
        };
        settings.save(&path).expect("save");
        assert!(!dir.join("nested").join("settings.json.tmp").exists());
        assert_eq!(load(&path), settings);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_saved_before_a_toggle_existed_leave_it_off() {
        let dir = temp_dir("settings-older");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"showAfterDark": true}"#).unwrap();
        let settings = load(&path);
        assert!(settings.show_after_dark && !settings.show_non_games);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unknown_runs_order_means_most_recent_and_keeps_every_other_setting() {
        let dir = temp_dir("settings-runs-sort");
        let path = dir.join("settings.json");
        for bad in [r#""sideways""#, r#""""#, "7", "null", r#"{"by": "name"}"#] {
            let text =
                format!(r#"{{"runsSort": {bad}, "showAfterDark": true, "romFolders": ["/roms"]}}"#);
            fs::write(&path, text).unwrap();
            let settings = load(&path);
            assert_eq!(settings.runs_sort, crate::api::RunsSort::Recent, "{bad}");
            assert!(settings.show_after_dark, "{bad}");
            assert_eq!(settings.rom_folders, vec!["/roms"], "{bad}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_file_loads_as_defaults() {
        let dir = temp_dir("settings-corrupt");
        let path = dir.join("settings.json");
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(load(&path), Settings::default());
        assert_eq!(load(&dir.join("missing.json")), Settings::default());
        fs::remove_dir_all(&dir).unwrap();
    }
}
