//! The RetroArch pallago installs for a player who has none: a pinned official build from
//! libretro's buildbot, checked by size and SHA-256, unpacked into `<app data>/retroarch`.

use crate::api::RecipeProgress;
use crate::community::{DownloadError, download_checked};
use crate::recipe::MAX_RECIPE_DOWNLOAD;
use crate::recipe_setup::{RunResult, RunSpec, Runner};
use crate::seams::{Fetch, Os};
use sevenz_rust2::{ArchiveReader, Password};
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::time::Duration;

const VERSION: &str = "1.22.2";
const BASE: &str = "https://buildbot.libretro.com/stable/1.22.2/";
const UNPACK_FAILED: &str = "pallago couldn't unpack RetroArch.";
const UNPACKING: &str = "Unpacking RetroArch";

/// One pinned build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetroArchBuild {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// The pinned build for this OS, or None where there is no official one (Linux not on x86_64).
pub fn pinned(os: Os) -> Option<RetroArchBuild> {
    let (file, size, sha256) = match os {
        Os::MacOs => (
            "apple/osx/universal/RetroArch_Metal.dmg",
            232_801_022,
            "81b79121ba26d539064ae13b4d0419a120c3d165afbe656cf5f5412b15fdb434",
        ),
        Os::Windows => (
            "windows/x86_64/RetroArch.7z",
            202_509_078,
            "b2139b1d0f9d4526dc6b5ce23cbb3efdc766096fa6f2c3df016818b486ac6372",
        ),
        Os::Linux if cfg!(target_arch = "x86_64") => (
            "linux/x86_64/RetroArch.7z",
            179_361_448,
            "7d62da9a21397d6e1b9490785cedbeafd262781b50115076736fbe8a77ef30e9",
        ),
        Os::Linux => return None,
    };
    Some(RetroArchBuild {
        version: VERSION.to_string(),
        url: format!("{BASE}{file}"),
        size,
        sha256: sha256.to_string(),
    })
}

/// Downloads, checks and unpacks `build` into `own_dir` (`<app data>/retroarch`), replacing what is
/// there, and returns the installed RetroArch: the app on macOS, the program elsewhere.
/// `report` hears each stage. The error is one plain sentence for the player.
pub async fn install(
    fetch: &dyn Fetch,
    runner: &dyn Runner,
    os: Os,
    build: &RetroArchBuild,
    own_dir: &Path,
    report: &(dyn Fn(RecipeProgress) + Send + Sync),
) -> Result<PathBuf, String> {
    let size = build.size;
    let stage = format!("Downloading RetroArch {}", build.version);
    report(RecipeProgress {
        stage: stage.clone(),
        done: 0,
        total: size,
    });
    let bytes = download_checked(
        fetch,
        &build.url,
        size,
        &build.sha256,
        MAX_RECIPE_DOWNLOAD,
        "RetroArch",
        &|got| {
            report(RecipeProgress {
                stage: stage.clone(),
                done: got.min(size),
                total: size,
            })
        },
    )
    .await
    .map_err(|e| match e {
        DownloadError::Mismatch => "The RetroArch download wasn't the file pallago expected, so pallago didn't use it. Try again.".to_string(),
        DownloadError::Refused(message) => message,
    })?;

    report(RecipeProgress {
        stage: UNPACKING.to_string(),
        done: 0,
        total: 0,
    });
    let partial = own_dir.with_file_name("retroarch.partial");
    let _ = fs::remove_dir_all(&partial);
    let unpacked = match fs::create_dir_all(&partial) {
        Ok(()) => unpack(runner, os, build, &bytes, &partial).await,
        Err(e) => Err(format!("{UNPACK_FAILED} ({e})")),
    };
    let program = match unpacked {
        Ok(program) => program,
        Err(message) => {
            let _ = fs::remove_dir_all(&partial);
            return Err(message);
        }
    };
    // The old folder is set aside, not deleted, so a failed swap puts it back intact.
    // shortcut: a crash between the swap and the carry-over leaves saves in retroarch.old, which the
    // next install removes; fine for a window of milliseconds, revisit if installs grow steps here.
    let old = own_dir.with_file_name("retroarch.old");
    let _ = fs::remove_dir_all(&old);
    let had_old = fs::rename(own_dir, &old).is_ok();
    if let Err(e) = fs::rename(&partial, own_dir) {
        let _ = fs::remove_dir_all(&partial);
        if had_old {
            let _ = fs::rename(&old, own_dir);
        }
        eprintln!("retroarch: rename to {}: {e}", own_dir.display());
        return Err("pallago couldn't set RetroArch up in its own folder.".to_string());
    }
    // Keep the player's saves, states and cores; only the program and its marker are replaced.
    if had_old {
        if let Ok(entries) = fs::read_dir(&old) {
            for entry in entries.flatten() {
                let to = own_dir.join(entry.file_name());
                if !to.exists() {
                    let _ = fs::rename(entry.path(), to);
                }
            }
        }
        let _ = fs::remove_dir_all(&old);
    }
    Ok(own_dir.join(program))
}

