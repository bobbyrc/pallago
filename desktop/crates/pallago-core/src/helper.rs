//! The availability helper's wire types, notes and `HelperConfig` functions (the former Swift `Helper`,
//! `HelperConfig` in the former Swift `AvailabilityService` and `HelperConfig+Script`). `Availability`
//! is FROZEN; the unit implements the rest.

use crate::packets::NetworkItem;
use crate::seams::{HelperConfig, Os};
use crate::session::SessionState;
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// `Off("")` means there is nothing to say yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Off(String),
    Working,
    Ready(BTreeSet<i64>),
}

/// What Pallago asks the helper, one JSON line each (the former Swift `HelperRequest`).
#[derive(Clone, Debug, PartialEq)]
pub enum HelperRequest {
    Start {
        game: String,
        slot: i64,
        slot_name: String,
        team: i64,
        slot_data: serde_json::Value,
        locations: Vec<i64>,
    },
    Items(Vec<NetworkItem>),
}

/// Encodes one request as compact JSON with sorted keys (the former Swift `encodeHelperRequest`).
pub fn encode_helper_request(request: &HelperRequest) -> String {
    let value = match request {
        HelperRequest::Start {
            game,
            slot,
            slot_name,
            team,
            slot_data,
            locations,
        } => {
            let mut sorted = locations.clone();
            sorted.sort_unstable();
            json!({
                "cmd": "start", "game": game, "slot": slot, "slot_name": slot_name,
                "team": team, "slot_data": slot_data, "locations": sorted,
            })
        }
        HelperRequest::Items(items) => {
            let tuples: Vec<_> = items
                .iter()
                .map(|i| json!([i.item, i.location, i.player, i.flags]))
                .collect();
            json!({"cmd": "items", "items": tuples})
        }
    };
    value.to_string()
}

/// One line the helper printed (the former Swift `HelperEvent`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperEvent {
    Available(BTreeSet<i64>),
    Unavailable { reason: String },
}

#[derive(Deserialize)]
struct Wire {
    event: String,
    locations: Option<Vec<i64>>,
    reason: Option<String>,
}

/// `None` for lines that are not helper events, so ordinary log output is ignored.
pub fn decode_helper_event(line: &str) -> Option<HelperEvent> {
    let wire: Wire = serde_json::from_str(line).ok()?;
    match wire.event.as_str() {
        "available" => wire
            .locations
            .map(|l| HelperEvent::Available(l.into_iter().collect())),
        "unavailable" => Some(HelperEvent::Unavailable {
            reason: wire.reason.unwrap_or_else(|| "failed".to_string()),
        }),
        _ => None,
    }
}

/// The sentences shown when availability is off or pending (the former Swift `AvailabilityNote`).
pub struct AvailabilityNote;

impl AvailabilityNote {
    pub const WORKING: &'static str = "Working out what's available…";
    pub const MISSING_HELPER: &'static str =
        "Can't show what's available: the availability helper isn't installed.";
    pub const NO_ADAPTER: &'static str = "pallago can't tell what's available in this game yet.";
    pub const OPTED_OUT: &'static str =
        "This game's authors ask trackers not to show what's available.";
    pub const FAILED: &'static str = "Couldn't work out what's available for this game.";

    pub fn for_reason(reason: &str) -> &'static str {
        match reason {
            "no_adapter" | "unknown_game" => Self::NO_ADAPTER,
            "opted_out" => Self::OPTED_OUT,
            _ => Self::FAILED,
        }
    }
}

