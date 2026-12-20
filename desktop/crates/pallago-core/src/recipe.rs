//! PC game recipes: one JSON file per game in `recipes/` at the repository root, built into the
//! app. A recipe is data, never code: it can only unpack checked downloads, copy files and write
//! small text files inside two folders (the game's and Pallago's own for the recipe), then start
//! one program. `parse` refuses anything else, so reviewing a recipe means reading it.
//! The design: docs/superpowers/specs/2026-12-14-pc-game-recipes-design.md.

use crate::community::{release_repo, version_key};
use crate::seams::Os;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FORMAT: u32 = 1;
/// The largest file a recipe downloads (community games keep their 64 MiB).
pub const MAX_RECIPE_DOWNLOAD: u64 = 256 * 1024 * 1024;

/// The recipes shipped with this build.
pub const BUNDLED: &[&str] = &[include_str!("../../../../recipes/stardew-valley.json")];

// ---------- The file as written ----------

/// A value for every OS, or one per OS; a missing OS means the recipe doesn't support it.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum PerOs<T> {
    All(T),
    Each(Each<T>),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Each<T> {
    macos: Option<T>,
    windows: Option<T>,
    linux: Option<T>,
}

impl<T: Clone> PerOs<T> {
    fn values(&self) -> Vec<&T> {
        match self {
            PerOs::All(v) => vec![v],
            PerOs::Each(e) => [&e.macos, &e.windows, &e.linux]
                .into_iter()
                .flatten()
                .collect(),
        }
    }

