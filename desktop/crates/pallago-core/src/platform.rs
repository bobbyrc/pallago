//! Everything that depends on the OS: where app data lives, where RetroArch and its cores are,
//! how RetroArch is started and stopped, and how a core is downloaded. Each function takes the
//! `Os` it acts for, so tests cover all three on any machine.

use crate::play_checklist::PlayGame;
use crate::seams::{Fetch, Os};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Joins `parts` onto `base` with the separator `os` uses, whatever OS this build runs on, so a
/// Windows path comes out right in a test running on a Mac.
fn join(os: Os, base: &str, parts: &[&str]) -> PathBuf {
    let sep = separator(os);
    let mut out = base.trim_end_matches(sep).to_string();
    for part in parts {
        out.push(sep);
        out.push_str(part);
    }
    PathBuf::from(out)
}

fn separator(os: Os) -> char {
    if os == Os::Windows { '\\' } else { '/' }
}

/// The folder a file sits in, split on `os`'s separator (`Path::parent` only knows the host's).
fn folder_of(os: Os, file: &Path) -> Option<String> {
    let text = file.to_string_lossy();
    text.rfind(separator(os)).map(|i| text[..i].to_string())
}

/// A variable that is set and not empty.
fn env_value<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str).filter(|v| !v.is_empty())
}

/// The process environment, leaving out any name or value that is not valid Unicode.
fn env_map() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// Pallago's own files (settings, recent rooms): `~/Library/Application Support/pallago`,
/// `%APPDATA%\pallago`, or `$XDG_DATA_HOME/pallago`.
pub fn app_data_dir(os: Os, home: &Path, env: &BTreeMap<String, String>) -> PathBuf {
    data_dir_named(os, home, env, "pallago")
}

/// Where versions before the lowercase rename kept those files: "Pallago" on macOS and Windows.
/// Linux always used "pallago", so it has none.
pub fn legacy_app_data_dir(os: Os, home: &Path, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    match os {
        Os::Linux => None,
        _ => Some(data_dir_named(os, home, env, "Pallago")),
    }
}

fn data_dir_named(os: Os, home: &Path, env: &BTreeMap<String, String>, name: &str) -> PathBuf {
    let home = home.to_string_lossy();
    match os {
        Os::MacOs => join(os, &home, &["Library", "Application Support", name]),
        Os::Windows => match env_value(env, "APPDATA") {
            Some(appdata) => join(os, appdata, &[name]),
            None => join(os, &home, &["AppData", "Roaming", name]),
        },
        Os::Linux => match env_value(env, "XDG_DATA_HOME").filter(|v| v.starts_with('/')) {
            Some(data) => join(os, data, &["pallago"]),
            None => join(os, &home, &[".local", "share", "pallago"]),
        },
    }
}

/// `app_data_dir` for this machine, or `None` when there is no home folder. Carries an older
/// version's "Pallago" folder over first (data_folder::adopt_legacy), so call it before reading settings.
pub fn default_app_data_dir() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let (os, env) = (Os::current(), env_map());
    let new = app_data_dir(os, &home, &env);
    Some(match legacy_app_data_dir(os, &home, &env) {
        Some(old) => crate::data_folder::adopt_legacy(&old, &new),
        None => new,
    })
}

/// Where RetroArch and its cores live. File checks go through `file_exists`, so tests can fake the disk.
pub struct RetroArchPaths {
    pub os: Os,
    pub home: PathBuf,
    pub env: BTreeMap<String, String>,
    // rom-onboarding:
    /// `<app data>/retroarch`, where pallago installs RetroArch for a player who has none. None in
    /// tests that don't need it; the app sets it from its data folder.
    pub own_dir: Option<PathBuf>,
    pub file_exists: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
}

impl RetroArchPaths {
    /// The real machine: this OS, its home folder and environment, and the real disk.
    pub fn system() -> RetroArchPaths {
        RetroArchPaths {
            os: Os::current(),
            home: std::env::home_dir().unwrap_or_default(),
            env: env_map(),
            own_dir: None,
            file_exists: Arc::new(|p: &Path| p.exists()),
        }
    }

    /// The first install that exists: the chosen one, else the usual places, else pallago's own.
    /// Returns the app (macOS) or the program file (elsewhere), not the executable inside the app.
    pub fn retroarch(&self, chosen: Option<&Path>) -> Option<PathBuf> {
        self.candidates(chosen)
            .into_iter()
            .find(|app| (self.file_exists)(&executable_of(self.os, app)))
            .or_else(|| self.own_retroarch())
    }

    /// The RetroArch pallago installed into its own folder, if that install finished: its
    /// `installed.json` and the program both exist. Returns the app (macOS) or the program file.
    pub fn own_retroarch(&self) -> Option<PathBuf> {
        let dir = self.own_dir.as_ref()?.to_string_lossy().into_owned();
        let install = match self.os {
            Os::MacOs => join(self.os, &dir, &["RetroArch.app"]),
            Os::Windows => join(self.os, &dir, &["RetroArch-Win64", "retroarch.exe"]),
            Os::Linux => join(self.os, &dir, &["squashfs-root", "AppRun"]),
        };
        let marker = join(self.os, &dir, &["installed.json"]);
        ((self.file_exists)(&marker) && (self.file_exists)(&executable_of(self.os, &install)))
            .then_some(install)
    }

    /// Whether `retroarch` is the install pallago made for itself (under `own_dir`).
    pub fn is_own(&self, retroarch: &Path) -> bool {
        self.own_dir.as_ref().is_some_and(|dir| {
            let prefix = format!("{}{}", dir.to_string_lossy(), separator(self.os));
            retroarch.to_string_lossy().starts_with(&prefix)
        })
    }