/// Unpacks the checked bytes into `partial` and writes `installed.json` last. Returns the installed
/// program's path relative to `partial`.
async fn unpack(
    runner: &dyn Runner,
    os: Os,
    build: &RetroArchBuild,
    bytes: &[u8],
    partial: &Path,
) -> Result<String, String> {
    let program = match os {
        Os::MacOs => unpack_dmg(runner, bytes, partial).await?,
        Os::Windows => {
            // shortcut: unpacks on the async thread (seconds on the real archive); move to spawn_blocking if the screen stalls.
            unpack_7z(bytes, partial)?;
            "RetroArch-Win64/retroarch.exe".to_string()
        }
        Os::Linux => {
            unpack_7z(bytes, partial)?;
            let appimage = partial.join("RetroArch-Linux-x86_64/RetroArch-Linux-x86_64.AppImage");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&appimage, fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
            }
            // 7z doesn't keep the execute bit, and extracting avoids needing FUSE 2.
            let extract = RunSpec {
                program: appimage,
                args: vec!["--appimage-extract".to_string()],
                dir: partial.to_path_buf(),
                timeout: Duration::from_secs(300),
            };
            check_run("extracting the AppImage", runner.run(extract).await)?;
            "squashfs-root/AppRun".to_string()
        }
    };
    if !partial.join(&program).exists() {
        eprintln!("retroarch: {program} is missing after unpacking");
        return Err(UNPACK_FAILED.to_string());
    }
    let installed = serde_json::json!({"version": build.version, "sha256": build.sha256});
    fs::write(partial.join("installed.json"), installed.to_string())
        .map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
    Ok(program)
}

/// Mounts the disc image read-only, copies the app out, and always unmounts it again.
async fn unpack_dmg(runner: &dyn Runner, bytes: &[u8], partial: &Path) -> Result<String, String> {
    let dmg = partial.join("RetroArch.dmg");
    let mnt = partial.join("mnt");
    let app = partial.join("RetroArch.app");
    let work = async {
        fs::write(&dmg, bytes).map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
        fs::create_dir_all(&mnt).map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
        let attach = hdiutil(
            &["attach", "-nobrowse", "-readonly", "-mountpoint"],
            &mnt,
            &dmg,
            partial,
        );
        check_run("attaching the disc image", runner.run(attach).await)?;
        let copy = RunSpec {
            program: PathBuf::from("/usr/bin/ditto"),
            args: vec![
                mnt.join("RetroArch.app").display().to_string(),
                app.display().to_string(),
            ],
            dir: partial.to_path_buf(),
            timeout: Duration::from_secs(300),
        };
        check_run("copying the app", runner.run(copy).await)
    }
    .await;
    // Always unmount, even when the copy failed; a failed unmount leaves the mount, not the install.
    let detach = RunSpec {
        program: PathBuf::from("/usr/bin/hdiutil"),
        args: vec!["detach".to_string(), mnt.display().to_string()],
        dir: partial.to_path_buf(),
        timeout: Duration::from_secs(300),
    };
    if let Err(e) = check_run("detaching the disc image", runner.run(detach).await) {
        eprintln!("retroarch: {e}");
    }
    let _ = fs::remove_dir(&mnt);
    let _ = fs::remove_file(&dmg);
    work?;
    Ok("RetroArch.app".to_string())
}