    fn get(&self, os: Os) -> Option<T> {
        match self {
            PerOs::All(v) => Some(v.clone()),
            PerOs::Each(e) => match os {
                Os::MacOs => e.macos.clone(),
                Os::Windows => e.windows.clone(),
                Os::Linux => e.linux.clone(),
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipe {
    format: u32,
    id: String,
    game: String,
    world: String,
    find: RawFind,
    #[serde(default)]
    loader: Option<RawLoader>,
    downloads: BTreeMap<String, RawDownload>,
    steps: Vec<RawStep>,
    #[serde(default)]
    undo_run: Option<RawRun>,
    /// Game-folder files the official installer is known to replace or delete.
    #[serde(default)]
    protect: Option<PerOs<Vec<String>>>,
    // runfix-setup:
    /// Game-folder folders the loader and the game fill with files setup is known to cause.
    #[serde(default)]
    owns: Option<RawOwns>,
    launch: RawLaunch,
    connect: RawConnect,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFind {
    steam_app: Option<u32>,
    marker: PerOs<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLoader {
    version_file: PerOs<String>,
    minimum: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDownload {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    #[serde(rename = "do")]
    kind: String,
    /// "loader" for the mod loader's steps; the rest set up the game's Archipelago mod.
    part: Option<String>,
    /// The OSes the step runs on; all when absent.
    only: Option<Vec<String>>,
    from: Option<String>,
    inner: Option<PerOs<String>>,
    into: Option<PerOs<String>>,
    source: Option<PerOs<String>>,
    to: Option<PerOs<String>>,
    text: Option<String>,
    program: Option<PerOs<String>>,
    #[serde(default)]
    args: Option<PerOs<Vec<String>>>,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRun {
    program: PerOs<String>,
    #[serde(default)]
    args: Option<PerOs<Vec<String>>>,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLaunch {
    program: PerOs<String>,
    #[serde(default)]
    args: Option<PerOs<Vec<String>>>,
}

// runfix-setup:
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOwns {
    folders: PerOs<Vec<String>>,
    /// What Remove's confirmation says these folders hold, in plain words.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConnect {
    how: String,
    #[serde(default)]
    note: String,
}

// ---------- The recipe as Pallago carries it out ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Root {
    /// The located game folder.
    Game,
    /// Pallago's own folder for this recipe, `<app data>/recipes/<id>/`.
    Data,
}

/// A checked path under one of the two roots: relative, '/'-separated, no "." or "..".
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    pub root: Root,
    /// "" for the root itself.
    pub path: String,
}

impl Place {
    /// "game:Contents/MacOS/x", as recipes write it.
    pub fn show(&self) -> String {
        let root = match self.root {
            Root::Game => "game",
            Root::Data => "data",
        };
        format!("{root}:{}", self.path)
    }

    /// A checked relative path below this one.
    pub fn join(&self, rel: &str) -> Place {
        let path = match (self.path.as_str(), rel) {
            ("", r) => r.to_string(),
            (p, "") => p.to_string(),
            (p, r) => format!("{p}/{r}"),
        };
        Place {
            root: self.root,
            path,
        }
    }

    /// Whether `self` is `folder` or inside it.
    pub fn is_in(&self, folder: &Place) -> bool {
        self.root == folder.root
            && (folder.path.is_empty()
                || self.path == folder.path
                || self.path.starts_with(&format!("{}/", folder.path)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// A program from one of the recipe's own downloads, unpacked under `data:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub program: Place,
    /// Templates with {game} and {data} only.
    pub args: Vec<String>,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Extract a download, or one zip inside it (`inner`), into `into`.
    Unpack {
        from: String,
        inner: Option<String>,
        into: Place,
    },
    /// Copy a file, keeping its permissions.
    Copy { from: Place, to: Place },
    /// A text file from a template. With room details in it, it is written when the game starts.
    Write { to: Place, text: String },
    /// Start a program from a download, wait for it, and check its exit code.
    Run(Run),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// The mod loader. A loader the player installed themselves is used as it is.
    Loader,
    /// The game's Archipelago mod.
    Mod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub action: Action,
    pub part: Part,
}

/// How to tell the version of a mod loader the player installed themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoaderCheck {
    /// A .NET assembly whose ProductVersion is the loader's version.
    pub version_file: Place,
    /// The oldest version the mod works with.
    pub minimum: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connect {
    /// Pallago shows the room's details to type into the game.
    Manual,
    /// A `write` step carries them.
    File,
    /// They are in the launch arguments.
    Args,
}

/// A valid recipe, resolved for one OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub id: String,
    /// Archipelago's exact game name.
    pub game: String,
    /// Which world versions it works with, like "7.*".
    pub world: String,
    pub steam_app: Option<u32>,
    /// A file that must exist in the game folder.
    pub marker: String,
    pub loader: Option<LoaderCheck>,
    pub downloads: BTreeMap<String, Download>,
    pub steps: Vec<Step>,
    /// Run by Remove to undo the recipe's own runs.
    pub undo_run: Option<Run>,
    /// Files in the game folder, relative to it, that the recipe's runs are known to replace or
    /// delete: kept before the first run and put back exactly after `undo_run`.
    pub protect: Vec<String>,
    // runfix-setup:
    /// Folders in the game folder, relative to it, whose files that weren't there before setup
    /// Remove deletes without asking: the loader's bundled mods, files the game made as it ran.
    pub owns: Vec<String>,
    /// What those folders hold, for Remove's confirmation.
    pub owns_note: String,
    pub program: Place,
    pub args: Vec<String>,
    pub connect: Connect,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipeError {
    /// The recipe breaks the format; the sentence says where.
    Invalid(String),
    /// Valid, but it has no value for this OS.
    Unsupported,
}

/// The names `{…}` templates may use.
pub const TEMPLATE_NAMES: [&str; 5] = ["address", "slot", "password", "data", "game"];
/// What a `run`'s arguments may name: never the room's details.
const RUN_NAMES: [&str; 2] = ["data", "game"];
/// A run's timeout when the recipe gives none, and the longest it may give.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(300);
const RUN_TIMEOUT_MAX: u64 = 1800;

const OSES: [Os; 3] = [Os::MacOs, Os::Windows, Os::Linux];

/// Reads and checks a recipe, then resolves it for `os`. Every OS's values are checked, so a
/// recipe that is bad anywhere is refused everywhere.
pub fn parse(text: &str, os: Os) -> Result<Recipe, RecipeError> {
    let raw: RawRecipe = serde_json::from_str(text)
        .map_err(|e| RecipeError::Invalid(format!("not a recipe: {e}")))?;
    check(&raw).map_err(RecipeError::Invalid)?;
    resolve(raw, os)
}

fn check(raw: &RawRecipe) -> Result<(), String> {
    if raw.format != FORMAT {
        return Err(format!("format {} isn't {FORMAT}", raw.format));
    }
    let id_ok = !raw.id.is_empty()
        && raw
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !id_ok {
        return Err(format!(
            "id {:?} must be lowercase letters, digits and -",
            raw.id
        ));
    }
    if raw.game.trim().is_empty() {
        return Err("game is empty".into());
    }
    check_world(&raw.world)?;
    for marker in raw.find.marker.values() {
        check_rel(marker, false).map_err(|e| format!("marker: {e}"))?;
    }
    if let Some(loader) = &raw.loader {
        for file in loader.version_file.values() {
            to_place(file, false).map_err(|e| format!("loader version_file: {e}"))?;
        }
        if version_key(&loader.minimum).is_empty() {
            return Err(format!(
                "loader minimum {:?} isn't a version",
                loader.minimum
            ));
        }
    }
    for (name, d) in &raw.downloads {
        if release_repo(&d.url).is_none() {
            return Err(format!(
                "download {name} isn't an https GitHub release file"
            ));
        }
        if d.size == 0 || d.size > MAX_RECIPE_DOWNLOAD {
            return Err(format!("download {name}'s size must be 1 to 256 MiB"));
        }
        let hex = d.sha256.len() == 64
            && d.sha256
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        if !hex {
            return Err(format!(
                "download {name}'s sha256 must be 64 lowercase hex digits"
            ));
        }
    }
    // Where each OS's unpack steps put downloads under data:, so far: runs must start from there.
    let mut unpacked: Vec<(Os, Place)> = Vec::new();
    // Every destination, by step number, for check_data_destinations.
    let mut written: Vec<(usize, String)> = Vec::new();
    for (n, step) in raw.steps.iter().enumerate() {
        let n = n + 1;
        let at = |what: &str| format!("step {n} {what}");
        match step.part.as_deref() {
            None | Some("loader") | Some("mod") => {}
            Some(other) => return Err(format!("step {n} part {other:?} isn't loader or mod")),
        }
        for os in step.only.iter().flatten() {
            if os_named(os).is_none() {
                return Err(format!(
                    "step {n} only: {os:?} isn't macos, windows or linux"
                ));
            }
        }
        let runs_on = |os: Os| {
            step.only
                .as_ref()
                .is_none_or(|only| only.iter().any(|o| os_named(o) == Some(os)))
        };
        let fields: &[(&str, bool)] = &[
            ("from", step.from.is_some()),
            ("inner", step.inner.is_some()),
            ("into", step.into.is_some()),
            ("source", step.source.is_some()),
            ("to", step.to.is_some()),
            ("text", step.text.is_some()),
            ("program", step.program.is_some()),
            ("args", step.args.is_some()),
            ("timeout", step.timeout.is_some()),
        ];
        let allowed: &[&str] = match step.kind.as_str() {
            "unpack" => &["from", "inner", "into"],
            "copy" => &["source", "to"],
            "write" => &["to", "text"],
            "run" => &["program", "args", "timeout"],
            other => {
                return Err(format!(
                    "step {n}: {other:?} isn't unpack, copy, write or run"
                ));
            }
        };
        let needed: &[&str] = match step.kind.as_str() {
            "unpack" => &["from", "into"],
            "copy" => &["source", "to"],
            "write" => &["to", "text"],
            _ => &["program"],
        };
        for (field, present) in fields {
            if *present && !allowed.contains(field) {
                return Err(at(&format!("can't have {field}")));
            }
            if !*present && needed.contains(field) {
                return Err(at(&format!("needs {field}")));
            }
        }
        match step.kind.as_str() {
            "unpack" => {
                let from = step.from.as_deref().unwrap_or_default();
                if !raw.downloads.contains_key(from) {
                    return Err(format!("step {n} unpacks {from}, which isn't a download"));
                }
                for inner in step.inner.iter().flat_map(|i| i.values()) {
                    check_rel(inner, false).map_err(|e| at(&format!("inner: {e}")))?;
                }
                for os in OSES.into_iter().filter(|os| runs_on(*os)) {
                    if let Some(into) = step.into.as_ref().and_then(|i| i.get(os)) {
                        let place = to_place(&into, true).map_err(|e| at(&format!("into: {e}")))?;
                        if place.root == Root::Data {
                            unpacked.push((os, place));
                        }
                    }
                }
                written.extend(
                    step.into
                        .iter()
                        .flat_map(|i| i.values())
                        .map(|v| (n, v.clone())),
                );
                for into in step.into.iter().flat_map(|i| i.values()) {
                    to_place(into, true).map_err(|e| at(&format!("into: {e}")))?;
                }
            }
            "copy" => {
                for v in step.source.iter().flat_map(|v| v.values()) {
                    to_place(v, false).map_err(|e| at(&format!("source: {e}")))?;
                }
                for v in step.to.iter().flat_map(|v| v.values()) {
                    to_place(v, false).map_err(|e| at(&format!("to: {e}")))?;
                }
                written.extend(
                    step.to
                        .iter()
                        .flat_map(|v| v.values())
                        .map(|v| (n, v.clone())),
                );
            }
            "write" => {
                written.extend(
                    step.to
                        .iter()
                        .flat_map(|v| v.values())
                        .map(|v| (n, v.clone())),
                );
                for v in step.to.iter().flat_map(|v| v.values()) {
                    to_place(v, false).map_err(|e| at(&format!("to: {e}")))?;
                }
                check_template(step.text.as_deref().unwrap_or_default(), &TEMPLATE_NAMES)
                    .map_err(|e| at(&format!("text: {e}")))?;
            }
            _ => check_run(
                step.program.as_ref(),
                step.args.as_ref(),
                step.timeout,
                &unpacked,
                runs_on,
            )
            .map_err(|e| at(&e))?,
        }
    }
    check_data_destinations(&written)?;
    if let Some(undo) = &raw.undo_run {
        check_run(
            Some(&undo.program),
            undo.args.as_ref(),
            undo.timeout,
            &unpacked,
            |_| true,
        )
        .map_err(|e| format!("undo_run {e}"))?;
    }
    for path in raw.protect.iter().flat_map(|p| p.values()).flatten() {
        check_rel(path, false).map_err(|e| format!("protect: {e}"))?;
    }
    // runfix-setup:
    for path in raw.owns.iter().flat_map(|o| o.folders.values()).flatten() {
        check_rel(path, false).map_err(|e| format!("owns: {e}"))?;
    }
    for program in raw.launch.program.values() {
        to_place(program, false).map_err(|e| format!("launch program: {e}"))?;
    }
    for arg in raw.launch.args.iter().flat_map(|a| a.values()).flatten() {
        check_template(arg, &TEMPLATE_NAMES).map_err(|e| format!("launch args: {e}"))?;
    }
    if !["manual", "file", "args"].contains(&raw.connect.how.as_str()) {
        return Err(format!(
            "connect.how {:?} isn't manual, file or args",
            raw.connect.how
        ));
    }
    Ok(())
}

/// Pallago's own files in `data:`, which no step may write.
const RESERVED: [&str; 5] = [
    "journal.json",
    "journal.json.tmp",
    "fingerprint.json",
    "fingerprint.json.tmp",
    "backup",
];

/// No two steps write the same `data:` file or folder, or one inside the other, so nothing can
/// replace a program a run step starts; and none writes Pallago's own records.
fn check_data_destinations(written: &[(usize, String)]) -> Result<(), String> {
    let data: Vec<(usize, Place)> = written
        .iter()
        .filter_map(|(n, v)| Some((*n, to_place(v, true).ok()?)))
        .filter(|(_, p)| p.root == Root::Data)
        .collect();
    for (n, place) in &data {
        let first = place.path.split('/').next().unwrap_or_default();
        if place.path.is_empty() || RESERVED.contains(&first) {
            return Err(format!(
                "step {n} writes {}, which is pallago's own",
                place.show()
            ));
        }
        for (m, other) in &data {
            if m != n && (place.is_in(other) || other.is_in(place)) {
                return Err(format!(
                    "steps {m} and {n} both write {}; a step's data: files must be its own",
                    place.show()
                ));
            }
        }
    }
    Ok(())
}

/// A run's program must be a file under a `data:` folder an earlier unpack step filled from a
/// pinned download, on every OS the step runs on.
fn check_run(
    program: Option<&PerOs<String>>,
    args: Option<&PerOs<Vec<String>>>,
    timeout: Option<u64>,
    unpacked: &[(Os, Place)],
    runs_on: impl Fn(Os) -> bool,
) -> Result<(), String> {
    let program = program.ok_or("needs program")?;
    for os in OSES.into_iter().filter(|os| runs_on(*os)) {
        let Some(value) = program.get(os) else {
            continue;
        };
        let place = to_place(&value, false).map_err(|e| format!("program: {e}"))?;
        let from_download = unpacked
            .iter()
            .any(|(o, folder)| *o == os && place.is_in(folder) && place != *folder);
        if !from_download {
            return Err(format!(
                "program {value:?} isn't inside a download an earlier step unpacked under data:"
            ));
        }
    }
    for arg in args.iter().flat_map(|a| a.values()).flatten() {
        check_template(arg, &RUN_NAMES).map_err(|e| format!("args: {e}"))?;
    }
    if timeout.is_some_and(|t| t == 0 || t > RUN_TIMEOUT_MAX) {
        return Err(format!("timeout must be 1 to {RUN_TIMEOUT_MAX} seconds"));
    }
    Ok(())
}

fn resolve(raw: RawRecipe, os: Os) -> Result<Recipe, RecipeError> {
    let unsupported = || RecipeError::Unsupported;
    // Values were checked above, so to_place can't fail here.
    let place = |v: &PerOs<String>, root: bool| -> Result<Place, RecipeError> {
        to_place(&v.get(os).ok_or_else(unsupported)?, root).map_err(RecipeError::Invalid)
    };
    let args = |a: &Option<PerOs<Vec<String>>>| -> Result<Vec<String>, RecipeError> {
        match a {
            None => Ok(Vec::new()),
            Some(a) => a.get(os).ok_or_else(unsupported),
        }
    };
    let run = |program: &PerOs<String>, a: &Option<PerOs<Vec<String>>>, timeout: Option<u64>| {
        Ok::<Run, RecipeError>(Run {
            program: place(program, false)?,
            args: args(a)?,
            timeout: timeout.map_or(RUN_TIMEOUT, Duration::from_secs),
        })
    };
    let mut steps = Vec::new();
    for step in &raw.steps {
        let runs_here = step
            .only
            .as_ref()
            .is_none_or(|only| only.iter().any(|o| os_named(o) == Some(os)));
        if !runs_here {
            continue;
        }
        let need = |v: &Option<PerOs<String>>| v.clone().ok_or_else(unsupported);
        let action = match step.kind.as_str() {
            "unpack" => Action::Unpack {
                from: step.from.clone().unwrap_or_default(),
                inner: match &step.inner {
                    Some(inner) => Some(inner.get(os).ok_or_else(unsupported)?),
                    None => None,
                },
                into: place(&need(&step.into)?, true)?,
            },
            "copy" => Action::Copy {
                from: place(&need(&step.source)?, false)?,
                to: place(&need(&step.to)?, false)?,
            },
            "write" => Action::Write {
                to: place(&need(&step.to)?, false)?,
                text: step.text.clone().unwrap_or_default(),
            },
            _ => Action::Run(run(&need(&step.program)?, &step.args, step.timeout)?),
        };
        let part = match step.part.as_deref() {
            Some("loader") => Part::Loader,
            _ => Part::Mod,
        };
        steps.push(Step { action, part });
    }
    Ok(Recipe {
        marker: raw.find.marker.get(os).ok_or_else(unsupported)?,
        loader: match &raw.loader {
            None => None,
            Some(l) => Some(LoaderCheck {
                version_file: place(&l.version_file, false)?,
                minimum: l.minimum.clone(),
            }),
        },
        undo_run: match &raw.undo_run {
            None => None,
            Some(u) => Some(run(&u.program, &u.args, u.timeout)?),
        },
        protect: match &raw.protect {
            None => Vec::new(),
            Some(p) => p.get(os).ok_or_else(unsupported)?,
        },
        // runfix-setup:
        owns: match &raw.owns {
            None => Vec::new(),
            Some(o) => o.folders.get(os).ok_or_else(unsupported)?,
        },
        owns_note: raw
            .owns
            .as_ref()
            .map(|o| o.note.clone())
            .unwrap_or_default(),
        program: place(&raw.launch.program, false)?,
        args: args(&raw.launch.args)?,
        connect: match raw.connect.how.as_str() {
            "manual" => Connect::Manual,
            "file" => Connect::File,
            _ => Connect::Args,
        },
        id: raw.id,
        game: raw.game,
        world: raw.world,
        steam_app: raw.find.steam_app,
        downloads: raw
            .downloads
            .into_iter()
            .map(|(name, d)| {
                let d = Download {
                    url: d.url,
                    size: d.size,
                    sha256: d.sha256,
                };
                (name, d)
            })
            .collect(),
        steps,
        note: raw.connect.note,
    })
}

/// A relative path as recipes and archives write it: '/'-separated, no empty, "." or ".."
/// parts, nothing a Windows or Unix path could read as a root, a drive or a stream. "" only
/// when `may_be_empty`.
pub fn check_rel(path: &str, may_be_empty: bool) -> Result<(), String> {
    if path.is_empty() {
        return if may_be_empty {
            Ok(())
        } else {
            Err("the path is empty".into())
        };
    }
    if path.contains(['\\', ':', '\0']) {
        return Err(format!("{path:?} has a \\, : or NUL"));
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("{path:?} isn't a plain relative path"));
        }
        // Windows drops trailing dots and spaces, so "a." would name "a".
        if part.ends_with(['.', ' ']) {
            return Err(format!("{path:?} has a part ending in a dot or space"));
        }
        // Windows opens a device for these names, with any extension.
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        if device {
            return Err(format!("{path:?} names a Windows device"));
        }
    }
    Ok(())
}

fn os_named(name: &str) -> Option<Os> {
    match name {
        "macos" => Some(Os::MacOs),
        "windows" => Some(Os::Windows),
        "linux" => Some(Os::Linux),
        _ => None,
    }
}

/// "game:x/y" or "data:x/y" into a Place.
fn to_place(value: &str, may_be_root: bool) -> Result<Place, String> {
    let (root, path) = if let Some(path) = value.strip_prefix("game:") {
        (Root::Game, path)
    } else if let Some(path) = value.strip_prefix("data:") {
        (Root::Data, path)
    } else {
        return Err(format!("{value:?} must start with game: or data:"));
    };
    check_rel(path, may_be_root)?;
    Ok(Place {
        root,
        path: path.to_string(),
    })
}

/// Numbers separated by dots, the last part possibly "*": "7.*", "7.4.25", "*".
fn check_world(world: &str) -> Result<(), String> {
    let parts: Vec<&str> = world.split('.').collect();
    let ok = parts.iter().enumerate().all(|(i, p)| {
        (*p == "*" && i == parts.len() - 1)
            || (!p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    });
    if ok {
        Ok(())
    } else {
        Err(format!("world {world:?} must look like 7.* or 7.4.25"))
    }
}

/// Whether a world version, like "7.4.25", is one the recipe's `world` covers.
pub fn world_matches(pattern: &str, version: &str) -> bool {
    let have: Vec<&str> = version.trim().split('.').collect();
    let want: Vec<&str> = pattern.split('.').collect();
    for (i, w) in want.iter().enumerate() {
        if *w == "*" {
            return true;
        }
        match have.get(i) {
            Some(h) if h.parse::<u64>().ok() == w.parse::<u64>().ok() => {}
            _ => return false,
        }
    }
    have.len() == want.len()
}

/// Every `{name}` must be one of `names`; `{{` and `}}` stand for a brace.
fn check_template(text: &str, names: &[&str]) -> Result<(), String> {
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let after = &rest[at + 1..];
        if rest[at..].starts_with("{{") || rest[at..].starts_with("}}") {
            rest = &after[1..];
            continue;
        }
        if rest.as_bytes()[at] == b'}' {
            return Err(format!("{text:?} has a stray }}"));
        }
        let close = after
            .find('}')
            .ok_or_else(|| format!("{text:?} has an unclosed {{"))?;
        let name = &after[..close];
        if !names.contains(&name) {
            return Err(format!("{{{name}}} isn't one of {names:?}"));
        }
        rest = &after[close + 1..];
    }
    Ok(())
}

/// Whether a checked template names the room's address, slot or password.
pub fn uses_room(text: &str) -> bool {
    let with = |v: &str| {
        let values = ["address", "slot", "password"].map(|k| (k, v.to_string()));
        fill(text, &BTreeMap::from(values))
    };
    with("a") != with("b")
}

/// Fills a checked template; a name without a value is left empty.
pub fn fill(text: &str, values: &BTreeMap<&str, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
        } else if let Some(close) = tail.find('}').filter(|_| tail.starts_with('{')) {
            out.push_str(values.get(&tail[1..close]).map_or("", |v| v.as_str()));
            rest = &tail[close + 1..];
        } else {
            out.push_str(&tail[..1]);
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The bundled recipe with this id, for this OS.
pub fn bundled(id: &str, os: Os) -> Option<Result<Recipe, RecipeError>> {
    BUNDLED
        .iter()
        .map(|text| (text, parse(text, os)))
        .find(|(text, parsed)| match parsed {
            Ok(r) => r.id == id,
            // An unsupported recipe still has its id; read it plainly.
            Err(_) => serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(|i| i == id))
                .unwrap_or(false),
        })
        .map(|(_, parsed)| parsed)
}

/// The id and game of every bundled recipe, valid or not.
pub fn bundled_names() -> Vec<(String, String)> {
    BUNDLED
        .iter()
        .filter_map(|text| {
            let v: serde_json::Value = serde_json::from_str(text).ok()?;
            Some((
                v.get("id")?.as_str()?.to_string(),
                v.get("game")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// The SHA-256 of a bundled recipe's text, so a journal knows which recipe set it up.
pub fn bundled_hash(id: &str) -> Option<String> {
    BUNDLED
        .iter()
        .find(|text| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(|i| i == id))
                .unwrap_or(false)
        })
        .map(|text| crate::community::sha256_hex(text.as_bytes()))
}

// ---------- Finding the game ----------

/// The game folder holds the marker as a plain file (not through a link).
pub fn has_marker(folder: &Path, marker: &str) -> bool {
    let mut path = folder.to_path_buf();
    for part in marker.split('/') {
        path.push(part);
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return false;
        }
    }
    fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
}

/// Steam's own folders on this OS, where `steamapps/libraryfolders.vdf` lives.
fn steam_roots(os: Os, home: &Path, env: &BTreeMap<String, String>) -> Vec<PathBuf> {
    match os {
        Os::MacOs => vec![home.join("Library/Application Support/Steam")],
        Os::Windows => {
            let program_files = env
                .get("ProgramFiles(x86)")
                .cloned()
                .unwrap_or_else(|| r"C:\Program Files (x86)".to_string());
            vec![PathBuf::from(program_files).join("Steam")]
        }
        Os::Linux => vec![
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ],
    }
}

/// The quoted strings on one line of a Valve KeyValues file, unescaped.
fn vdf_strings(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => s.extend(chars.next()),
                '"' => break,
                c => s.push(c),
            }
        }
        out.push(s);
    }
    out
}

/// The value of the first `"key" "value"` line.
fn vdf_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|line| match vdf_strings(line).as_slice() {
            [k, v] if k.eq_ignore_ascii_case(key) => Some(v.clone()),
            _ => None,
        })
}

/// The largest Steam file read; real manifests and library lists are a few KB.
const STEAM_FILE_LIMIT: u64 = 1024 * 1024;

/// A Steam file's text, when it is a plain file (not a link) of at most `STEAM_FILE_LIMIT`.
fn read_steam_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > STEAM_FILE_LIMIT {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(STEAM_FILE_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// The most libraries read from one `libraryfolders.vdf`, and directory entries looked at in one
/// `steamapps` folder; past them the scan stops quietly.
const STEAM_MAX_LIBRARIES: usize = 64;
const STEAM_MAX_ENTRIES: usize = 10_000;

/// pc-installed: every app Steam has installed, in every library, with its folders: one pass over
/// `libraryfolders.vdf` and the `appmanifest_<id>.acf` files, and nothing else. Only reads; an
/// unreadable, linked, huge or malformed file is skipped, and so is an app whose folder is gone.
pub fn steam_apps(
    os: Os,
    home: &Path,
    env: &BTreeMap<String, String>,
) -> BTreeMap<u32, Vec<PathBuf>> {
    let mut libraries = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut add = |path: PathBuf| {
        // ~/.steam/steam is usually a link to another Steam folder: read each library once.
        if seen.insert(fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
            libraries.push(path);
        }
    };
    for root in steam_roots(os, home, env) {
        let list = read_steam_file(&root.join("steamapps").join("libraryfolders.vdf"));
        add(root);
        let paths = list
            .iter()
            .flat_map(|text| text.lines())
            .filter_map(|line| match vdf_strings(line).as_slice() {
                [k, v] if k.eq_ignore_ascii_case("path") => Some(PathBuf::from(v)),
                _ => None,
            });
        paths.take(STEAM_MAX_LIBRARIES).for_each(&mut add);
    }
    scan_libraries(libraries, STEAM_MAX_ENTRIES)
}

/// The installed apps in these libraries, looking at no more than `max_entries` in each.
fn scan_libraries(libraries: Vec<PathBuf>, max_entries: usize) -> BTreeMap<u32, Vec<PathBuf>> {
    let mut found: BTreeMap<u32, Vec<PathBuf>> = BTreeMap::new();
    for library in libraries {
        let apps = library.join("steamapps");
        let Ok(entries) = fs::read_dir(&apps) else {
            continue;
        };
        for entry in entries.take(max_entries).flatten() {
            let name = entry.file_name();
            let Some(app) = name
                .to_str()
                .and_then(|n| n.strip_prefix("appmanifest_")?.strip_suffix(".acf"))
                .and_then(|id| id.parse::<u32>().ok())
            else {
                continue;
            };
            let Some(manifest) = read_steam_file(&entry.path()) else {
                continue;
            };
            // Bit 4 is "fully installed"; a first download in progress lacks it.
            let downloading = vdf_value(&manifest, "StateFlags")
                .and_then(|f| f.parse::<u32>().ok())
                .is_some_and(|f| f & 4 == 0);
            let Some(dir) = vdf_value(&manifest, "installdir") else {
                continue;
            };
            if !downloading && check_rel(&dir, false).is_ok() && !dir.contains('/') {
                let folder = apps.join("common").join(dir);
                // A manifest Steam left behind after the folder was deleted.
                if !folder.is_dir() {
                    continue;
                }
                let folders = found.entry(app).or_default();
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
    }
    found
}

/// Where Steam installed this app, in each library that has it.
pub fn find_in_steam(
    os: Os,
    home: &Path,
    env: &BTreeMap<String, String>,
    app: u32,
) -> Vec<PathBuf> {
    steam_apps(os, home, env).remove(&app).unwrap_or_default()
}

/// pc-installed: Archipelago's game name -> the Steam apps that are that game.
const STEAM_GAMES: &str = include_str!("../data/steam-apps.json");

pub fn steam_games() -> BTreeMap<String, Vec<u32>> {
    serde_json::from_str(STEAM_GAMES).expect("data/steam-apps.json is valid")
}

/// Each game found in Steam, by Archipelago's name, with the folder it is installed in.
pub fn installed_in_steam(
    games: &BTreeMap<String, Vec<u32>>,
    apps: &BTreeMap<u32, Vec<PathBuf>>,
) -> BTreeMap<String, String> {
    games
        .iter()
        .filter_map(|(game, ids)| {
            let folder = ids.iter().find_map(|id| apps.get(id)?.first())?;
            Some((game.clone(), folder.to_string_lossy().into_owned()))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::temp_dir;

    pub(crate) const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    /// A small valid recipe with every step kind; `edit` changes its JSON first.
    pub(crate) fn sample(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut v = serde_json::json!({
            "format": 1, "id": "tiny", "game": "Tiny", "world": "1.*",
            "find": { "steam_app": 7, "marker": { "macos": "Tiny.app/x", "windows": "Tiny.exe", "linux": "tiny" } },
            "loader": { "version_file": "game:Loader.dll", "minimum": "1.0" },
            "downloads": { "loader": { "url": "https://github.com/o/r/releases/download/1/l.zip", "size": 10, "sha256": SHA } },
            "steps": [
                { "do": "unpack", "part": "loader", "from": "loader", "inner": "in/install.dat", "into": "data:tool" },
                { "do": "run", "part": "loader", "program": "data:tool/setup", "args": ["--game", "{game}"], "timeout": 60 },
                { "do": "copy", "source": "game:a.json", "to": "game:b.json", "only": ["linux", "macos"] },
                { "do": "write", "to": "data:room.txt", "text": "{{\"address\": \"{address}\"}}" }
            ],
            "undo_run": { "program": "data:tool/setup", "args": ["--undo"] },
            "launch": { "program": "game:run", "args": ["--data", "{data}/x"] },
            "connect": { "how": "manual", "note": "Type them in." }
        });
        edit(&mut v);
        v.to_string()
    }

    fn invalid(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        match parse(&sample(edit), Os::Linux) {
            Err(RecipeError::Invalid(m)) => m,
            other => panic!("expected invalid, got {other:?}"),
        }
    }

    #[test]
    fn every_bundled_recipe_validates_on_every_os() {
        assert!(!BUNDLED.is_empty());
        for text in BUNDLED {
            for os in OSES {
                let recipe = parse(text, os).unwrap_or_else(|e| panic!("{os:?}: {e:?}"));
                assert!(bundled_hash(&recipe.id).is_some());
                assert_eq!(bundled(&recipe.id, os), Some(Ok(recipe.clone())));
            }
        }
    }

    #[test]
    fn stardew_runs_smapis_installer_and_puts_the_mod_in_mods() {
        let mac = bundled("stardew-valley", Os::MacOs).unwrap().unwrap();
        assert_eq!(mac.game, "Stardew Valley");
        assert_eq!(mac.steam_app, Some(413150));
        assert_eq!(mac.marker, "Contents/MacOS/Stardew Valley.dll");
        assert_eq!(mac.program.show(), "game:Contents/MacOS/StardewModdingAPI");
        assert!(mac.args.is_empty());
        assert!(world_matches(&mac.world, "7.4.25"));
        assert!(!world_matches(&mac.world, "8.1.18"));
        let Action::Run(run) = &mac.steps[1].action else {
            panic!()
        };
        assert_eq!(
            run.program.show(),
            "data:smapi/SMAPI 4.5.2 installer/internal/macOS/SMAPI.Installer"
        );
        assert_eq!(
            run.args,
            [
                "--install",
                "--game-path",
                "{game}/Contents/MacOS",
                "--no-prompt"
            ]
        );
        assert!(
            matches!(&mac.steps[2], Step { part: Part::Mod, action: Action::Unpack { into, .. } }
            if into.show() == "game:Contents/MacOS/Mods")
        );
        // Measured on the real macOS run: SMAPI's installer replaces the launcher and rewrites
        // steam_appid.txt, and its uninstaller deletes steam_appid.txt.
        assert_eq!(
            mac.protect,
            [
                "Contents/MacOS/StardewValley",
                "Contents/MacOS/steam_appid.txt"
            ]
        );
        // runfix-setup: measured on the real macOS run: what Remove left that setup caused.
        assert_eq!(
            mac.owns,
            [
                "Contents/MacOS/Mods/ConsoleCommands",
                "Contents/MacOS/Mods/SaveBackup",
                "Contents/MacOS/Mods/StardewArchipelago",
                "Contents/MacOS/save-backups"
            ]
        );
        assert!(mac.owns_note.contains("save"));
        let windows = bundled("stardew-valley", Os::Windows).unwrap().unwrap();
        assert_eq!(windows.program.show(), "game:StardewModdingAPI.exe");
        assert_eq!(
            windows.undo_run.unwrap().args,
            ["--uninstall", "--game-path", "{game}", "--no-prompt"]
        );
    }

    #[test]
    fn the_sample_is_valid_and_only_limits_steps_by_os() {
        let r = parse(&sample(|_| {}), Os::Linux).unwrap();
        assert_eq!(r.marker, "tiny");
        assert_eq!(r.steps.len(), 4);
        assert_eq!(r.connect, Connect::Manual);
        let windows = parse(&sample(|_| {}), Os::Windows).unwrap();
        assert_eq!(
            windows.steps.len(),
            3,
            "the copy step is for Linux and macOS only"
        );
        let Action::Run(run) = &r.steps[1].action else {
            panic!()
        };
        assert_eq!(run.timeout, Duration::from_secs(60));
    }

    #[test]
    fn bad_paths_are_refused() {
        for bad in [
            "game:../x",
            "game:a/../../x",
            "game:/etc/passwd",
            "game:C:/x",
            "game:a\\b",
            "game:a//b",
            "game:./a",
            "game:a.",
            "game:Mods/aux.json",
            "game:NUL",
            "game:com1.txt",
            "data:",
            "home:x",
            "x",
        ] {
            let m = invalid(|v| v["steps"][2]["to"] = bad.into());
            assert!(m.contains("step 3 to"), "{bad}: {m}");
        }
        assert!(invalid(|v| v["launch"]["program"] = "/bin/sh".into()).contains("launch program"));
        assert!(invalid(|v| v["find"]["marker"]["windows"] = "..\\x".into()).contains("marker"));
        assert!(invalid(|v| v["steps"][0]["inner"] = "../x".into()).contains("inner"));
        for bad in ["../x", "/etc/passwd", "", "game:x", "a\\b"] {
            let m = invalid(|v| v["protect"] = serde_json::json!([bad]));
            assert!(m.contains("protect"), "{bad}: {m}");
        }
        let r = parse(
            &sample(|v| v["protect"] = serde_json::json!(["a/launcher"])),
            Os::Linux,
        );
        assert_eq!(r.unwrap().protect, ["a/launcher"]);
        // runfix-setup:
        for bad in ["../x", "/etc/passwd", "", "game:x", "a\\b", "a/../b"] {
            let m = invalid(|v| v["owns"] = serde_json::json!({ "folders": [bad] }));
            assert!(m.contains("owns"), "{bad}: {m}");
        }
        let r = parse(
            &sample(|v| {
                v["owns"] = serde_json::json!({ "folders": ["Mods/Bundled"], "note": "n" })
            }),
            Os::Linux,
        )
        .unwrap();
        assert_eq!(
            (r.owns, r.owns_note),
            (vec!["Mods/Bundled".to_string()], "n".to_string())
        );
        assert!(parse(&sample(|_| {}), Os::Linux).unwrap().owns.is_empty());
    }

    #[test]
    fn a_steps_data_files_are_its_own_and_never_pallagos_records() {
        // A later step can't replace the program a run starts.
        let m = invalid(|v| v["steps"][3]["to"] = "data:tool/setup".into());
        assert!(m.contains("both write data:tool"), "{m}");
        for own in [
            "data:journal.json",
            "data:fingerprint.json",
            "data:backup/0",
        ] {
            let m = invalid(|v| v["steps"][3]["to"] = own.into());
            assert!(m.contains("pallago's own"), "{own}: {m}");
        }
    }

    #[test]
    fn unknown_steps_fields_and_formats_are_refused() {
        assert!(invalid(|v| v["steps"][0]["do"] = "shell".into()).contains("isn't unpack"));
        assert!(invalid(|v| v["steps"][2]["mode"] = "x".into()).contains("not a recipe"));
        assert!(
            invalid(|v| v["steps"][2]["program"] = "data:tool/x".into())
                .contains("can't have program")
        );
        assert!(invalid(|v| v["steps"][2]["to"] = serde_json::Value::Null).contains("needs to"));
        assert!(invalid(|v| v["shell"] = "rm -rf".into()).contains("not a recipe"));
        assert!(invalid(|v| v["format"] = 2.into()).contains("format"));
        assert!(invalid(|v| v["connect"]["how"] = "magic".into()).contains("connect"));
        assert!(invalid(|v| v["launch"]["args"][1] = "{home}".into()).contains("launch args"));
        assert!(invalid(|v| v["world"] = "7.x".into()).contains("world"));
        assert!(invalid(|v| v["id"] = "../x".into()).contains("id"));
        assert!(invalid(|v| v["steps"][0]["from"] = "nope".into()).contains("isn't a download"));
        assert!(invalid(|v| v["steps"][2]["only"] = serde_json::json!(["bsd"])).contains("only"));
        assert!(invalid(|v| v["steps"][0]["part"] = "core".into()).contains("part"));
    }

    #[test]
    fn a_run_starts_only_a_program_from_a_pinned_download() {
        // Not inside what an earlier step unpacked.
        assert!(
            invalid(|v| v["steps"][1]["program"] = "data:other/setup".into())
                .contains("isn't inside a download")
        );
        assert!(
            invalid(|v| v["steps"][1]["program"] = "game:setup".into())
                .contains("isn't inside a download")
        );
        assert!(
            invalid(|v| v["steps"][1]["program"] = "data:tool".into())
                .contains("isn't inside a download")
        );
        // Unpacked into the game folder doesn't count: the player's files could be there.
        assert!(
            invalid(|v| v["steps"][0]["into"] = "game:tool".into())
                .contains("isn't inside a download")
        );
        // A run before the unpack.
        assert!(
            invalid(|v| v["steps"].as_array_mut().unwrap().swap(0, 1))
                .contains("isn't inside a download")
        );
        assert!(invalid(|v| v["undo_run"]["program"] = "data:x/setup".into()).contains("undo_run"));
        // Only {game} and {data}; no room details, no other names.
        assert!(invalid(|v| v["steps"][1]["args"][1] = "{password}".into()).contains("args"));
        assert!(invalid(|v| v["steps"][1]["timeout"] = 0.into()).contains("timeout"));
        assert!(invalid(|v| v["steps"][1]["timeout"] = 99999.into()).contains("timeout"));
        assert!(invalid(|v| v["steps"][1]["text"] = "x".into()).contains("can't have text"));
    }

    #[test]
    fn downloads_must_be_checked_github_releases() {
        let url = |u: &str| {
            let u = u.to_string();
            move |v: &mut serde_json::Value| v["downloads"]["loader"]["url"] = u.into()
        };
        for bad in [
            "http://github.com/o/r/releases/download/1/l.zip",
            "https://example.com/o/r/releases/download/1/l.zip",
            "https://github.com/o/r/archive/main.zip",
        ] {
            assert!(invalid(url(bad)).contains("GitHub"), "{bad}");
        }
        assert!(invalid(|v| v["downloads"]["loader"]["sha256"] = "ABC".into()).contains("sha256"));
        assert!(
            invalid(|v| v["downloads"]["loader"]["size"] = (MAX_RECIPE_DOWNLOAD + 1).into())
                .contains("size")
        );
    }

    #[test]
    fn a_missing_os_means_unsupported_not_invalid() {
        let text = sample(|v| {
            v["find"]["marker"] = serde_json::json!({ "macos": "x", "linux": "y" });
        });
        assert_eq!(parse(&text, Os::Windows), Err(RecipeError::Unsupported));
        assert!(parse(&text, Os::MacOs).is_ok());
        // A bad value for another OS is still refused.
        let text = sample(|v| {
            v["launch"]["program"] =
                serde_json::json!({ "macos": "game:x", "windows": "game:..\\x" });
        });
        assert!(matches!(
            parse(&text, Os::MacOs),
            Err(RecipeError::Invalid(_))
        ));
    }

    #[test]
    fn world_patterns() {
        assert!(world_matches("7.*", "7.4.25"));
        assert!(world_matches("7.4.*", "7.4.25"));
        assert!(world_matches("7.4.25", "7.4.25"));
        assert!(world_matches("*", "1.0"));
        assert!(!world_matches("7.4.25", "7.4.2"));
        assert!(!world_matches("7.*", "17.0.0"));
        assert!(!world_matches("7.4.*", "7.40.0"));
    }

    #[test]
    fn templates_fill_and_escape_braces() {
        let values = BTreeMap::from([("address", "a:1".to_string()), ("slot", "Me".to_string())]);
        assert_eq!(fill("{address} as {slot}", &values), "a:1 as Me");
        assert_eq!(fill("{{\"a\": \"{slot}\"}}", &values), "{\"a\": \"Me\"}");
        assert!(uses_room("{{ {slot} }}"));
        assert!(!uses_room("{{slot}} {data}"));
        assert!(check_template("{{x}}", &TEMPLATE_NAMES).is_ok());
        assert!(check_template("{x}", &TEMPLATE_NAMES).is_err());
        assert!(check_template("a}", &TEMPLATE_NAMES).is_err());
    }

    #[test]
    fn steam_libraries_are_read_on_each_os() {
        let home = temp_dir("recipe-steam");
        let other = home.join("Games Disk/SteamLibrary");
        let roots = [
            (Os::MacOs, home.join("Library/Application Support/Steam")),
            (Os::Linux, home.join(".local/share/Steam")),
        ];
        for (os, root) in roots {
            fs::create_dir_all(root.join("steamapps")).unwrap();
            let escaped = other.to_string_lossy().replace('\\', "\\\\");
            fs::write(
                root.join("steamapps/libraryfolders.vdf"),
                format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{escaped}\"\n\t}}\n}}\n"),
            )
            .unwrap();
            fs::create_dir_all(other.join("steamapps/common/Stardew Valley")).unwrap();
            fs::write(
                other.join("steamapps/appmanifest_413150.acf"),
                "\"AppState\"\n{\n\t\"appid\"\t\t\"413150\"\n\t\"installdir\"\t\t\"Stardew Valley\"\n}\n",
            )
            .unwrap();
            let found = find_in_steam(os, &home, &BTreeMap::new(), 413150);
            assert_eq!(
                found,
                vec![other.join("steamapps/common/Stardew Valley")],
                "{os:?}"
            );
            assert!(find_in_steam(os, &home, &BTreeMap::new(), 1).is_empty());
        }
        // Windows: the Steam folder under Program Files (x86), from the environment.
        let program_files = home.join("PF86");
        let apps = program_files.join("Steam/steamapps");
        fs::create_dir_all(apps.join("common/Game")).unwrap();
        fs::write(apps.join("appmanifest_5.acf"), "\"installdir\" \"Game\"\n").unwrap();
        let env = BTreeMap::from([(
            "ProgramFiles(x86)".to_string(),
            program_files.to_string_lossy().into_owned(),
        )]);
        assert_eq!(
            find_in_steam(Os::Windows, &home, &env, 5),
            vec![apps.join("common/Game")]
        );
        // An installdir that tries to leave the library is ignored.
        fs::write(apps.join("appmanifest_6.acf"), "\"installdir\" \"..\"\n").unwrap();
        assert!(find_in_steam(Os::Windows, &home, &env, 6).is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    // pc-installed:
    fn manifest(apps: &Path, app: u32, body: &str) {
        fs::create_dir_all(apps).unwrap();
        fs::write(
            apps.join(format!("appmanifest_{app}.acf")),
            format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{app}\"\n{body}}}\n"),
        )
        .unwrap();
    }

    /// A fully installed app: its manifest and its folder under `common`.
    fn installed(apps: &Path, app: u32, dir: &str) {
        manifest(
            apps,
            app,
            &format!("\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"{dir}\"\n"),
        );
        fs::create_dir_all(apps.join("common").join(dir)).unwrap();
    }

    #[test]
    fn one_steam_scan_finds_every_installed_app_in_every_library() {
        let home = temp_dir("steam-scan");
        let disk = home.join("Disk/SteamLibrary");
        let escaped = disk.to_string_lossy().replace('\\', "\\\\");
        let program_files = home.join("PF86");
        let env = BTreeMap::from([(
            "ProgramFiles(x86)".to_string(),
            program_files.to_string_lossy().into_owned(),
        )]);
        for (os, root) in [
            (Os::MacOs, home.join("Library/Application Support/Steam")),
            (
                Os::Linux,
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            ),
            (Os::Windows, program_files.join("Steam")),
        ] {
            let apps = root.join("steamapps");
            installed(&apps, 10, "Ten");
            // Left behind after its folder was deleted: not installed.
            manifest(
                &apps,
                15,
                "\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Gone\"\n",
            );
            // Still downloading for the first time: not installed yet.
            manifest(
                &apps,
                11,
                "\t\"StateFlags\"\t\t\"1026\"\n\t\"installdir\"\t\t\"Eleven\"\n",
            );
            // No install folder: nothing to show.
            manifest(&apps, 12, "\t\"StateFlags\"\t\t\"4\"\n");
            // Malformed text and a file that only looks like a manifest are skipped, not fatal.
            fs::write(
                apps.join("appmanifest_13.acf"),
                "\"installdir\n{{{\0\u{fffd}",
            )
            .unwrap();
            fs::write(apps.join("appmanifest_x.acf"), "\"installdir\" \"X\"\n").unwrap();
            // A huge manifest is never read.
            let huge = fs::File::create(apps.join("appmanifest_14.acf")).unwrap();
            huge.set_len(STEAM_FILE_LIMIT + 1).unwrap();
            fs::write(
                apps.join("libraryfolders.vdf"),
                format!("\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{escaped}\"\n\t}}\n\t\"2\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                    home.join("gone").to_string_lossy().replace('\\', "\\\\")),
            )
            .unwrap();
            installed(&disk.join("steamapps"), 20, "Twenty");
            let found = steam_apps(os, &home, &env);
            assert_eq!(
                found,
                BTreeMap::from([
                    (10, vec![apps.join("common/Ten")]),
                    (20, vec![disk.join("steamapps/common/Twenty")]),
                ]),
                "{os:?}"
            );
            fs::remove_dir_all(&root).unwrap();
        }
        // A malformed or huge libraryfolders.vdf leaves the Steam folder's own library.
        let root = home.join("Library/Application Support/Steam");
        installed(&root.join("steamapps"), 10, "Ten");
        fs::write(root.join("steamapps/libraryfolders.vdf"), "\"path\" \"").unwrap();
        assert_eq!(steam_apps(Os::MacOs, &home, &env).len(), 1);
        let vdf = fs::File::create(root.join("steamapps/libraryfolders.vdf")).unwrap();
        vdf.set_len(STEAM_FILE_LIMIT + 1).unwrap();
        assert_eq!(steam_apps(Os::MacOs, &home, &env).len(), 1);
        fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn steam_links_are_not_followed_and_a_library_is_read_once() {
        let home = temp_dir("steam-links");
        let root = home.join(".local/share/Steam");
        installed(&root.join("steamapps"), 10, "Ten");
        // ~/.steam/steam is usually a link to the same Steam folder: one library, not two.
        fs::create_dir_all(home.join(".steam")).unwrap();
        std::os::unix::fs::symlink(&root, home.join(".steam/steam")).unwrap();
        // A manifest that is a link to a file elsewhere is not read.
        let outside = home.join("outside.acf");
        fs::write(&outside, "\"installdir\" \"Out\"\n").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("steamapps/appmanifest_30.acf")).unwrap();
        assert_eq!(
            steam_apps(Os::Linux, &home, &BTreeMap::new()),
            BTreeMap::from([(10, vec![root.join("steamapps/common/Ten")])])
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_steam_scan_stops_at_its_limits() {
        let home = temp_dir("steam-limits");
        let root = home.join("Library/Application Support/Steam");
        installed(&root.join("steamapps"), 1, "Own");
        // 70 libraries listed: the first 64 are read, the rest quietly not.
        let mut vdf = String::from("\"libraryfolders\"\n{\n");
        for i in 0..70u32 {
            let library = home.join(format!("Library{i}"));
            installed(&library.join("steamapps"), 100 + i, "Game");
            let path = library.to_string_lossy().replace('\\', "\\\\");
            vdf += &format!("\t\"{i}\"\n\t{{\n\t\t\"path\"\t\t\"{path}\"\n\t}}\n");
        }
        fs::write(root.join("steamapps/libraryfolders.vdf"), vdf + "}\n").unwrap();
        let found = steam_apps(Os::MacOs, &home, &BTreeMap::new());
        assert_eq!(found.len(), 1 + STEAM_MAX_LIBRARIES);
        assert!(found.contains_key(&1) && found.contains_key(&(100 + 63)));
        assert!(!found.contains_key(&(100 + 64)));
        // Past the entry limit in one steamapps folder, the rest is not looked at.
        let apps = home.join("Many/steamapps");
        for app in 0..5 {
            installed(&apps, app, &format!("G{app}"));
        }
        let found = scan_libraries(vec![home.join("Many")], 3);
        assert!(found.len() < 5, "{found:?}");
        assert_eq!(scan_libraries(vec![home.join("Many")], 100).len(), 5);
        assert_eq!(STEAM_MAX_ENTRIES, 10_000);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn find_in_steam_still_finds_a_game_in_a_second_library_and_through_a_linked_root() {
        let home = temp_dir("steam-find");
        let root = home.join(".local/share/Steam");
        let disk = home.join("Disk/SteamLibrary");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        let path = disk.to_string_lossy().replace('\\', "\\\\");
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{path}\"\n\t}}\n}}\n"
            ),
        )
        .unwrap();
        installed(&disk.join("steamapps"), 413150, "Stardew Valley");
        assert_eq!(
            find_in_steam(Os::Linux, &home, &BTreeMap::new(), 413150),
            vec![disk.join("steamapps/common/Stardew Valley")]
        );
        #[cfg(unix)]
        {
            // Steam only under ~/.steam/steam, a link to the real folder: still found, once.
            let real = home.join("RealSteam");
            fs::rename(&root, &real).unwrap();
            fs::create_dir_all(home.join(".steam")).unwrap();
            std::os::unix::fs::symlink(&real, home.join(".steam/steam")).unwrap();
            installed(&real.join("steamapps"), 7, "Seven");
            assert_eq!(
                find_in_steam(Os::Linux, &home, &BTreeMap::new(), 7),
                vec![home.join(".steam/steam/steamapps/common/Seven")]
            );
            assert_eq!(
                find_in_steam(Os::Linux, &home, &BTreeMap::new(), 413150),
                vec![disk.join("steamapps/common/Stardew Valley")]
            );
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_steam_apps_file_names_each_game_with_its_apps() {
        let games = steam_games();
        assert!(games.len() > 30);
        assert_eq!(games["Hollow Knight"], vec![367520]);
        assert!(games.values().all(|apps| !apps.is_empty()));
        let apps = BTreeMap::from([
            (367520, vec![PathBuf::from("/lib/common/Hollow Knight")]),
            (1, vec![PathBuf::from("/lib/common/Other")]),
            (2300, vec![PathBuf::from("/lib/common/DOOM II")]),
        ]);
        assert_eq!(
            installed_in_steam(&games, &apps),
            BTreeMap::from([
                ("DOOM II".to_string(), "/lib/common/DOOM II".to_string()),
                (
                    "Hollow Knight".to_string(),
                    "/lib/common/Hollow Knight".to_string()
                ),
            ])
        );
    }

    #[test]
    fn the_marker_must_be_a_plain_file() {
        let dir = temp_dir("recipe-marker");
        fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
        assert!(!has_marker(&dir, "Contents/MacOS/Game.dll"));
        fs::write(dir.join("Contents/MacOS/Game.dll"), "x").unwrap();
        assert!(has_marker(&dir, "Contents/MacOS/Game.dll"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("Contents"), dir.join("Linked")).unwrap();
            assert!(!has_marker(&dir, "Linked/MacOS/Game.dll"));
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