    /// Where pallago keeps its own RetroArch, with `parts` appended. None without `own_dir`.
    fn own_join(&self, parts: &[&str]) -> Option<PathBuf> {
        let dir = self.own_dir.as_ref()?.to_string_lossy().into_owned();
        Some(join(self.os, &dir, parts))
    }

    /// The config file of pallago's own RetroArch.
    pub fn own_config(&self) -> Option<PathBuf> {
        self.own_join(&["retroarch.cfg"])
    }

    fn candidates(&self, chosen: Option<&Path>) -> Vec<PathBuf> {
        let home = self.home.to_string_lossy();
        let mut out: Vec<PathBuf> = chosen.map(Path::to_path_buf).into_iter().collect();
        match self.os {
            Os::MacOs => {
                out.push(PathBuf::from("/Applications/RetroArch.app"));
                out.push(join(self.os, &home, &["Applications", "RetroArch.app"]));
            }
            Os::Windows => {
                let program_files = env_value(&self.env, "ProgramFiles");
                let program_files_x86 = env_value(&self.env, "ProgramFiles(x86)");
                out.push(PathBuf::from(r"C:\RetroArch-Win64\retroarch.exe"));
                out.extend(
                    program_files.map(|d| join(self.os, d, &["RetroArch", "retroarch.exe"])),
                );
                let steam = ["Steam", "steamapps", "common", "RetroArch", "retroarch.exe"];
                out.extend(program_files_x86.map(|d| join(self.os, d, &steam)));
                out.extend(program_files.map(|d| join(self.os, d, &steam)));
            }
            Os::Linux => {
                let path = self.env.get("PATH").map(String::as_str).unwrap_or("");
                out.extend(
                    path.split(':')
                        .filter(|dir| !dir.is_empty())
                        .map(|dir| join(self.os, dir, &["retroarch"])),
                );
                out.push(PathBuf::from(
                    "/var/lib/flatpak/exports/bin/org.libretro.RetroArch",
                ));
                out.push(join(
                    self.os,
                    &home,
                    &[
                        ".local",
                        "share",
                        "flatpak",
                        "exports",
                        "bin",
                        "org.libretro.RetroArch",
                    ],
                ));
            }
        }
        out
    }

    /// The folder RetroArch loads cores from. `None` on Windows without an install to sit beside.
    pub fn cores_dir(&self, retroarch: Option<&Path>) -> Option<PathBuf> {
        if retroarch.is_some_and(|r| self.is_own(r)) {
            return self.own_join(&["cores"]);
        }
        let home = self.home.to_string_lossy();
        match self.os {
            Os::MacOs => Some(join(
                self.os,
                &home,
                &["Library", "Application Support", "RetroArch", "cores"],
            )),
            Os::Windows => {
                folder_of(self.os, retroarch?).map(|folder| join(self.os, &folder, &["cores"]))
            }
            Os::Linux => {
                if retroarch.is_some_and(is_flatpak) {
                    return Some(join(
                        self.os,
                        &home,
                        &[
                            ".var",
                            "app",
                            "org.libretro.RetroArch",
                            "config",
                            "retroarch",
                            "cores",
                        ],
                    ));
                }
                Some(
                    match env_value(&self.env, "XDG_CONFIG_HOME").filter(|v| v.starts_with('/')) {
                        Some(config) => join(self.os, config, &["retroarch", "cores"]),
                        None => join(self.os, &home, &[".config", "retroarch", "cores"]),
                    },
                )
            }
        }
    }

    /// Whether this build reads core info from a read-only folder of its own, which already holds
    /// mGBA's file, so Pallago neither can nor needs to install one. True for the Flatpak and for
    /// distro packages (a Linux executable under `/usr/` but not `/usr/local/`).
    pub fn ships_core_info(&self, retroarch: Option<&Path>) -> bool {
        self.os == Os::Linux
            && !retroarch.is_some_and(|r| self.is_own(r))
            && retroarch.is_some_and(|exe| {
                is_flatpak(exe) || (exe.starts_with("/usr") && !exe.starts_with("/usr/local"))
            })
    }

    /// The folder Pallago installs the core's info file into, or `None` for a build that ships its
    /// own (see `ships_core_info`). Measured on real builds by the `RetroArch paths` workflow
    /// (RetroArch 1.22.2, default config, the `libretro_info_path` it saved):
    ///
    /// | build                          | `libretro_info_path`                              |
    /// |--------------------------------|---------------------------------------------------|
    /// | macOS (run in a real game)     | `<Application Support>/RetroArch/info`            |
    /// | Windows official zip           | `info` beside `retroarch.exe` (bundles mGBA's)    |
    /// | Linux official AppImage        | `$XDG_CONFIG_HOME/retroarch/cores`                |
    /// | Linux Flatpak                  | `/app/share/libretro/info`, in the sandbox, ships mGBA's |
    /// | Linux Ubuntu apt package       | `/usr/share/libretro/info/`, read-only, ships mGBA's |
    ///
    /// The Windows and Linux rows are asserted in CI, not just read from source.
    pub fn info_dir(&self, retroarch: Option<&Path>) -> Option<PathBuf> {
        if retroarch.is_some_and(|r| self.is_own(r)) {
            return self.own_join(&["info"]);
        }
        if self.ships_core_info(retroarch) {
            return None;
        }
        let home = self.home.to_string_lossy();
        match self.os {
            Os::MacOs => Some(join(
                self.os,
                &home,
                &["Library", "Application Support", "RetroArch", "info"],
            )),
            Os::Windows => {
                folder_of(self.os, retroarch?).map(|folder| join(self.os, &folder, &["info"]))
            }
            Os::Linux => self.cores_dir(retroarch),
        }
    }