fn hdiutil(options: &[&str], mnt: &Path, dmg: &Path, dir: &Path) -> RunSpec {
    let mut args: Vec<String> = options.iter().map(|s| s.to_string()).collect();
    args.push(mnt.display().to_string());
    args.push(dmg.display().to_string());
    RunSpec {
        program: PathBuf::from("/usr/bin/hdiutil"),
        args,
        dir: dir.to_path_buf(),
        timeout: Duration::from_secs(300),
    }
}

/// A program's run must end with exit code 0 and not time out; otherwise the details go to the log.
fn check_run(what: &str, result: io::Result<RunResult>) -> Result<(), String> {
    match result {
        Ok(RunResult {
            code: Some(0),
            timed_out: false,
            ..
        }) => Ok(()),
        Ok(run) => {
            eprintln!(
                "retroarch: {what}: exit {:?}, timed out {}: {}",
                run.code,
                run.timed_out,
                String::from_utf8_lossy(&run.output)
            );
            Err(UNPACK_FAILED.to_string())
        }
        Err(e) => {
            eprintln!("retroarch: {what}: {e}");
            Err(UNPACK_FAILED.to_string())
        }
    }
}

/// Unpacks a 7z archive into `dest`. The archive is refused at the first entry whose name could
/// leave `dest`, and whatever was already written is removed with the partial folder. Only plain
/// files and folders are made; links are not.
fn unpack_7z(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let refused = || "The RetroArch download isn't the archive pallago expected.".to_string();
    let mut archive = ArchiveReader::new(Cursor::new(bytes), Password::empty()).map_err(|e| {
        eprintln!("retroarch: {e}");
        refused()
    })?;
    archive
        .for_each_entries(|entry, data| {
            let name = entry.name();
            if !safe_entry_name(name) {
                return Err(sevenz_rust2::Error::Other(
                    format!("unsafe entry name {name:?}").into(),
                ));
            }
            let path = dest.join(name);
            if entry.is_directory() {
                fs::create_dir_all(&path)?;
                return Ok(true);
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = fs::File::create(&path)?;
            io::copy(data, &mut file)?;
            Ok(true)
        })
        .map_err(|e| {
            eprintln!("retroarch: {e}");
            refused()
        })
}

/// A relative name with no `..`, no leading slash or backslash, and no drive letter.
fn safe_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['/', '\\'])
        && !name.contains(':')
        && !name.split(['/', '\\']).any(|part| part == "..")
}

/// The folders and files pallago's RetroArch is pointed at, relative to its own folder, in the
/// order the config names them. A relative name with an extension is a file; its folder is made.
/// RetroArch ignores a save or state folder that doesn't exist yet and falls back to
/// ~/Documents/RetroArch, so `write_config` makes every one of them before RetroArch starts.
const FOLDER_KEYS: &[(&str, &str)] = &[
    ("libretro_directory", "cores"),
    ("libretro_info_path", "info"),
    ("system_directory", "system"),
    ("savefile_directory", "saves"),
    ("savestate_directory", "states"),
    ("playlist_directory", "playlists"),
    ("rgui_config_directory", "config"),
    ("input_remapping_directory", "config/remaps"),
    ("cache_directory", "cache"),
    ("log_dir", "logs"),
    ("thumbnails_directory", "thumbnails"),
    ("core_assets_directory", "downloads"),
    ("screenshot_directory", "screenshots"),
    ("content_history_path", "content_history.lpl"),
    ("content_favorites_path", "content_favorites.lpl"),
    // snes-sni: the other folders and files RetroArch 1.22.2 may create or write into.
    // Deliberately not redirected: joypad_autoconfig_dir, which RetroArch reads for the player's
    // controller profiles while a game runs; pointing it here would hide them.
    // RetroArch also creates its default `config` folder before any --config is read, so no key
    // can stop that one.
    ("cheat_database_path", "cheats"),
    ("content_database_path", "database/rdb"),
    ("audio_filter_dir", "filters/audio"),
    ("video_filter_dir", "filters/video"),
    ("video_shader_dir", "shaders"),
    ("overlay_directory", "overlays"),
    ("osk_overlay_directory", "overlays/keyboards"),
    ("dynamic_wallpapers_directory", "wallpapers"),
    ("recording_output_directory", "recordings"),
    ("recording_config_directory", "records_config"),
    ("runtime_log_directory", "logs/runtime"),
    ("content_history_directory", "playlists"),
    ("content_favorites_directory", "playlists"),
    ("content_image_history_directory", "playlists"),
    ("content_music_history_directory", "playlists"),
    ("content_video_directory", "playlists"),
    ("content_image_history_path", "content_image_history.lpl"),
    ("content_music_history_path", "content_music_history.lpl"),
    ("content_video_history_path", "content_video_history.lpl"),
    ("core_options_path", "config/retroarch-core-options.cfg"),
    ("bottom_assets_directory", "assets/bottom"),
    ("rgui_browser_directory", "downloads"),
    ("bundle_assets_dst_path", "assets"),
    ("assets_directory", "assets"),
];

