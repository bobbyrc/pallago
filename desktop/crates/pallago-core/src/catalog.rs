//! `catalog.py`: the game list, a game's options and the player file. Runs the helper once per
//! request (see `helper/catalog.py` for the protocol). Ported from the former Swift `Catalog`.

use crate::api::{GameOption, GameOptionGroup};
use crate::seams::{BoxFuture, HelperConfig};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// The reply to `games`. `version` is Archipelago's version, which names the cache file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogGames {
    pub version: String,
    pub games: Vec<String>,
    // community:
    /// Each `.apworld` in Archipelago's user worlds folder, and why it didn't load.
    #[serde(default)]
    pub installed: Vec<InstalledLoad>,
    /// The package names of Archipelago's own worlds: a user world file of the same name is never used.
    #[serde(default)]
    pub builtin: Vec<String>,
    // recipes:
    /// Each listed game's world version, like "7.4.25", for PC game recipes.
    #[serde(default)]
    pub world_versions: std::collections::BTreeMap<String, String>,
    // game-info:
    /// Each listed game's docstring, cleaned; "" when it has none.
    #[serde(default)]
    pub descriptions: std::collections::BTreeMap<String, String>,
}

// community:
/// One installed `.apworld` as Archipelago saw it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledLoad {
    pub file: String,
    /// "" when unknown.
    pub game: String,
    /// None when it loaded.
    pub error: Option<String>,
}

/// The reply to `options`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct GameOptions {
    pub game: String,
    pub groups: Vec<GameOptionGroup>,
}

#[derive(Deserialize)]
struct PlayerFileReply {
    yaml: String,
}

#[derive(Deserialize)]
struct CatalogProblem {
    error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    MissingHelper,
    /// A plain sentence from catalog.py, fit to show as is.
    Rejected(String),
    /// A crash or bad reply; the detail is for logs.
    Failed(String),
}

impl CatalogError {
    /// The sentence to show the player.
    pub fn message(&self) -> String {
        match self {
            CatalogError::MissingHelper => {
                "pallago's copy of Archipelago isn't installed, so it can't make player files."
                    .to_string()
            }
            CatalogError::Rejected(text) => text.clone(),
            CatalogError::Failed(_) => {
                "Something went wrong while talking to Archipelago. Try again.".to_string()
            }
        }
    }
}

/// Runs the script with (arguments, stdin) and returns its stdout.
pub type CatalogRun = Arc<
    dyn Fn(Vec<String>, Option<Vec<u8>>) -> BoxFuture<'static, Result<Vec<u8>, CatalogError>>
        + Send
        + Sync,
>;

/// Asks `catalog.py` about games.
pub struct Catalog {
    run: CatalogRun,
}

impl Catalog {
    pub fn new(run: CatalogRun) -> Catalog {
        Catalog { run }
    }

    /// The game list, through `cache_file` when given. The file's path should name the
    /// Archipelago version and the installed worlds, so either change gets a fresh list.
    pub async fn games(&self, cache_file: Option<&Path>) -> Result<CatalogGames, CatalogError> {
        let cached = cache_file
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|data| serde_json::from_slice::<CatalogGames>(&data).ok());
        if let Some(cached) = cached {
            return Ok(cached);
        }
        let data = (self.run)(vec!["games".to_string()], None).await?;
        let reply: CatalogGames = decode(&data)?;
        if let Some(file) = cache_file {
            // A cache that can't be written only costs a second run next time.
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec(&reply) {
                let _ = std::fs::write(file, bytes);
            }
        }
        Ok(reply)
    }

    pub async fn options(&self, game: &str) -> Result<GameOptions, CatalogError> {
        let data = (self.run)(vec!["options".to_string(), game.to_string()], None).await?;
        decode(&data)
    }

    /// The settings file's text, once Archipelago's generator has accepted it.
    pub async fn player_file(
        &self,
        game: &str,
        name: &str,
        options: &Map<String, Value>,
    ) -> Result<String, CatalogError> {
        let request = serde_json::json!({"game": game, "name": name, "options": options});
        let input = serde_json::to_vec(&request)
            .map_err(|error| CatalogError::Failed(error.to_string()))?;
        let data = (self.run)(vec!["write".to_string()], Some(input)).await?;
        let reply: PlayerFileReply = decode(&data)?;
        Ok(reply.yaml)
    }
}