    /// The game's core, if it is installed with its info file (RetroArch needs both, but a build
    /// that ships its own info needs only the core file).
    pub fn core(&self, game: &PlayGame, retroarch: Option<&Path>) -> Option<PathBuf> {
        let dir = self.cores_dir(retroarch)?;
        let file = join(self.os, &dir.to_string_lossy(), &[game.core_file.as_str()]);
        if !(self.file_exists)(&file) {
            return None;
        }
        let Some(info_dir) = self.info_dir(retroarch) else {
            return Some(file);
        };
        let info = join(
            self.os,
            &info_dir.to_string_lossy(),
            &[core_info_file(&game.core_file).as_str()],
        );
        (self.file_exists)(&info).then_some(file)
    }
}

/// The program to run for an install: inside the app bundle on macOS, else the file itself.
pub fn executable_of(os: Os, retroarch: &Path) -> PathBuf {
    match os {
        Os::MacOs => join(
            os,
            &retroarch.to_string_lossy(),
            &["Contents", "MacOS", "RetroArch"],
        ),
        _ => retroarch.to_path_buf(),
    }
}

/// Whether this RetroArch is the Flatpak build, which keeps its config and cores in its sandbox.
pub fn is_flatpak(retroarch: &Path) -> bool {
    retroarch
        .file_name()
        .is_some_and(|name| name == "org.libretro.RetroArch")
}

/// The file name of the core `stem` (like "mgba") on this OS.
pub fn core_file(os: Os, stem: &str) -> String {
    let ext = match os {
        Os::MacOs => "dylib",
        Os::Windows => "dll",
        Os::Linux => "so",
    };
    format!("{stem}_libretro.{ext}")
}

/// The zip RetroArch's own core downloader fetches for this OS (and this Mac's chip).
pub fn core_download_url(os: Os, core_file: &str) -> String {
    let base = "https://buildbot.libretro.com/nightly";
    match os {
        Os::MacOs => {
            let arch = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x86_64"
            };
            format!("{base}/apple/osx/{arch}/latest/{core_file}.zip")
        }
        Os::Windows => format!("{base}/windows/x86_64/latest/{core_file}.zip"),
        Os::Linux => format!("{base}/linux/x86_64/latest/{core_file}.zip"),
    }
}

/// The buildbot zip of RetroArch's core info files: one `<core>.info` per core, at the zip's root.
pub const CORE_INFO_URL: &str = "https://buildbot.libretro.com/assets/frontend/info.zip";

/// The core's info file name: the core file without its extension, plus `.info`.
pub fn core_info_file(core_file: &str) -> String {
    let stem = core_file
        .rsplit_once('.')
        .map_or(core_file, |(stem, _)| stem);
    format!("{stem}.info")
}

/// Downloads the core zip and copies the core out of it into `cores_dir`, returning its path.
/// The error text is for logs only.
pub async fn install_core(
    fetch: &dyn Fetch,
    url: &str,
    cores_dir: &Path,
    core_file: &str,
) -> Result<PathBuf, String> {
    let body = download_zip(fetch, url, core_file).await?;
    extract_entry(body, core_file, cores_dir)
}

/// GETs a zip, failing on a transport error or any status but 200. `what` names the file in errors.
async fn download_zip(fetch: &dyn Fetch, url: &str, what: &str) -> Result<Vec<u8>, String> {
    let (status, body) = fetch
        .get(url.to_string())
        .await
        .map_err(|e| format!("download of {what} failed: {e:?}"))?;
    if status != 200 {
        return Err(format!("download of {what} failed with HTTP {status}"));
    }
    Ok(body)
}

/// Writes the zip entry named `name` (matched on its last path part) into `dir`, through a
/// `.partial` file so a half-written file never sits under the real name.
fn extract_entry(body: Vec<u8>, name: &str, dir: &Path) -> Result<PathBuf, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body))
        .map_err(|e| format!("{name} download is not a zip: {e}"))?;
    let index = (0..archive.len())
        .find(|&i| {
            archive
                .by_index(i)
                .is_ok_and(|f| !f.is_dir() && f.name().rsplit('/').next() == Some(name))
        })
        .ok_or_else(|| format!("{name} is not in the download"))?;
    let mut entry = archive
        .by_index(index)
        .map_err(|e| format!("couldn't read {name} from the download: {e}"))?;

    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    let partial = dir.join(format!("{name}.partial"));
    let dest = dir.join(name);
    let mut out = std::fs::File::create(&partial)
        .map_err(|e| format!("couldn't write {}: {e}", partial.display()))?;
    let result =
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("couldn't write {name}: {e}"));
    drop(out);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&partial, &dest) {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("couldn't move {name} into place: {e}"));
    }
    Ok(dest)
}

/// Downloads the core info zip and copies `<core>.info` into `info_dir`, then deletes RetroArch's
/// `core_info.cache`, which would keep a broken entry for the core. Returns the info file's path.
pub async fn install_core_info(
    fetch: &dyn Fetch,
    info_dir: &Path,
    core_file: &str,
) -> Result<PathBuf, String> {
    let info_file = core_info_file(core_file);
    let body = download_zip(fetch, CORE_INFO_URL, &info_file).await?;
    let installed = extract_entry(body, &info_file, info_dir)?;
    // RetroArch caches the core list and never rechecks it, so a cache from before this file
    // existed would keep the broken entry. Deleting it makes RetroArch rebuild it.
    match std::fs::remove_file(info_dir.join("core_info.cache")) {
        Ok(()) => eprintln!(
            "pallago: installed {info_file} and removed RetroArch's stale core_info.cache in {}",
            info_dir.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("couldn't remove core_info.cache: {e}")),
    }
    Ok(installed)
}