/// The keys `config_text` writes for `os`. Linux sets `assets_directory` itself, inside the
/// AppImage's home folder, so the shared entry is left out there.
fn folder_keys(os: Os) -> impl Iterator<Item = (&'static str, &'static str)> {
    FOLDER_KEYS
        .iter()
        .copied()
        .filter(move |(key, _)| !(os == Os::Linux && *key == "assets_directory"))
}

/// The folder `write_config` makes for `rel` under `own_dir`: the path itself, or its parent for a file.
fn folder_of(own_dir: &Path, rel: &str) -> PathBuf {
    let target = own_dir.join(rel);
    if Path::new(rel).extension().is_some() {
        target.parent().unwrap_or(own_dir).to_path_buf()
    } else {
        target
    }
}

/// Makes the folders the config names, then writes the config to `config`.
pub fn write_config(os: Os, own_dir: &Path, config: &Path) -> std::io::Result<()> {
    for (_, rel) in folder_keys(os) {
        fs::create_dir_all(folder_of(own_dir, rel))?;
    }
    fs::write(config, config_text(os, own_dir))
}

pub fn config_text(os: Os, own_dir: &Path) -> String {
    let path = |rel: &str| own_dir.join(rel).display().to_string();
    // RetroArch writes these beside its default config unless told otherwise; pallago's copy must never touch a player's own RetroArch folder.
    let mut lines = vec![
        "network_cmd_enable = \"true\"".to_string(),
        "network_cmd_port = \"55355\"".to_string(),
        "config_save_on_exit = \"false\"".to_string(),
    ];
    lines.extend(folder_keys(os).map(|(key, rel)| format!("{key} = \"{}\"", path(rel))));
    lines.push("pause_nonactive = \"false\"".to_string());
    if os == Os::MacOs {
        // The macOS build unpacks its bundled assets into ~/Library/Application Support/RetroArch, the
        // player's own folder; RGUI needs no assets, so pallago's copy unpacks nothing.
        lines.push("bundle_assets_extract_enable = \"false\"".to_string());
        lines.push("menu_driver = \"rgui\"".to_string());
    }
    if os == Os::Linux {
        lines.push(format!(
            "assets_directory = \"{}\"",
            path("RetroArch-Linux-x86_64/RetroArch-Linux-x86_64.AppImage.home/.config/retroarch/assets")
        ));
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::sha256_hex as sha;
    use crate::testing::{FakeFetch, temp_dir};
    use std::sync::Mutex;

    /// Recorded runs; the fake tools make the files a real program would.
    #[derive(Default)]
    struct FakeTools {
        calls: Mutex<Vec<RunSpec>>,
        /// A program whose path contains this exits 1.
        fail: Option<&'static str>,
    }

    impl FakeTools {
        fn failing(program: &'static str) -> FakeTools {
            FakeTools {
                fail: Some(program),
                ..FakeTools::default()
            }
        }

        fn programs(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|c| c.program.display().to_string())
                .collect()
        }
    }

    impl Runner for FakeTools {
        fn run(&self, spec: RunSpec) -> crate::seams::BoxFuture<'_, io::Result<RunResult>> {
            self.calls.lock().unwrap().push(spec.clone());
            let program = spec.program.display().to_string();
            let fail = self.fail.is_some_and(|f| program.contains(f));
            let code = if fail { 1 } else { 0 };
            if !fail {
                if program == "/usr/bin/hdiutil" && spec.args[0] == "attach" {
                    let mnt = PathBuf::from(&spec.args[4]);
                    let exe = mnt.join("RetroArch.app/Contents/MacOS/RetroArch");
                    fs::create_dir_all(exe.parent().unwrap()).unwrap();
                    fs::write(exe, "exe").unwrap();
                } else if program == "/usr/bin/ditto" {
                    let app = PathBuf::from(&spec.args[1]);
                    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
                    fs::write(app.join("Contents/MacOS/RetroArch"), "exe").unwrap();
                } else if spec.args == ["--appimage-extract"] {
                    let root = spec.dir.join("squashfs-root");
                    fs::create_dir_all(&root).unwrap();
                    fs::write(root.join("AppRun"), "run").unwrap();
                }
            }
            Box::pin(async move {
                Ok(RunResult {
                    code: Some(code),
                    timed_out: false,
                    output: b"log".to_vec(),
                })
            })
        }
    }

    /// A build whose size and hash match `bytes`, served at a stable buildbot URL.
    fn build_for(bytes: &[u8]) -> RetroArchBuild {
        RetroArchBuild {
            version: "1.22.2".to_string(),
            url: "https://buildbot.libretro.com/stable/1.22.2/test/RetroArch.bin".to_string(),
            size: bytes.len() as u64,
            sha256: sha(bytes),
        }
    }

    const LINUX_7Z: &[u8] = include_bytes!("testdata/retroarch-linux.7z");
    const WINDOWS_7Z: &[u8] = include_bytes!("testdata/retroarch-windows.7z");
    /// Holds `RetroArch-Win64/retroarch.exe` and then `../escape.txt`.
    const EVIL_7Z: &[u8] = include_bytes!("testdata/evil.7z");

    #[test]
    fn pins_are_official_stable_builds_within_the_limit() {
        for os in [Os::MacOs, Os::Windows, Os::Linux] {
            let Some(build) = pinned(os) else {
                assert_eq!(os, Os::Linux);
                continue;
            };
            assert!(
                crate::community::retroarch_stable_build(&build.url),
                "{}",
                build.url
            );
            assert!(build.url.starts_with(BASE));
            assert!(build.size <= MAX_RECIPE_DOWNLOAD);
            assert_eq!(build.sha256.len(), 64);
            assert!(
                build
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
    }

    #[test]
    fn unsafe_entry_names_are_refused() {
        assert!(safe_entry_name("RetroArch-Win64/retroarch.exe"));
        for bad in [
            "",
            "/etc/x",
            "\\x",
            "../escape.txt",
            "a/../../b",
            "C:/x",
            "a\\..\\b",
        ] {
            assert!(!safe_entry_name(bad), "{bad}");
        }
    }

    // snes-sni: every key that must point under own_dir. Removing a line from config_text fails here.
    const REDIRECTED: &[&str] = &[
        "libretro_directory",
        "libretro_info_path",
        "system_directory",
        "savefile_directory",
        "savestate_directory",
        "playlist_directory",
        "rgui_config_directory",
        "input_remapping_directory",
        "cache_directory",
        "log_dir",
        "thumbnails_directory",
        "core_assets_directory",
        "screenshot_directory",
        "content_history_path",
        "content_favorites_path",
        "assets_directory",
        "cheat_database_path",
        "content_database_path",
        "audio_filter_dir",
        "video_filter_dir",
        "video_shader_dir",
        "overlay_directory",
        "osk_overlay_directory",
        "dynamic_wallpapers_directory",
        "recording_output_directory",
        "recording_config_directory",
        "runtime_log_directory",
        "content_history_directory",
        "content_favorites_directory",
        "content_image_history_directory",
        "content_music_history_directory",
        "content_video_directory",
        "content_image_history_path",
        "content_music_history_path",
        "content_video_history_path",
        "core_options_path",
        "bottom_assets_directory",
        "rgui_browser_directory",
        "bundle_assets_dst_path",
    ];

    /// snes-sni: writes the config for every OS and makes each folder the list names, and the
    /// folder of each file it names.
    #[test]
    fn snes_sni_write_config_makes_every_folder_it_names() {
        for os in [Os::MacOs, Os::Windows, Os::Linux] {
            let own = temp_dir("retroarch-config").join("retroarch");
            let cfg = own.join("retroarch.cfg");
            write_config(os, &own, &cfg).unwrap();
            let text = fs::read_to_string(&cfg).unwrap();
            for (key, rel) in folder_keys(os) {
                assert!(folder_of(&own, rel).is_dir(), "{os:?} {key}: {rel}");
                assert!(text.contains(&format!("\"{}\"", own.join(rel).display())));
            }
            assert!(own.join("database/rdb").is_dir());
            assert!(own.join("config").is_dir());
            fs::remove_dir_all(own.parent().unwrap()).unwrap();
        }
    }

    /// snes-sni: the player's joypad profiles folder must stay out of pallago's config.
    #[test]
    fn snes_sni_joypad_autoconfig_is_not_redirected() {
        for os in [Os::MacOs, Os::Windows, Os::Linux] {
            let text = config_text(os, Path::new("/data/retroarch"));
            assert!(!text.contains("joypad_autoconfig_dir"), "{os:?}");
        }
    }

    /// snes-sni: every folder-like key points under own_dir, and none is missing from the config.
    #[test]
    fn snes_sni_every_folder_key_is_under_own_dir() {
        let own = Path::new("/data/retroarch");
        for os in [Os::MacOs, Os::Windows, Os::Linux] {
            let mut seen = Vec::new();
            for line in config_text(os, own).lines() {
                let Some((key, value)) = line.split_once(" = ") else {
                    continue;
                };
                let value = value.trim_matches('"');
                let folder_like = key.ends_with("_directory")
                    || key.ends_with("_dir")
                    || key.ends_with("_path")
                    || matches!(
                        key,
                        "log_dir" | "libretro_info_path" | "bundle_assets_dst_path"
                    );
                if folder_like {
                    assert!(
                        // Path comparison, so Windows' `\` from join matches too.
                        Path::new(value).starts_with(own) && Path::new(value) != own,
                        "{os:?} {key} = {value}"
                    );
                    seen.push(key.to_string());
                }
            }
            for key in REDIRECTED {
                assert!(seen.iter().any(|s| s == key), "{os:?} lacks {key}");
            }
        }
    }

    #[test]
    fn config_names_the_folders_under_own_dir() {
        let own = Path::new("/data/retroarch");
        let text = config_text(Os::MacOs, own);
        assert!(text.ends_with('\n'));
        for line in [
            "network_cmd_enable = \"true\"",
            "network_cmd_port = \"55355\"",
            "config_save_on_exit = \"false\"",
        ] {
            assert!(text.contains(line), "{line}");
        }
        for dir in ["cores", "info", "system", "saves", "states", "playlists"] {
            assert!(
                text.contains(&format!("\"{}\"", own.join(dir).display())),
                "{dir}"
            );
        }
        // snes-sni: macOS and Windows point assets at pallago's folder; Linux keeps its own line.
        assert!(text.contains(&format!(
            "assets_directory = \"{}\"",
            own.join("assets").display()
        )));
        let linux = config_text(Os::Linux, own);
        assert_eq!(
            linux
                .lines()
                .filter(|l| l.starts_with("assets_directory = "))
                .count(),
            1
        );
        assert!(text.contains("bundle_assets_extract_enable = \"false\""));
        assert!(text.contains("menu_driver = \"rgui\""));
        assert!(!config_text(Os::Windows, own).contains("bundle_assets_extract"));
        assert!(text.contains(&format!(
            "rgui_config_directory = \"{}\"",
            own.join("config").display()
        )));
        assert!(text.contains(&format!(
            "cache_directory = \"{}\"",
            own.join("cache").display()
        )));
        assert!(text.contains("pause_nonactive = \"false\""));
    }

    /// Opt-in: downloads and installs the real pinned build into $PALLAGO_REAL_INSTALL_DIR/retroarch.
    /// `PALLAGO_REAL_INSTALL_DIR=/tmp/x cargo test -p pallago-core real_install -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn real_install() {
        let Ok(dir) = std::env::var("PALLAGO_REAL_INSTALL_DIR") else {
            return;
        };
        let fetch = crate::community::CommunityFetch::with_limit(MAX_RECIPE_DOWNLOAD);
        let runner = crate::recipe_setup::ProcessRunner;
        let os = Os::current();
        let build = pinned(os).unwrap();
        let own_dir = Path::new(&dir).join("retroarch");
        let program = install(&fetch, &runner, os, &build, &own_dir, &|p| {
            eprintln!("{} {}/{}", p.stage, p.done, p.total)
        })
        .await
        .unwrap();
        println!("installed: {}", program.display());
        assert!(own_dir.join("installed.json").exists());
        let cfg = own_dir.join("retroarch.cfg");
        write_config(os, &own_dir, &cfg).unwrap();
        println!("config: {}", cfg.display());
    }

    #[tokio::test]
    async fn macos_install_mounts_copies_and_detaches() {
        let bytes = b"fake dmg".to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let tools = FakeTools::default();
        let root = temp_dir("retroarch-mac");
        let own = root.join("retroarch");
        let stages = Mutex::new(Vec::new());
        let installed = install(fetch.as_ref(), &tools, Os::MacOs, &build, &own, &|p| {
            stages.lock().unwrap().push((p.stage, p.done, p.total))
        })
        .await
        .unwrap();
        assert_eq!(installed, own.join("RetroArch.app"));
        assert!(own.join("installed.json").exists());
        assert!(!root.join("retroarch.partial").exists());
        assert!(!own.join("RetroArch.dmg").exists());
        assert_eq!(
            tools.programs(),
            ["/usr/bin/hdiutil", "/usr/bin/ditto", "/usr/bin/hdiutil"]
        );
        let stages = stages.lock().unwrap();
        assert_eq!(
            stages[0],
            ("Downloading RetroArch 1.22.2".to_string(), 0, build.size)
        );
        assert_eq!(stages.last().unwrap().0, UNPACKING);
        assert_eq!(stages.last().unwrap().1, 0);
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn detach_runs_when_the_copy_fails_and_nothing_is_left() {
        let bytes = b"fake dmg".to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let tools = FakeTools::failing("ditto");
        let root = temp_dir("retroarch-mac-fail");
        let own = root.join("retroarch");
        let error = install(fetch.as_ref(), &tools, Os::MacOs, &build, &own, &|_| {})
            .await
            .unwrap_err();
        assert_eq!(error, UNPACK_FAILED);
        assert_eq!(tools.programs().last().unwrap(), "/usr/bin/hdiutil");
        assert!(!root.join("retroarch.partial").exists());
        assert!(!own.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn linux_install_unpacks_the_archive_and_extracts_the_appimage() {
        let bytes = LINUX_7Z.to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let tools = FakeTools::default();
        let root = temp_dir("retroarch-linux");
        let own = root.join("retroarch");
        let installed = install(fetch.as_ref(), &tools, Os::Linux, &build, &own, &|_| {})
            .await
            .unwrap();
        assert_eq!(installed, own.join("squashfs-root/AppRun"));
        assert!(own.join("RetroArch-Linux-x86_64/readme.txt").exists());
        assert!(own.join("installed.json").exists());
        assert_eq!(tools.programs().len(), 1);
        assert!(tools.programs()[0].ends_with("RetroArch-Linux-x86_64.AppImage"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn windows_install_unpacks_the_program() {
        let bytes = WINDOWS_7Z.to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let tools = FakeTools::default();
        let root = temp_dir("retroarch-win");
        let own = root.join("retroarch");
        let installed = install(fetch.as_ref(), &tools, Os::Windows, &build, &own, &|_| {})
            .await
            .unwrap();
        assert_eq!(installed, own.join("RetroArch-Win64/retroarch.exe"));
        assert!(own.join("RetroArch-Win64/info/mgba_libretro.info").exists());
        assert!(tools.programs().is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn a_reinstall_keeps_the_players_saves() {
        let bytes = WINDOWS_7Z.to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let root = temp_dir("retroarch-reinstall");
        let own = root.join("retroarch");
        fs::create_dir_all(own.join("saves")).unwrap();
        fs::write(own.join("saves/game.srm"), b"save bytes").unwrap();
        fs::write(own.join("installed.json"), "old").unwrap();
        install(
            fetch.as_ref(),
            &FakeTools::default(),
            Os::Windows,
            &build,
            &own,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(fs::read(own.join("saves/game.srm")).unwrap(), b"save bytes");
        assert_ne!(
            fs::read_to_string(own.join("installed.json")).unwrap(),
            "old"
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn an_archive_with_an_escaping_entry_is_refused_and_cleaned_up() {
        let bytes = EVIL_7Z.to_vec();
        let build = build_for(&bytes);
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes);
        let root = temp_dir("retroarch-evil-root");
        let own = root.join("retroarch");
        let error = install(
            fetch.as_ref(),
            &FakeTools::default(),
            Os::Windows,
            &build,
            &own,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            "The RetroArch download isn't the archive pallago expected."
        );
        assert!(!root.join("escape.txt").exists());
        assert!(!own.join("RetroArch-Win64").exists());
        assert!(!root.join("retroarch.partial").exists());
        assert!(!own.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn a_checksum_mismatch_or_a_refused_url_leaves_nothing() {
        let bytes = b"fake".to_vec();
        let mut build = build_for(&bytes);
        build.sha256 = sha(b"other");
        let fetch = FakeFetch::new();
        fetch.answer(&build.url, 200, bytes.clone());
        let root = temp_dir("retroarch-mismatch");
        let own = root.join("retroarch");
        let error = install(
            fetch.as_ref(),
            &FakeTools::default(),
            Os::MacOs,
            &build,
            &own,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("wasn't the file pallago expected"),
            "{error}"
        );
        assert!(!root.join("retroarch.partial").exists());
        assert!(!own.exists());

        let mut nightly = build_for(&bytes);
        nightly.url = nightly.url.replace("/stable/", "/nightly/");
        let error = install(
            fetch.as_ref(),
            &FakeTools::default(),
            Os::MacOs,
            &nightly,
            &own,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(error.contains("isn't one"), "{error}");
        assert!(!fetch.asked().iter().any(|u| u.contains("/nightly/")));
        fs::remove_dir_all(&root).unwrap();
    }

    /// The archive pallago pins, unpacked by the crate, when the downloads are on this disk.
    #[test]
    #[ignore = "needs the real archives in /tmp/ra-dl.lFTL"]
    fn real_archives_unpack() {
        let linux = Path::new("/tmp/ra-dl.lFTL/linux/x86_64/RetroArch.7z");
        let windows = Path::new("/tmp/ra-dl.lFTL/windows/x86_64/RetroArch.7z");
        if !linux.exists() || !windows.exists() {
            return;
        }
        let dest = temp_dir("retroarch-real");
        unpack_7z(&fs::read(linux).unwrap(), &dest.join("linux")).unwrap();
        let appimage = dest.join("linux/RetroArch-Linux-x86_64/RetroArch-Linux-x86_64.AppImage");
        assert_eq!(fs::metadata(appimage).unwrap().len(), 10_390_008);
        unpack_7z(&fs::read(windows).unwrap(), &dest.join("windows")).unwrap();
        assert!(dest.join("windows/RetroArch-Win64/retroarch.exe").exists());
        assert!(
            dest.join("windows/RetroArch-Win64/info/mgba_libretro.info")
                .exists()
        );
        fs::remove_dir_all(&dest).unwrap();
    }
}