/// A reply `{"error": ...}` is a rejection; anything else must parse as `T`.
fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T, CatalogError> {
    if let Ok(problem) = serde_json::from_slice::<CatalogProblem>(data) {
        return Err(CatalogError::Rejected(problem.error));
    }
    serde_json::from_slice(data).map_err(|_| {
        let head = &data[..data.len().min(300)];
        CatalogError::Failed(format!("bad reply: {}", String::from_utf8_lossy(head)))
    })
}

/// `__version__` from the Archipelago on the config's PYTHONPATH, read without starting Python.
pub fn archipelago_version(config: &HelperConfig) -> Option<String> {
    let path = config.environment.get("PYTHONPATH")?;
    let source = std::fs::read_to_string(PathBuf::from(path).join("Utils.py")).ok()?;
    const MARK: &str = "\n__version__ = \"";
    for (at, _) in source.match_indices(MARK) {
        let rest = &source[at + MARK.len()..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
            .unwrap_or(rest.len());
        if len > 0 && rest[len..].starts_with('"') {
            return Some(rest[..len].to_string());
        }
    }
    None
}

/// Runs the script to completion with `input` on stdin. Stops it after `timeout`; a non-zero
/// exit (or a stop) fails with the tail of stderr. Dropping the future stops the child.
pub async fn run_once(
    config: &HelperConfig,
    arguments: &[String],
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<Vec<u8>, CatalogError> {
    let first = arguments.first().map(String::as_str).unwrap_or("");
    let mut command = Command::new(&config.executable);
    command
        .args(&config.arguments)
        .args(arguments)
        .current_dir(&config.working_directory)
        .env_clear()
        .envs(&config.environment)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashes up

    let mut child = command.spawn().map_err(|error| {
        CatalogError::Failed(format!("catalog.py {first} didn't start: {error}"))
    })?;
    let stdin = child.stdin.take();
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(CatalogError::Failed(format!(
            "catalog.py {first} has no output pipes"
        )));
    };

    let mut stdout_bytes = Vec::new();
    let mut stderr_bytes = Vec::new();
    let finished = tokio::time::timeout(timeout, async {
        let transfer = async {
            // A child that exits early breaks the pipe, so the write error is ignored.
            if let (Some(mut stdin), Some(bytes)) = (stdin, input) {
                let _ = stdin.write_all(bytes).await;
            } // dropping stdin closes it, so the child sees end of input
            // Read both at once: a child blocked on a full stderr pipe would never close stdout.
            let _ = tokio::join!(
                stdout.read_to_end(&mut stdout_bytes),
                stderr.read_to_end(&mut stderr_bytes)
            );
        };
        let (_, status) = tokio::join!(transfer, child.wait());
        status
    })
    .await;

    let code = match finished {
        Ok(status) => status.ok().and_then(|status| status.code()),
        Err(_elapsed) => {
            let _ = child.kill().await;
            None
        }
    };
    if code == Some(0) {
        return Ok(stdout_bytes);
    }
    let text: Vec<char> = String::from_utf8_lossy(&stderr_bytes).chars().collect();
    let tail: String = text[text.len().saturating_sub(2000)..].iter().collect();
    let how = match code {
        Some(code) => format!("exited {code}"),
        None => "was stopped".to_string(),
    };
    Err(CatalogError::Failed(format!(
        "catalog.py {first} {how}: {tail}"
    )))
}

/// The runner the app uses: one `run_once` per request, with a 120 s limit.
pub fn live_runner(config: HelperConfig) -> CatalogRun {
    Arc::new(
        move |arguments: Vec<String>,
              input: Option<Vec<u8>>|
              -> BoxFuture<'static, Result<Vec<u8>, CatalogError>> {
            let config = config.clone();
            Box::pin(async move {
                std::fs::create_dir_all(&config.working_directory).map_err(|error| {
                    CatalogError::Failed(format!(
                        "couldn't create {}: {error}",
                        config.working_directory.display()
                    ))
                })?;
                run_once(
                    &config,
                    &arguments,
                    input.as_deref(),
                    Duration::from_secs(120),
                )
                .await
            })
        },
    )
}

/// Archipelago's player-name rules (see `name_problem` in catalog.py), said plainly. None means the name is fine.
pub fn player_name_problem(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some("Choose a player name.".to_string());
    }
    if name != trimmed {
        return Some("A player name can't start or end with a space.".to_string());
    }
    // Python counts code points, so an emoji with a skin tone counts as two.
    if name.chars().count() > 16 {
        return Some("A player name can be at most 16 characters.".to_string());
    }
    if name == "Archipelago" {
        return Some(
            "\u{201C}Archipelago\u{201D} is reserved. Choose another player name.".to_string(),
        );
    }
    if name.contains(['{', '}', '%']) {
        return Some("A player name can't contain { } or %.".to_string());
    }
    None
}