/// Stores the helper's answer in the session (the former Swift `apply(_:to:)` for `HelperEvent`).
pub fn apply_helper_event(event: &HelperEvent, state: &mut SessionState) {
    state.availability = match event {
        HelperEvent::Available(ids) => Availability::Ready(ids.clone()),
        HelperEvent::Unavailable { reason } => {
            Availability::Off(AvailabilityNote::for_reason(reason).to_string())
        }
    };
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn join_all(base: PathBuf, parts: &[&str]) -> PathBuf {
    parts.iter().fold(base, |path, part| path.join(part))
}

/// The environment without any inherited `PYTHON*` variable, which would point the helper's
/// Python at the wrong libraries.
fn without_python(inherited: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    inherited
        .iter()
        .filter(|(key, _)| !key.to_ascii_uppercase().starts_with("PYTHON"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

impl HelperConfig {
    /// The same Python and environment, running another script from the helper directory.
    pub fn running(&self, script: &str) -> HelperConfig {
        let directory = self
            .arguments
            .first()
            .and_then(|a| Path::new(a).parent())
            .unwrap_or(Path::new(""));
        let mut copy = self.clone();
        copy.arguments = vec![path_string(&directory.join(script))];
        copy
    }

    /// The repository root, three levels above this crate (`desktop/crates/pallago-core`).
    pub fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    /// The Python from `mise run setup` under `helper/.dev`; nil unless all three paths exist.
    pub fn development(
        os: Os,
        repo: &Path,
        inherited: &BTreeMap<String, String>,
    ) -> Option<HelperConfig> {
        let dev = repo.join("helper").join(".dev");
        let python = match os {
            Os::Windows => join_all(dev.clone(), &["venv", "Scripts", "python.exe"]),
            _ => join_all(dev.clone(), &["venv", "bin", "python"]),
        };
        let archipelago = dev.join("Archipelago");
        let script = repo.join("helper").join("availability_helper.py");
        if ![&python, &archipelago, &script].iter().all(|p| p.exists()) {
            return None;
        }
        let mut environment = without_python(inherited);
        environment.insert("SKIP_REQUIREMENTS_UPDATE".into(), "1".into());
        environment.insert("PYTHONPATH".into(), path_string(&archipelago));
        Some(HelperConfig {
            executable: python,
            arguments: vec![path_string(&script)],
            working_directory: archipelago,
            environment,
        })
    }

    /// The helper and its bundled Python inside an app's Resources; nil unless all three exist.
    /// The environment mirrors `packaging/smoke.py`, which checks the same setup before release.
    pub fn bundled(
        os: Os,
        resources: &Path,
        user_directory: &Path,
        inherited: &BTreeMap<String, String>,
    ) -> Option<HelperConfig> {
        let python = match os {
            Os::Windows => join_all(resources.to_path_buf(), &["python", "python.exe"]),
            _ => join_all(resources.to_path_buf(), &["python", "bin", "python3.13"]),
        };
        let archipelago = resources.join("Archipelago");
        let script = resources.join("helper").join("availability_helper.py");
        if ![&python, &archipelago, &script].iter().all(|p| p.exists()) {
            return None;
        }
        let mut environment = without_python(inherited);
        for (key, value) in [
            ("SKIP_REQUIREMENTS_UPDATE", "1".to_string()),
            ("PYTHONPATH", path_string(&archipelago)),
            ("PYTHONNOUSERSITE", "1".to_string()),
            ("PYTHONDONTWRITEBYTECODE", "1".to_string()),
            ("PALLAGO_AP_USER_DIR", path_string(user_directory)),
        ] {
            environment.insert(key.into(), value);
        }
        Some(HelperConfig {
            executable: python,
            arguments: vec![path_string(&script)],
            working_directory: user_directory.to_path_buf(),
            environment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::ServerPacket;
    use crate::session::{apply, make_base};
    use crate::testing::temp_dir;
    use std::fs;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Creates the files `bundled` checks under a fresh resources root.
    fn make_bundle(os: Os, python: bool) -> PathBuf {
        let root = temp_dir("bundle");
        fs::create_dir_all(root.join("Archipelago")).unwrap();
        fs::create_dir_all(root.join("helper")).unwrap();
        fs::write(root.join("helper").join("availability_helper.py"), "").unwrap();
        if python {
            let file = match os {
                Os::Windows => join_all(root.clone(), &["python", "python.exe"]),
                _ => join_all(root.clone(), &["python", "bin", "python3.13"]),
            };
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        root
    }

    #[test]
    fn encodes_start() {
        let request = HelperRequest::Start {
            game: "Pokemon Emerald".into(),
            slot: 1,
            slot_name: "Bridge".into(),
            team: 0,
            slot_data: json!({"goal": 0}),
            locations: vec![12, 10],
        };
        assert_eq!(
            encode_helper_request(&request),
            r#"{"cmd":"start","game":"Pokemon Emerald","locations":[10,12],"slot":1,"slot_data":{"goal":0},"slot_name":"Bridge","team":0}"#
        );
    }

    #[test]
    fn encodes_items_as_tuples() {
        let item = NetworkItem {
            item: 5,
            location: -1,
            player: 0,
            flags: 1,
        };
        assert_eq!(
            encode_helper_request(&HelperRequest::Items(vec![item])),
            r#"{"cmd":"items","items":[[5,-1,0,1]]}"#
        );
    }

    #[test]
    fn decodes_events() {
        assert_eq!(
            decode_helper_event(r#"{"event":"available","locations":[3,1]}"#),
            Some(HelperEvent::Available(BTreeSet::from([1, 3])))
        );
        assert_eq!(
            decode_helper_event(r#"{"event":"unavailable","reason":"no_adapter","detail":"x"}"#),
            Some(HelperEvent::Unavailable {
                reason: "no_adapter".into()
            })
        );
        assert_eq!(decode_helper_event("found cached multiworld!"), None);
        assert_eq!(decode_helper_event(r#"{"event":"later"}"#), None);
        // As the former Swift code did: an unavailable line without a reason says "failed"; available without locations is nothing.
        assert_eq!(
            decode_helper_event(r#"{"event":"unavailable"}"#),
            Some(HelperEvent::Unavailable {
                reason: "failed".into()
            })
        );
        assert_eq!(decode_helper_event(r#"{"event":"available"}"#), None);
    }

    #[test]
    fn notes_for_reasons() {
        assert_eq!(
            AvailabilityNote::for_reason("unknown_game"),
            "pallago can't tell what's available in this game yet."
        );
        assert_eq!(
            AvailabilityNote::for_reason("opted_out"),
            "This game's authors ask trackers not to show what's available."
        );
        assert_eq!(
            AvailabilityNote::for_reason("weird"),
            "Couldn't work out what's available for this game."
        );
    }

    #[test]
    fn available_excludes_checked_and_unknown_locations() {
        let mut state = make_base();
        apply_helper_event(
            &HelperEvent::Available(BTreeSet::from([10, 11, 99])),
            &mut state,
        );
        assert_eq!(state.available(), BTreeSet::from([11]));
        apply_helper_event(
            &HelperEvent::Unavailable {
                reason: "failed".into(),
            },
            &mut state,
        );
        assert!(state.available().is_empty());
        assert_eq!(
            state.availability,
            Availability::Off(AvailabilityNote::FAILED.to_string())
        );
    }

    #[test]
    fn connected_keeps_slot_data_and_items_keep_network_item() {
        let mut state = SessionState::default();
        apply(
            &ServerPacket::Connected {
                team: 0,
                slot: 1,
                players: vec![],
                missing: vec![],
                checked: vec![],
                slot_games: BTreeMap::from([(1, "G".to_string())]),
                slot_data: json!({"goal": 0}),
            },
            &mut state,
            0,
        );
        assert_eq!(state.slot_data, json!({"goal": 0}));
        let item = NetworkItem {
            item: 5,
            location: 10,
            player: 1,
            flags: 1,
        };
        apply(
            &ServerPacket::ReceivedItems {
                index: 0,
                items: vec![item],
            },
            &mut state,
            0,
        );
        assert_eq!(state.items[0].network, item);
    }

    #[test]
    fn development_config_drops_inherited_python_variables() {
        let repo = temp_dir("dev-repo");
        let dev = repo.join("helper").join(".dev");
        let python = match Os::current() {
            Os::Windows => join_all(dev.clone(), &["venv", "Scripts", "python.exe"]),
            _ => join_all(dev.clone(), &["venv", "bin", "python"]),
        };
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::write(&python, "").unwrap();
        fs::create_dir_all(dev.join("Archipelago")).unwrap();
        fs::write(repo.join("helper").join("availability_helper.py"), "").unwrap();

        let inherited = map(&[("PYTHONHOME", "/nonexistent"), ("HOME", "/h")]);
        let config = HelperConfig::development(Os::current(), &repo, &inherited)
            .expect("fake tree is complete");
        assert_eq!(config.environment.get("PYTHONHOME"), None);
        assert_eq!(
            config.environment.get("HOME").map(String::as_str),
            Some("/h")
        );
        assert_eq!(
            config
                .environment
                .get("SKIP_REQUIREMENTS_UPDATE")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            config.environment.get("PYTHONPATH").map(String::as_str),
            Some(path_string(&dev.join("Archipelago")).as_str())
        );
        assert_eq!(config.working_directory, dev.join("Archipelago"));
        assert_eq!(
            HelperConfig::development(Os::current(), &temp_dir("empty-repo"), &inherited),
            None
        );
        fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn bundled_config_points_at_resources() {
        let root = make_bundle(Os::current(), true);
        let user = PathBuf::from("/u/Archipelago");
        let config = HelperConfig::bundled(
            Os::current(),
            &root,
            &user,
            &map(&[("PYTHONHOME", "/x"), ("HOME", "/h")]),
        )
        .expect("bundle is complete");
        let python = match Os::current() {
            Os::Windows => join_all(root.clone(), &["python", "python.exe"]),
            _ => join_all(root.clone(), &["python", "bin", "python3.13"]),
        };
        assert_eq!(config.executable, python);
        assert_eq!(
            config.arguments,
            vec![path_string(
                &root.join("helper").join("availability_helper.py")
            )]
        );
        assert_eq!(config.working_directory, user);
        assert_eq!(
            config.environment,
            map(&[
                ("HOME", "/h"),
                ("SKIP_REQUIREMENTS_UPDATE", "1"),
                ("PYTHONPATH", &path_string(&root.join("Archipelago"))),
                ("PYTHONNOUSERSITE", "1"),
                ("PYTHONDONTWRITEBYTECODE", "1"),
                ("PALLAGO_AP_USER_DIR", "/u/Archipelago"),
            ])
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn bundled_config_is_nil_without_python() {
        let root = make_bundle(Os::current(), false);
        assert_eq!(
            HelperConfig::bundled(Os::current(), &root, &root, &BTreeMap::new()),
            None
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn running_swaps_the_script() {
        let base = HelperConfig {
            executable: PathBuf::from("/py"),
            arguments: vec![path_string(
                &Path::new("/res/helper").join("availability_helper.py"),
            )],
            working_directory: PathBuf::from("/"),
            environment: map(&[("A", "1")]),
        };
        let host = base.running("host.py");
        assert_eq!(
            host.arguments,
            vec![path_string(&Path::new("/res/helper").join("host.py"))]
        );
        assert_eq!(host.environment, map(&[("A", "1")]));
        assert_eq!(host.executable, base.executable);
    }

    #[test]
    fn running_swaps_only_the_script() {
        let root = make_bundle(Os::current(), true);
        let user = root.join("user");
        let bundled = HelperConfig::bundled(Os::current(), &root, &user, &BTreeMap::new())
            .expect("bundle is complete");
        let catalog = bundled.running("catalog.py");
        assert_eq!(
            catalog.arguments,
            vec![path_string(&root.join("helper").join("catalog.py"))]
        );
        assert_eq!(catalog.executable, bundled.executable);
        assert_eq!(catalog.environment, bundled.environment);
        assert_eq!(catalog.working_directory, bundled.working_directory);
        fs::remove_dir_all(&root).unwrap();
    }
}