/// RetroArch's network command port, which the bridge also uses.
pub const RETROARCH_COMMAND_PORT: u16 = 55355;

/// How to start RetroArch with `args`. On macOS that goes through LaunchServices (`open -W -n -a`),
/// so `open` stays running until RetroArch quits.
pub fn retroarch_command(os: Os, retroarch: &Path, args: Vec<String>) -> (PathBuf, Vec<String>) {
    match os {
        Os::MacOs => {
            let mut full: Vec<String> = vec![
                "-W".into(),
                "-n".into(),
                "-a".into(),
                retroarch.to_string_lossy().into_owned(),
                "--args".into(),
            ];
            full.extend(args);
            (PathBuf::from("/usr/bin/open"), full)
        }
        _ => (retroarch.to_path_buf(), args),
    }
}

/// The command that opens RetroArch with no game: through LaunchServices (`open -a`) on macOS, like the Swift app's NSWorkspace call; elsewhere as `retroarch_command` with no arguments (which covers Flatpak).
pub fn open_retroarch_command(
    os: Os,
    retroarch: &Path,
    config: Option<&Path>,
) -> (PathBuf, Vec<String>) {
    // rom-onboarding: a config is passed to RetroArch itself; on macOS it goes after `--args`.
    match os {
        Os::MacOs => {
            let mut args = vec!["-a".into(), retroarch.to_string_lossy().into_owned()];
            if let Some(config) = config {
                args.extend([
                    "--args".into(),
                    "--config".into(),
                    config.to_string_lossy().into_owned(),
                ]);
            }
            (PathBuf::from("open"), args)
        }
        _ => {
            let args = config.map_or(vec![], |c| {
                vec!["--config".into(), c.to_string_lossy().into_owned()]
            });
            retroarch_command(os, retroarch, args)
        }
    }
}

/// Sends QUIT twice: RetroArch's default `quit_press_twice` ignores a single QUIT.
/// Errors are ignored: if it is not listening, there is nothing to stop.
pub fn quit_retroarch() {
    quit_retroarch_at(RETROARCH_COMMAND_PORT);
}