/// Archipelago's own options that every game has; most newcomers should leave them alone.
const GENERIC_OPTIONS: [&str; 2] = ["progression_balancing", "accessibility"];
const COMMON_COUNT: usize = 8;

/// Splits a game's options into the few shown up front and the rest, which start hidden.
/// Common: the first options of the game's first open group (authors list the important ones
/// first), skipping the generic ones. More: everything else, in the game's own groups.
pub fn split_options(groups: &[GameOptionGroup]) -> (Vec<GameOption>, Vec<GameOptionGroup>) {
    let Some(first) = groups.iter().position(|group| !group.collapsed) else {
        return (Vec::new(), groups.to_vec());
    };
    let common: Vec<GameOption> = groups[first]
        .options
        .iter()
        .filter(|option| !GENERIC_OPTIONS.contains(&option.key.as_str()))
        .take(COMMON_COUNT)
        .cloned()
        .collect();
    let shown: Vec<String> = common.iter().map(|option| option.key.clone()).collect();
    let more = groups
        .iter()
        .map(|group| GameOptionGroup {
            name: group.name.clone(),
            collapsed: group.collapsed,
            options: group
                .options
                .iter()
                .filter(|option| !shown.contains(&option.key))
                .cloned()
                .collect(),
        })
        .filter(|group| !group.options.is_empty())
        .collect();
    (common, more)
}

/// The options whose chosen value differs from the default: what the file needs to say.
pub fn changed_options(
    values: &Map<String, Value>,
    groups: &[GameOptionGroup],
) -> Map<String, Value> {
    let mut defaults: HashMap<&str, &Value> = HashMap::new();
    for option in groups.iter().flat_map(|group| &group.options) {
        defaults
            .entry(option.key.as_str())
            .or_insert(&option.default); // the first one wins
    }
    values
        .iter()
        .filter(|(key, value)| {
            defaults
                .get(key.as_str())
                .is_some_and(|default| default != value)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// A file name for the player's settings, e.g. "Bridge - Pokemon Emerald.yaml".
pub fn player_file_name(name: &str, game: &str) -> String {
    let clean: String = format!("{name} - {game}")
        .chars()
        .filter(|c| !"/:\\?%*|\"<>".contains(*c))
        .collect();
    format!("{clean}.yaml")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seams::Os;
    use crate::testing::temp_dir;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    const OPTIONS_REPLY: &str = r#"{"game": "Pokemon Emerald", "groups": [
 {"name": "Game Options", "collapsed": false, "options": [
  {"key": "progression_balancing", "name": "Progression Balancing", "description": "", "type": "range", "min": 0, "max": 99,
   "named": [{"label": "Normal", "value": 50}], "default": 50},
  {"key": "goal", "name": "Goal", "description": "What you need to do.", "type": "choice",
   "choices": [{"value": "champion", "label": "Champion"}, {"value": "norman", "label": "Norman"}], "default": "champion"},
  {"key": "death_link", "name": "Death Link", "description": "", "type": "toggle", "default": false},
  {"key": "easter_egg", "name": "Easter Egg", "description": "", "type": "text", "choices": [], "default": "EMERALD SECRET"}]},
 {"name": "Item & Location Options", "collapsed": true, "options": [
  {"key": "seed", "name": "Seed", "description": "", "type": "range", "min": 1, "max": 9,
   "named": [{"label": "Random", "value": "random"}], "default": "random"},
  {"key": "remove_roadblocks", "name": "Remove Roadblocks", "description": "", "type": "set",
   "keys": ["Lilycove City Wailmer", "Route 110 Aqua Grunts"], "default": []},
  {"key": "start_inventory", "name": "Start Inventory", "description": "", "type": "dict",
   "keys": ["Potion", "Antidote"], "min": null, "max": 10000, "default": {}}]}]}"#;

    type Calls = Arc<Mutex<Vec<(Vec<String>, Option<Vec<u8>>)>>>;

    /// A catalog whose runner records each call and answers with `reply`.
    fn fake_catalog(reply: &'static str, calls: Calls) -> Catalog {
        let run: CatalogRun = Arc::new(move |arguments, input| {
            calls.lock().unwrap().push((arguments, input));
            Box::pin(async move { Ok(reply.as_bytes().to_vec()) })
        });
        Catalog::new(run)
    }

    #[tokio::test]
    async fn decodes_options_including_string_defaults() {
        let catalog = fake_catalog(OPTIONS_REPLY, Calls::default());
        let options = catalog.options("Pokemon Emerald").await.unwrap();
        let names: Vec<&str> = options.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Game Options", "Item & Location Options"]);
        let goal = &options.groups[0].options[1];
        assert!(goal.kind == crate::api::OptionKind::Choice);
        assert_eq!(goal.default, Value::String("champion".into()));
        assert_eq!(goal.choices.as_ref().map(Vec::len), Some(2));
        assert_eq!(options.groups[0].options[2].default, Value::Bool(false));
        let seed = &options.groups[1].options[0];
        assert!(seed.kind == crate::api::OptionKind::Range);
        assert_eq!((seed.min, seed.max), (Some(1), Some(9)));
        assert_eq!(seed.default, Value::String("random".into()));
        let named = seed.named.as_ref().unwrap();
        assert_eq!(named[0].label, "Random");
        assert_eq!(named[0].value, Value::String("random".into()));
        let roadblocks = &options.groups[1].options[1];
        assert!(roadblocks.kind == crate::api::OptionKind::Set);
        assert_eq!(roadblocks.keys.as_ref().map(Vec::len), Some(2));
        let start = &options.groups[1].options[2];
        assert!(start.kind == crate::api::OptionKind::Dict);
        assert_eq!((start.min, start.max), (None, Some(10000)));
        assert_eq!(start.default, serde_json::json!({}));
    }

    #[tokio::test]
    async fn error_replies_become_rejections() {
        let catalog = fake_catalog(
            r#"{"error": "A player name can be at most 16 characters."}"#,
            Calls::default(),
        );
        let name = "x".repeat(17);
        assert_eq!(
            catalog.player_file("G", &name, &Map::new()).await,
            Err(CatalogError::Rejected(
                "A player name can be at most 16 characters.".into()
            ))
        );
        let nonsense = fake_catalog("nonsense", Calls::default());
        assert!(matches!(
            nonsense.games(None).await.map(|r| r.games),
            Err(CatalogError::Failed(_))
        ));
    }

    #[tokio::test]
    async fn player_file_sends_the_request_on_stdin() {
        let calls = Calls::default();
        let catalog = fake_catalog(r#"{"yaml": "name: Bridge\n"}"#, calls.clone());
        let mut options = Map::new();
        options.insert("goal".into(), Value::String("norman".into()));
        let yaml = catalog
            .player_file("Pokemon Emerald", "Bridge", &options)
            .await
            .unwrap();
        assert_eq!(yaml, "name: Bridge\n");
        let calls = calls.lock().unwrap();
        let (arguments, input) = &calls[0];
        assert_eq!(arguments, &["write".to_string()]);
        let sent: Value = serde_json::from_slice(input.as_ref().unwrap()).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({"game": "Pokemon Emerald", "name": "Bridge", "options": {"goal": "norman"}})
        );
    }

    #[tokio::test]
    async fn game_list_is_cached_per_version_file() {
        let dir = temp_dir("catalog-cache");
        let file = dir.join("0.6.9/games.json");
        let calls = Calls::default();
        let reply = r#"{"version": "0.6.9", "games": ["A Link to the Past", "Pokemon Emerald"],
            "world_versions": {"A Link to the Past": "0.0.0", "Pokemon Emerald": "2.4.1"}}"#;
        let expected = vec![
            "A Link to the Past".to_string(),
            "Pokemon Emerald".to_string(),
        ];
        assert_eq!(
            fake_catalog(reply, calls.clone())
                .games(Some(&file))
                .await
                .unwrap()
                .games,
            expected
        );
        assert_eq!(
            fake_catalog(reply, calls.clone())
                .games(Some(&file))
                .await
                .unwrap()
                .games,
            expected
        );
        assert_eq!(calls.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // recipes:
    #[tokio::test]
    async fn game_list_carries_world_versions() {
        let dir = temp_dir("catalog-world-versions");
        let file = dir.join("games.json");
        let calls = Calls::default();
        let reply = r#"{"version": "0.6.9", "games": ["Stardew Valley"], "world_versions": {"Stardew Valley": "7.4.25"}}"#;
        let games = fake_catalog(reply, calls.clone())
            .games(Some(&file))
            .await
            .unwrap();
        assert_eq!(games.world_versions["Stardew Valley"], "7.4.25");
        assert_eq!(calls.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_archipelago_version_without_python() {
        let dir = temp_dir("catalog-version");
        std::fs::write(
            dir.join("Utils.py"),
            "import x\n\n__version__ = \"0.6.9\"\nversion_tuple = 1\n",
        )
        .unwrap();
        let mut config = HelperConfig {
            executable: PathBuf::from("/bin/sh"),
            arguments: vec![],
            working_directory: dir.clone(),
            environment: Default::default(),
        };
        config
            .environment
            .insert("PYTHONPATH".into(), dir.to_string_lossy().into_owned());
        assert_eq!(archipelago_version(&config).as_deref(), Some("0.6.9"));
        config.environment.clear();
        assert_eq!(archipelago_version(&config), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same script for each OS: `sh -c` on unix, `cmd /C` on Windows.
    #[allow(unused_variables)] // each OS uses one of the two scripts
    fn shell(unix: &str, windows: &str, dir: &std::path::Path) -> HelperConfig {
        #[cfg(unix)]
        let (executable, flag, script) = ("/bin/sh", "-c", unix);
        #[cfg(windows)]
        let (executable, flag, script) = ("cmd", "/C", windows);
        HelperConfig {
            executable: PathBuf::from(executable),
            arguments: vec![flag.to_string(), script.to_string()],
            working_directory: dir.to_path_buf(),
            environment: std::env::vars().collect(),
        }
    }

    /// A child that fills stderr past the pipe buffer before writing stdout must not stall.
    #[cfg(unix)]
    #[tokio::test]
    async fn run_once_drains_stderr_while_reading_stdout() {
        let dir = temp_dir("catalog-pipes");
        let chatty = shell(
            "head -c 200000 /dev/zero | tr '\\0' x >&2; echo ok",
            "",
            &dir,
        );
        let out = tokio::time::timeout(
            Duration::from_secs(10),
            run_once(&chatty, &[], None, Duration::from_secs(60)),
        )
        .await
        .expect("run_once stalled on a full stderr pipe");
        assert_eq!(String::from_utf8_lossy(&out.unwrap()).trim_end(), "ok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_once_feeds_stdin_and_reports_failures() {
        let dir = temp_dir("catalog-run");
        let echo = shell("cat; echo noise >&2", "findstr .* & echo noise 1>&2", &dir);
        let out = run_once(&echo, &[], Some(b"hello"), Duration::from_secs(30))
            .await
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim_end(), "hello");

        let failing = shell("echo boom >&2; exit 3", "echo boom 1>&2 & exit /b 3", &dir);
        let Err(CatalogError::Failed(detail)) = run_once(
            &failing,
            &["games".to_string()],
            None,
            Duration::from_secs(30),
        )
        .await
        else {
            panic!("expected a failure");
        };
        assert!(
            detail.contains("exited 3") && detail.contains("boom"),
            "{detail}"
        );

        // A cancelled request stops the process instead of waiting it out.
        let slow = shell("sleep 30", "ping -n 31 127.0.0.1 > nul", &dir);
        let started = std::time::Instant::now();
        let request =
            tokio::spawn(async move { run_once(&slow, &[], None, Duration::from_secs(120)).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(started.elapsed() < Duration::from_secs(10));

        let hung = shell("sleep 30", "ping -n 31 127.0.0.1 > nul", &dir);
        let timed_out = run_once(&hung, &[], None, Duration::from_millis(200)).await;
        assert!(matches!(timed_out, Err(CatalogError::Failed(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn name_rules() {
        assert_eq!(player_name_problem("Bridge"), None);
        assert_eq!(player_name_problem(&"x".repeat(16)), None);
        let thumbs = "\u{1F44D}\u{1F3FD}"; // two code points each
        assert_eq!(player_name_problem(&thumbs.repeat(8)), None); // 16 code points
        assert!(player_name_problem(&thumbs.repeat(9)).is_some());
        let bad = [
            "",
            "  ",
            " Bridge",
            "Bridge\n",
            &"x".repeat(17),
            "Archipelago",
            "Ash{number}",
            "50%",
        ];
        for name in bad {
            assert!(player_name_problem(name).is_some(), "{name}");
        }
    }

    #[test]
    fn layout_puts_the_first_groups_leading_options_first() {
        let groups: GameOptions = serde_json::from_str(OPTIONS_REPLY).unwrap();
        let (common, more) = split_options(&groups.groups);
        let keys: Vec<&str> = common.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, ["goal", "death_link", "easter_egg"]); // generic Archipelago options move to More
        let names: Vec<&str> = more.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Game Options", "Item & Location Options"]);
        let more_keys: Vec<&str> = more[0].options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(more_keys, ["progression_balancing"]);

        let many = GameOptionGroup {
            name: "G".into(),
            collapsed: false,
            options: (0..12)
                .map(|i| GameOption {
                    key: format!("o{i}"),
                    name: "O".into(),
                    description: String::new(),
                    kind: crate::api::OptionKind::Toggle,
                    default: Value::Bool(false),
                    choices: None,
                    min: None,
                    max: None,
                    named: None,
                    keys: None,
                })
                .collect(),
        };
        let (common, more) = split_options(&[many]);
        assert_eq!(common.len(), 8);
        assert_eq!(more[0].options.len(), 4);
    }

    #[test]
    fn only_changed_options_are_written() {
        let groups: GameOptions = serde_json::from_str(OPTIONS_REPLY).unwrap();
        let mut values = Map::new();
        values.insert("goal".into(), Value::String("norman".into()));
        values.insert("death_link".into(), Value::Bool(false));
        values.insert("seed".into(), Value::from(3));
        values.insert("unknown".into(), Value::from(1));
        values.insert("remove_roadblocks".into(), serde_json::json!([]));
        values.insert("start_inventory".into(), serde_json::json!({"Potion": 3}));
        let changed = changed_options(&values, &groups.groups);
        let mut expected = Map::new();
        expected.insert("goal".into(), Value::String("norman".into()));
        expected.insert("seed".into(), Value::from(3));
        expected.insert("start_inventory".into(), serde_json::json!({"Potion": 3}));
        assert_eq!(changed, expected);
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(
            player_file_name("Bridge", "Pokemon Emerald"),
            "Bridge - Pokemon Emerald.yaml"
        );
        assert_eq!(
            player_file_name("a/b:c", "Jak and Daxter: The Precursor Legacy"),
            "abc - Jak and Daxter The Precursor Legacy.yaml"
        );
    }
    /// The real catalog.py on the dev checkout (`mise run setup`); skipped without it.
    #[tokio::test]
    async fn lists_games_through_the_dev_helper() {
        let inherited: BTreeMap<String, String> = std::env::vars().collect();
        let Some(config) =
            HelperConfig::development(Os::current(), &HelperConfig::repo_root(), &inherited)
        else {
            eprintln!("skipped: helper/.dev not set up (run mise run setup)");
            return;
        };
        let config = config.running("catalog.py");
        let run: CatalogRun = Arc::new(move |arguments, input| {
            let config = config.clone();
            Box::pin(async move {
                run_once(
                    &config,
                    &arguments,
                    input.as_deref(),
                    Duration::from_secs(120),
                )
                .await
            })
        });
        let catalog = Catalog::new(run);
        assert!(
            catalog
                .games(None)
                .await
                .unwrap()
                .games
                .contains(&"Pokemon Emerald".to_string())
        );
        let options = catalog.options("Pokemon Emerald").await.unwrap();
        assert!(
            options
                .groups
                .iter()
                .flat_map(|g| &g.options)
                .any(|o| { o.key == "goal" && o.kind == crate::api::OptionKind::Choice })
        );
        assert!(options.groups.iter().flat_map(|g| &g.options).any(|o| {
            o.key == "start_inventory"
                && o.kind == crate::api::OptionKind::Dict
                && o.keys
                    .as_ref()
                    .is_some_and(|k| k.contains(&"Potion".to_string()))
        }));
        let player = serde_json::json!({"goal": "norman", "remove_roadblocks": ["Lilycove City Wailmer"],
            "start_inventory": {"Potion": 3}});
        let yaml = catalog
            .player_file("Pokemon Emerald", "Bridge", player.as_object().unwrap())
            .await
            .unwrap();
        assert!(yaml.contains("goal: norman") && yaml.contains("name: Bridge"));
        assert!(yaml.contains("- Lilycove City Wailmer") && yaml.contains("Potion: 3"));
        assert_eq!(
            catalog
                .player_file("Pokemon Emerald", &"x".repeat(17), &Map::new())
                .await,
            Err(CatalogError::Rejected(
                "A player name can be at most 16 characters.".to_string()
            ))
        );
    }
}