/// Sends QUIT to `port` on 127.0.0.1 twice, 300 ms apart, as `quit_retroarch` does.
fn quit_retroarch_at(port: u16) {
    if let Ok(socket) = UdpSocket::bind("127.0.0.1:0") {
        let _ = socket.send_to(b"QUIT", ("127.0.0.1", port));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = socket.send_to(b"QUIT", ("127.0.0.1", port));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeFetch, temp_dir};
    use std::collections::BTreeSet;
    use std::io::Write;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Paths on `os` where only the files in `present` exist.
    fn paths(
        os: Os,
        home: &str,
        env: BTreeMap<String, String>,
        present: &[&str],
    ) -> RetroArchPaths {
        let present: BTreeSet<PathBuf> = present.iter().map(PathBuf::from).collect();
        RetroArchPaths {
            os,
            home: PathBuf::from(home),
            env,
            own_dir: None,
            file_exists: Arc::new(move |p: &Path| present.contains(p)),
        }
    }

    /// `paths`, with pallago's own RetroArch folder at `own`.
    fn paths_with_own(
        os: Os,
        home: &str,
        env: BTreeMap<String, String>,
        own: &str,
        present: &[&str],
    ) -> RetroArchPaths {
        RetroArchPaths {
            own_dir: Some(PathBuf::from(own)),
            ..paths(os, home, env, present)
        }
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file(*name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn app_data_dir_macos() {
        let dir = app_data_dir(Os::MacOs, Path::new("/Users/p"), &env(&[("APPDATA", "x")]));
        assert_eq!(
            dir.to_str(),
            Some("/Users/p/Library/Application Support/pallago")
        );
    }

    #[test]
    fn app_data_dir_windows_prefers_appdata() {
        let vars = env(&[("APPDATA", r"C:\Users\p\AppData\Roaming")]);
        let dir = app_data_dir(Os::Windows, Path::new(r"C:\Users\p"), &vars);
        assert_eq!(dir.to_str(), Some(r"C:\Users\p\AppData\Roaming\pallago"));
    }

    #[test]
    fn app_data_dir_windows_falls_back_to_roaming() {
        let dir = app_data_dir(Os::Windows, Path::new(r"C:\Users\p"), &env(&[]));
        assert_eq!(dir.to_str(), Some(r"C:\Users\p\AppData\Roaming\pallago"));
    }

    #[test]
    fn legacy_app_data_dir_is_capitalised_on_macos_and_windows() {
        let dir = legacy_app_data_dir(Os::MacOs, Path::new("/Users/p"), &env(&[]));
        assert_eq!(
            dir.as_deref().and_then(Path::to_str),
            Some("/Users/p/Library/Application Support/Pallago")
        );
        let vars = env(&[("APPDATA", r"C:\Users\p\AppData\Roaming")]);
        let dir = legacy_app_data_dir(Os::Windows, Path::new(r"C:\Users\p"), &vars);
        assert_eq!(
            dir.as_deref().and_then(Path::to_str),
            Some(r"C:\Users\p\AppData\Roaming\Pallago")
        );
        let dir = legacy_app_data_dir(Os::Windows, Path::new(r"C:\Users\p"), &env(&[]));
        assert_eq!(
            dir.as_deref().and_then(Path::to_str),
            Some(r"C:\Users\p\AppData\Roaming\Pallago")
        );
    }

    #[test]
    fn legacy_app_data_dir_is_none_on_linux() {
        assert_eq!(
            legacy_app_data_dir(Os::Linux, Path::new("/home/p"), &env(&[])),
            None
        );
    }

    #[test]
    fn app_data_dir_linux_uses_xdg_data_home() {
        let vars = env(&[("XDG_DATA_HOME", "/data")]);
        let dir = app_data_dir(Os::Linux, Path::new("/home/p"), &vars);
        assert_eq!(dir.to_str(), Some("/data/pallago"));
    }

    #[test]
    fn app_data_dir_linux_ignores_relative_or_missing_xdg_data_home() {
        let relative = env(&[("XDG_DATA_HOME", "data")]);
        for env in [relative, env(&[])] {
            let dir = app_data_dir(Os::Linux, Path::new("/home/p"), &env);
            assert_eq!(dir.to_str(), Some("/home/p/.local/share/pallago"));
        }
    }

    #[test]
    fn retroarch_on_windows_finds_default_install() {
        let present = [r"C:\RetroArch-Win64\retroarch.exe"];
        let found = paths(Os::Windows, r"C:\Users\p", env(&[]), &present).retroarch(None);
        assert_eq!(
            found.as_deref().and_then(Path::to_str),
            Some(r"C:\RetroArch-Win64\retroarch.exe")
        );
    }

    #[test]
    fn retroarch_on_windows_finds_steam_install() {
        let vars = env(&[("ProgramFiles(x86)", r"C:\Program Files (x86)")]);
        let steam = r"C:\Program Files (x86)\Steam\steamapps\common\RetroArch\retroarch.exe";
        let found = paths(Os::Windows, r"C:\Users\p", vars, &[steam]).retroarch(None);
        assert_eq!(found.as_deref().and_then(Path::to_str), Some(steam));
        // Without the variable, nothing is looked for under it.
        let found = paths(Os::Windows, r"C:\Users\p", env(&[]), &[steam]).retroarch(None);
        assert_eq!(found, None);
    }

    #[test]
    fn retroarch_on_linux_searches_path() {
        let vars = env(&[("PATH", "/usr/bin::/opt/rr")]);
        let found = paths(Os::Linux, "/home/p", vars, &["/opt/rr/retroarch"]).retroarch(None);
        assert_eq!(found, Some(PathBuf::from("/opt/rr/retroarch")));
    }

    #[test]
    fn retroarch_on_linux_finds_flatpak() {
        let flatpak = "/var/lib/flatpak/exports/bin/org.libretro.RetroArch";
        let found = paths(Os::Linux, "/home/p", env(&[]), &[flatpak]).retroarch(None);
        assert_eq!(found, Some(PathBuf::from(flatpak)));
        assert!(is_flatpak(&PathBuf::from(flatpak)));
    }

    #[test]
    fn retroarch_chosen_path_wins() {
        let chosen = "/opt/custom/retroarch";
        let present = [chosen, "/usr/bin/retroarch"];
        let vars = env(&[("PATH", "/usr/bin")]);
        let found = paths(Os::Linux, "/home/p", vars, &present).retroarch(Some(Path::new(chosen)));
        assert_eq!(found, Some(PathBuf::from(chosen)));
    }

    #[test]
    fn cores_dir_macos() {
        let dir = paths(Os::MacOs, "/Users/p", env(&[]), &[]).cores_dir(None);
        assert_eq!(
            dir.as_deref().and_then(Path::to_str),
            Some("/Users/p/Library/Application Support/RetroArch/cores")
        );
    }

    #[test]
    fn cores_dir_windows_sits_beside_retroarch() {
        let p = paths(Os::Windows, r"C:\Users\p", env(&[]), &[]);
        let exe = Path::new(r"C:\RetroArch-Win64\retroarch.exe");
        assert_eq!(
            p.cores_dir(Some(exe)).as_deref().and_then(Path::to_str),
            Some(r"C:\RetroArch-Win64\cores")
        );
        assert_eq!(p.cores_dir(None), None);
    }

    #[test]
    fn cores_dir_linux_native() {
        let p = paths(Os::Linux, "/home/p", env(&[]), &[]);
        assert_eq!(
            p.cores_dir(None),
            Some(PathBuf::from("/home/p/.config/retroarch/cores"))
        );
        let p = paths(
            Os::Linux,
            "/home/p",
            env(&[("XDG_CONFIG_HOME", "/cfg")]),
            &[],
        );
        assert_eq!(
            p.cores_dir(None),
            Some(PathBuf::from("/cfg/retroarch/cores"))
        );
    }

    #[test]
    fn cores_dir_linux_flatpak() {
        let flatpak = Path::new("/var/lib/flatpak/exports/bin/org.libretro.RetroArch");
        let p = paths(Os::Linux, "/home/p", env(&[]), &[]);
        assert_eq!(
            p.cores_dir(Some(flatpak)),
            Some(PathBuf::from(
                "/home/p/.var/app/org.libretro.RetroArch/config/retroarch/cores"
            )),
        );
    }

    #[test]
    fn core_file_per_os() {
        assert_eq!(core_file(Os::MacOs, "mgba"), "mgba_libretro.dylib");
        assert_eq!(core_file(Os::Windows, "mgba"), "mgba_libretro.dll");
        assert_eq!(core_file(Os::Linux, "mgba"), "mgba_libretro.so");
        assert_eq!(core_file(Os::Linux, "gambatte"), "gambatte_libretro.so");
    }

    #[test]
    fn own_retroarch_needs_its_marker_and_its_program() {
        // (os, pallago's folder, the install path returned, the program that must exist)
        let cases = [
            (
                Os::MacOs,
                "/Users/p/Library/Application Support/pallago/retroarch",
                "/Users/p/Library/Application Support/pallago/retroarch/RetroArch.app",
                "/Users/p/Library/Application Support/pallago/retroarch/RetroArch.app/Contents/MacOS/RetroArch",
            ),
            (
                Os::Windows,
                r"C:\Users\p\AppData\Roaming\pallago\retroarch",
                r"C:\Users\p\AppData\Roaming\pallago\retroarch\RetroArch-Win64\retroarch.exe",
                r"C:\Users\p\AppData\Roaming\pallago\retroarch\RetroArch-Win64\retroarch.exe",
            ),
            (
                Os::Linux,
                "/home/p/.local/share/pallago/retroarch",
                "/home/p/.local/share/pallago/retroarch/squashfs-root/AppRun",
                "/home/p/.local/share/pallago/retroarch/squashfs-root/AppRun",
            ),
        ];
        for (os, own, install, program) in cases {
            let marker = format!("{own}{}installed.json", separator(os));
            let home = "/home/p";
            let only_program = paths_with_own(os, home, env(&[]), own, &[program]);
            assert_eq!(only_program.own_retroarch(), None, "{os:?}");
            let only_marker = paths_with_own(os, home, env(&[]), own, &[&marker]);
            assert_eq!(only_marker.own_retroarch(), None, "{os:?}");
            let both = paths_with_own(os, home, env(&[]), own, &[&marker, program]);
            assert_eq!(both.own_retroarch(), Some(PathBuf::from(install)), "{os:?}");
            assert_eq!(both.retroarch(None), Some(PathBuf::from(install)), "{os:?}");
            // Without an own_dir there is no own install, even when the files exist.
            let none = paths(os, home, env(&[]), &[&marker, program]);
            assert_eq!(none.own_retroarch(), None, "{os:?}");
        }
    }

    #[test]
    fn a_player_install_wins_over_the_own_one() {
        let own = "/Users/p/Library/Application Support/pallago/retroarch";
        let marker = format!("{own}/installed.json");
        let own_app = format!("{own}/RetroArch.app/Contents/MacOS/RetroArch");
        let player = "/Applications/RetroArch.app/Contents/MacOS/RetroArch";
        let present = [marker.as_str(), own_app.as_str(), player];
        let p = paths_with_own(Os::MacOs, "/Users/p", env(&[]), own, &present);
        assert_eq!(
            p.retroarch(None),
            Some(PathBuf::from("/Applications/RetroArch.app"))
        );
    }

    #[test]
    fn own_install_has_its_own_cores_info_and_config() {
        let mac_own = "/Users/p/Library/Application Support/pallago/retroarch";
        let mac = paths_with_own(Os::MacOs, "/Users/p", env(&[]), mac_own, &[]);
        let mac_app =
            Path::new("/Users/p/Library/Application Support/pallago/retroarch/RetroArch.app");
        assert!(mac.is_own(mac_app));
        assert!(!mac.is_own(Path::new("/Applications/RetroArch.app")));
        assert_eq!(
            mac.cores_dir(Some(mac_app)),
            Some(PathBuf::from(format!("{mac_own}/cores")))
        );
        assert_eq!(
            mac.info_dir(Some(mac_app)),
            Some(PathBuf::from(format!("{mac_own}/info")))
        );
        assert_eq!(
            mac.own_config(),
            Some(PathBuf::from(format!("{mac_own}/retroarch.cfg")))
        );

        let win_own = r"C:\Users\p\AppData\Roaming\pallago\retroarch";
        let win = paths_with_own(Os::Windows, r"C:\Users\p", env(&[]), win_own, &[]);
        let win_exe = Path::new(
            r"C:\Users\p\AppData\Roaming\pallago\retroarch\RetroArch-Win64\retroarch.exe",
        );
        assert!(win.is_own(win_exe));
        assert_eq!(
            win.cores_dir(Some(win_exe))
                .as_deref()
                .and_then(Path::to_str),
            Some(r"C:\Users\p\AppData\Roaming\pallago\retroarch\cores")
        );
        assert_eq!(
            win.info_dir(Some(win_exe))
                .as_deref()
                .and_then(Path::to_str),
            Some(r"C:\Users\p\AppData\Roaming\pallago\retroarch\info")
        );

        // Under /usr, the own install would look like a distro build, which ships its own info.
        let linux_own = "/usr/share/pallago/retroarch";
        let linux_app = Path::new("/usr/share/pallago/retroarch/squashfs-root/AppRun");
        let linux = paths_with_own(Os::Linux, "/home/p", env(&[]), linux_own, &[]);
        assert!(!linux.ships_core_info(Some(linux_app)));
        assert_eq!(
            linux.cores_dir(Some(linux_app)),
            Some(PathBuf::from("/usr/share/pallago/retroarch/cores"))
        );
        assert_eq!(
            linux.info_dir(Some(linux_app)),
            Some(PathBuf::from("/usr/share/pallago/retroarch/info"))
        );
    }

    #[test]
    fn own_core_needs_the_core_and_its_info_in_own_folders() {
        let game = PlayGame {
            core_file: "mgba_libretro.so".into(),
            core_name: "mGBA".into(),
            console: "Game Boy Advance".into(),
            downloader: "Nintendo - Game Boy Advance (mGBA)".into(),
            link: crate::play_checklist::Link::Bridge,
        };
        let own = "/home/p/.local/share/pallago/retroarch";
        let app = "/home/p/.local/share/pallago/retroarch/squashfs-root/AppRun";
        let core = format!("{own}/cores/mgba_libretro.so");
        let info = format!("{own}/info/mgba_libretro.info");
        let only_core = paths_with_own(Os::Linux, "/home/p", env(&[]), own, &[&core]);
        assert_eq!(only_core.core(&game, Some(Path::new(app))), None);
        let both = paths_with_own(Os::Linux, "/home/p", env(&[]), own, &[&core, &info]);
        assert_eq!(
            both.core(&game, Some(Path::new(app))),
            Some(PathBuf::from(&core))
        );
    }

    #[test]
    fn core_download_url_per_os() {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        assert_eq!(
            core_download_url(Os::MacOs, "mgba_libretro.dylib"),
            format!(
                "https://buildbot.libretro.com/nightly/apple/osx/{arch}/latest/mgba_libretro.dylib.zip"
            ),
        );
        assert_eq!(
            core_download_url(Os::Windows, "mgba_libretro.dll"),
            "https://buildbot.libretro.com/nightly/windows/x86_64/latest/mgba_libretro.dll.zip",
        );
        assert_eq!(
            core_download_url(Os::Linux, "mgba_libretro.so"),
            "https://buildbot.libretro.com/nightly/linux/x86_64/latest/mgba_libretro.so.zip",
        );
    }

    #[test]
    fn retroarch_command_macos_uses_launch_services() {
        let args = vec!["-L".to_string(), "core.so".to_string()];
        let (program, full) =
            retroarch_command(Os::MacOs, Path::new("/Applications/RetroArch.app"), args);
        assert_eq!(program, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            full,
            [
                "-W",
                "-n",
                "-a",
                "/Applications/RetroArch.app",
                "--args",
                "-L",
                "core.so"
            ],
        );
    }

    #[test]
    fn open_retroarch_command_opens_the_app_with_launch_services_on_macos() {
        let (program, args) =
            open_retroarch_command(Os::MacOs, Path::new("/Applications/RetroArch.app"), None);
        assert_eq!(program, PathBuf::from("open"));
        assert_eq!(args, ["-a", "/Applications/RetroArch.app"]);
    }

    #[test]
    fn open_retroarch_command_linux_runs_the_binary_without_arguments() {
        let (program, args) =
            open_retroarch_command(Os::Linux, Path::new("/usr/bin/retroarch"), None);
        assert_eq!(program, PathBuf::from("/usr/bin/retroarch"));
        assert!(args.is_empty());
    }

    // rom-onboarding:
    #[test]
    fn open_retroarch_command_macos_passes_the_config_after_args() {
        let (program, args) = open_retroarch_command(
            Os::MacOs,
            Path::new("/Applications/RetroArch.app"),
            Some(Path::new("/data/retroarch.cfg")),
        );
        assert_eq!(program, PathBuf::from("open"));
        assert_eq!(
            args,
            [
                "-a",
                "/Applications/RetroArch.app",
                "--args",
                "--config",
                "/data/retroarch.cfg"
            ]
        );
    }

    // rom-onboarding:
    #[test]
    fn open_retroarch_command_linux_passes_the_config() {
        let (program, args) = open_retroarch_command(
            Os::Linux,
            Path::new("/usr/bin/retroarch"),
            Some(Path::new("/data/retroarch.cfg")),
        );
        assert_eq!(program, PathBuf::from("/usr/bin/retroarch"));
        assert_eq!(args, ["--config", "/data/retroarch.cfg"]);
    }

    #[test]
    fn retroarch_command_linux_runs_the_binary() {
        let args = vec!["-L".to_string(), "core.so".to_string()];
        let (program, full) = retroarch_command(Os::Linux, Path::new("/usr/bin/retroarch"), args);
        assert_eq!(program, PathBuf::from("/usr/bin/retroarch"));
        assert_eq!(full, ["-L", "core.so"]);
    }

    #[tokio::test]
    async fn install_core_extracts_the_core() {
        let file = "mgba_libretro.so";
        let url = core_download_url(Os::Linux, file);
        let fetch = FakeFetch::new();
        fetch.answer(
            &url,
            200,
            zip_with(&[("README.txt", b"notes"), (file, b"core bytes")]),
        );
        let dir = temp_dir("install-core");
        let cores = dir.join("cores");

        let installed = install_core(&*fetch, &url, &cores, file).await.unwrap();

        assert_eq!(installed, cores.join(file));
        assert_eq!(std::fs::read(&installed).unwrap(), b"core bytes");
        assert_eq!(fetch.asked(), vec![url]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn install_core_fails_on_404() {
        let fetch = FakeFetch::new(); // an unknown URL answers 404
        let dir = temp_dir("install-core-404");
        let result = install_core(
            &*fetch,
            "https://example.test/missing.zip",
            &dir,
            "mgba_libretro.so",
        )
        .await;
        assert!(result.is_err());
        assert!(!dir.join("mgba_libretro.so").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn core_info_file_drops_the_core_extension() {
        assert_eq!(core_info_file("mgba_libretro.dylib"), "mgba_libretro.info");
        assert_eq!(core_info_file("mgba_libretro.dll"), "mgba_libretro.info");
        assert_eq!(core_info_file("mgba_libretro.so"), "mgba_libretro.info");
    }

    #[test]
    fn info_dir_macos() {
        let dir = paths(Os::MacOs, "/Users/p", env(&[]), &[]).info_dir(None);
        assert_eq!(
            dir.as_deref().and_then(Path::to_str),
            Some("/Users/p/Library/Application Support/RetroArch/info")
        );
    }

    #[test]
    fn info_dir_windows_sits_beside_retroarch() {
        let p = paths(Os::Windows, r"C:\Users\p", env(&[]), &[]);
        let exe = Path::new(r"C:\RetroArch-Win64\retroarch.exe");
        assert_eq!(
            p.info_dir(Some(exe)).as_deref().and_then(Path::to_str),
            Some(r"C:\RetroArch-Win64\info")
        );
        assert_eq!(p.info_dir(None), None);
    }

    #[test]
    fn info_dir_linux_official_is_the_cores_folder() {
        let p = paths(Os::Linux, "/home/p", env(&[]), &[]);
        assert_eq!(
            p.info_dir(None),
            Some(PathBuf::from("/home/p/.config/retroarch/cores"))
        );
    }

    #[test]
    fn builds_that_ship_their_own_core_info() {
        let linux = paths(Os::Linux, "/home/p", env(&[]), &[]);
        // The flatpak and distro packages read a read-only info folder that already has mGBA's file.
        for shipped in [
            "/var/lib/flatpak/exports/bin/org.libretro.RetroArch",
            "/usr/bin/retroarch",
            "/usr/games/retroarch",
        ] {
            assert!(linux.ships_core_info(Some(Path::new(shipped))), "{shipped}");
            assert_eq!(linux.info_dir(Some(Path::new(shipped))), None, "{shipped}");
        }
        // The official AppImage, source builds and anything in the home folder get Pallago's file.
        for official in [
            "/home/p/Downloads/RetroArch-Linux-x86_64.AppImage",
            "/usr/local/bin/retroarch",
            "/opt/retroarch/retroarch",
            "/usrx/bin/retroarch",
        ] {
            assert!(
                !linux.ships_core_info(Some(Path::new(official))),
                "{official}"
            );
            assert!(
                linux.info_dir(Some(Path::new(official))).is_some(),
                "{official}"
            );
        }
        assert!(!linux.ships_core_info(None));
        let mac = paths(Os::MacOs, "/Users/p", env(&[]), &[]);
        assert!(!mac.ships_core_info(Some(Path::new("/usr/bin/retroarch"))));
        let win = paths(Os::Windows, r"C:\Users\p", env(&[]), &[]);
        assert!(!win.ships_core_info(Some(Path::new("/usr/bin/retroarch"))));
    }

    #[test]
    fn core_of_a_build_that_ships_its_info_needs_only_the_core_file() {
        let game = PlayGame {
            core_file: "mgba_libretro.so".into(),
            core_name: "mGBA".into(),
            console: "Game Boy Advance".into(),
            downloader: "Nintendo - Game Boy Advance (mGBA)".into(),
            link: crate::play_checklist::Link::Bridge,
        };
        let core = "/home/p/.config/retroarch/cores/mgba_libretro.so";
        let p = paths(Os::Linux, "/home/p", env(&[]), &[core]);
        let apt = Path::new("/usr/bin/retroarch");
        assert_eq!(p.core(&game, Some(apt)), Some(PathBuf::from(core)));
        // The official build still needs the info file next to the core.
        let appimage = Path::new("/home/p/RetroArch.AppImage");
        assert_eq!(p.core(&game, Some(appimage)), None);
    }

    #[test]
    fn core_needs_its_info_file_too() {
        let game = PlayGame {
            core_file: "mgba_libretro.so".into(),
            core_name: "mGBA".into(),
            console: "Game Boy Advance".into(),
            downloader: "Nintendo - Game Boy Advance (mGBA)".into(),
            link: crate::play_checklist::Link::Bridge,
        };
        let core = "/home/p/.config/retroarch/cores/mgba_libretro.so";
        let info = "/home/p/.config/retroarch/cores/mgba_libretro.info";
        let only_core = paths(Os::Linux, "/home/p", env(&[]), &[core]);
        assert_eq!(only_core.core(&game, None), None);
        let both = paths(Os::Linux, "/home/p", env(&[]), &[core, info]);
        assert_eq!(both.core(&game, None), Some(PathBuf::from(core)));
    }

    #[tokio::test]
    async fn install_core_info_extracts_the_info_and_drops_a_stale_cache() {
        let fetch = FakeFetch::new();
        fetch.answer(
            CORE_INFO_URL,
            200,
            zip_with(&[
                ("README.txt", b"notes"),
                ("mgba_libretro.info", b"info text"),
                ("snes9x_libretro.info", b"other core"),
            ]),
        );
        let dir = temp_dir("install-core-info");
        let info_dir = dir.join("info");
        std::fs::create_dir_all(&info_dir).unwrap();
        std::fs::write(info_dir.join("core_info.cache"), b"broken entry").unwrap();

        let installed = install_core_info(&*fetch, &info_dir, "mgba_libretro.dylib")
            .await
            .unwrap();

        assert_eq!(installed, info_dir.join("mgba_libretro.info"));
        assert_eq!(std::fs::read(&installed).unwrap(), b"info text");
        assert!(!info_dir.join("core_info.cache").exists());
        assert_eq!(fetch.asked(), vec![CORE_INFO_URL.to_string()]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn install_core_info_fails_on_404() {
        let fetch = FakeFetch::new(); // an unknown URL answers 404
        let dir = temp_dir("install-core-info-404");
        let result = install_core_info(&*fetch, &dir, "mgba_libretro.so").await;
        assert!(result.is_err());
        assert!(!dir.join("mgba_libretro.info").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quit_retroarch_sends_quit_twice() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let port = receiver.local_addr().unwrap().port();

        quit_retroarch_at(port);

        let mut buf = [0u8; 16];
        for _ in 0..2 {
            let (n, _) = receiver.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], b"QUIT");
        }
    }
}
