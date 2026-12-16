//! SNI, the program Archipelago's SNES clients talk to; it reaches RetroArch through its network
//! commands. pallago downloads a pinned official release into its own data folder and runs it bound
//! to 127.0.0.1 with only its RetroArch driver on.

use crate::api::RecipeProgress;
use crate::community::{DownloadError, download_checked};
use crate::platform::RETROARCH_COMMAND_PORT;
use crate::recipe::MAX_RECIPE_DOWNLOAD;
use crate::recipe_setup::{RunResult, RunSpec, Runner};
use crate::seams::{Fetch, HelperConfig, Os};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Cursor};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The SNI release pallago uses: the one the pinned Archipelago bundles (its setup.py SNI_VERSION).
pub const VERSION: &str = "v0.0.100";
/// SNI's usb2snes WebSocket port, which Archipelago's SNI client connects to.
pub const PORT: u16 = 23074;
const UNPACK_FAILED: &str = "pallago couldn't unpack SNI. Try again.";
const UNPACKING: &str = "Unpacking SNI";
const ARCHIVE: &str = "sni-archive";

/// One pinned build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SniBuild {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// The pinned build for this OS, or None where there is no official one pallago uses.
pub fn pinned(os: Os) -> Option<SniBuild> {
    let (file, size, sha256) = match os {
        Os::MacOs => (
            "sni-v0.0.100-darwin-universal.tar.gz",
            17_314_935,
            "450fbe83ab0a120b92c7a94a80d1ee3c4362d69eae16fe9b483b6edd441e1e51",
        ),
        Os::Windows => (
            "sni-v0.0.100-windows-amd64.zip",
            10_084_810,
            "50e2965fe35c3c3bd9a887e03e6f58c39548eaa30318b3519e22b1cb7ca8d624",
        ),
        Os::Linux if cfg!(target_arch = "x86_64") => (
            "sni-v0.0.100-linux-amd64-notray.tar.xz",
            9_442_636,
            "0c49b540cfa41b6d874e285d8103211602a4a3e8afc9fabac6fb138452cb142e",
        ),
        Os::Linux => return None,
    };
    Some(SniBuild {
        version: VERSION.to_string(),
        url: format!("https://github.com/alttpo/sni/releases/download/{VERSION}/{file}"),
        size,
        sha256: sha256.to_string(),
    })
}

fn program_name(os: Os) -> &'static str {
    if os == Os::Windows { "sni.exe" } else { "sni" }
}

/// Where the installed program lives: `<sni_dir>/<VERSION>/sni` (`sni.exe` on Windows).
pub fn program_path(os: Os, sni_dir: &Path) -> PathBuf {
    sni_dir.join(VERSION).join(program_name(os))
}

/// The installed program, if its file exists.
pub fn installed(os: Os, sni_dir: &Path) -> Option<PathBuf> {
    let program = program_path(os, sni_dir);
    program.is_file().then_some(program)
}

/// Downloads, checks and unpacks `build` into `<sni_dir>/<version>`; returns the program path.
/// `report` hears each stage. The error is one plain sentence for the player.
pub async fn install(
    fetch: &dyn Fetch,
    runner: &dyn Runner,
    os: Os,
    build: &SniBuild,
    sni_dir: &Path,
    report: &(dyn Fn(RecipeProgress) + Send + Sync),
) -> Result<PathBuf, String> {
    let size = build.size;
    let stage = format!("Downloading SNI {}", build.version.trim_start_matches('v'));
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
        "SNI",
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
        DownloadError::Mismatch => "The SNI download wasn't the file pallago expected, so pallago didn't use it. Try again.".to_string(),
        DownloadError::Refused(message) => message,
    })?;

    report(RecipeProgress {
        stage: UNPACKING.to_string(),
        done: 0,
        total: 0,
    });
    let partial = sni_dir.join(format!("{}.partial", build.version));
    let _ = fs::remove_dir_all(&partial);
    let unpacked = match fs::create_dir_all(&partial) {
        Ok(()) => unpack(runner, os, build, &bytes, &partial).await,
        Err(e) => Err(format!("{UNPACK_FAILED} ({e})")),
    };
    if let Err(message) = unpacked {
        let _ = fs::remove_dir_all(&partial);
        return Err(message);
    }

    let version_dir = sni_dir.join(&build.version);
    let _ = fs::remove_dir_all(&version_dir);
    if let Err(e) = fs::rename(&partial, &version_dir) {
        let _ = fs::remove_dir_all(&partial);
        eprintln!("sni: rename to {}: {e}", version_dir.display());
        return Err("pallago couldn't set SNI up in its own folder.".to_string());
    }
    remove_other_versions(sni_dir, &build.version);
    Ok(program_path(os, sni_dir))
}

/// Puts the checked bytes in `partial` as the program file, and checks that it is there.
async fn unpack(
    runner: &dyn Runner,
    os: Os,
    build: &SniBuild,
    bytes: &[u8],
    partial: &Path,
) -> Result<(), String> {
    match os {
        Os::Windows => {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
                .map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
            let mut entry = archive
                .by_name("sni.exe")
                .map_err(|_| UNPACK_FAILED.to_string())?;
            let mut file = fs::File::create(partial.join("sni.exe"))
                .map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
            io::copy(&mut entry, &mut file).map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
        }
        Os::MacOs | Os::Linux => {
            let archive = partial.join(ARCHIVE);
            fs::write(&archive, bytes).map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
            let tar = if os == Os::MacOs {
                "/usr/bin/tar"
            } else {
                "tar"
            };
            let run = RunSpec {
                program: PathBuf::from(tar),
                args: vec![
                    "-xf".to_string(),
                    archive.display().to_string(),
                    "-C".to_string(),
                    partial.display().to_string(),
                    "--strip-components".to_string(),
                    "1".to_string(),
                    format!("{}/sni", archive_top(&build.url)),
                ],
                dir: partial.to_path_buf(),
                timeout: Duration::from_secs(300),
            };
            let result = runner.run(run).await;
            // Removed whether or not tar worked: the archive is never needed again.
            let _ = fs::remove_file(&archive);
            ran_ok("unpacking", result)?;
        }
    }
    let program = partial.join(program_name(os));
    if !program.exists() {
        eprintln!("sni: {} is missing after unpacking", program.display());
        return Err(UNPACK_FAILED.to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{UNPACK_FAILED} ({e})"))?;
    }
    Ok(())
}

/// The folder the archive's files sit in: its file name without the `.tar.gz` or `.tar.xz`.
fn archive_top(url: &str) -> &str {
    let name = url.rsplit('/').next().unwrap_or(url);
    name.strip_suffix(".tar.gz")
        .or_else(|| name.strip_suffix(".tar.xz"))
        .unwrap_or(name)
}

/// A program's run must end with exit code 0 and not time out; otherwise the details go to the log.
fn ran_ok(what: &str, result: io::Result<RunResult>) -> Result<(), String> {
    match result {
        Ok(RunResult {
            code: Some(0),
            timed_out: false,
            ..
        }) => Ok(()),
        Ok(run) => {
            eprintln!(
                "sni: {what}: exit {:?}, timed out {}: {}",
                run.code,
                run.timed_out,
                String::from_utf8_lossy(&run.output)
            );
            Err(UNPACK_FAILED.to_string())
        }
        Err(e) => {
            eprintln!("sni: {what}: {e}");
            Err(UNPACK_FAILED.to_string())
        }
    }
}

/// Removes the other version folders (`v...`) so old releases don't pile up. `home` is kept.
fn remove_other_versions(sni_dir: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(sni_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('v') && name != keep && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// SNI's own config folder (lock file and logs), inside pallago's: `<sni_dir>/home`.
pub fn home(sni_dir: &Path) -> PathBuf {
    sni_dir.join("home")
}

/// Empties `home` (removes and recreates it) so SNI's per-run logs don't pile up. Errors ignored.
pub fn reset_home(home: &Path) {
    let _ = fs::remove_dir_all(home);
    let _ = fs::create_dir_all(home);
}

/// How to start SNI: loopback only, RetroArch driver only, its folders inside `home`.
pub fn launch_config(program: &Path, home: &Path) -> HelperConfig {
    let home = home.display().to_string();
    // SNI writes its lock file and logs under the home folders, so those point into pallago's folder.
    let mut environment: BTreeMap<String, String> = [
        ("SNI_GRPC_LISTEN_HOST", "127.0.0.1".to_string()),
        ("SNI_USB2SNES_LISTEN_ADDRS", format!("127.0.0.1:{PORT}")),
        (
            "SNI_RETROARCH_HOSTS",
            format!("127.0.0.1:{RETROARCH_COMMAND_PORT}"),
        ),
        ("SNI_FXPAKPRO_DISABLE", "true".to_string()),
        ("SNI_EMUNW_DISABLE", "true".to_string()),
        ("SNI_PROXY_DISABLE", "true".to_string()),
        ("HOME", home.clone()),
        ("XDG_CONFIG_HOME", home.clone()),
        ("LOCALAPPDATA", home),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value))
    .collect();
    // process.rs clears the environment before starting SNI, so the search path (and SystemRoot on
    // Windows) is passed through from pallago's own.
    let inherited: &[&str] = if cfg!(windows) {
        &["PATH", "SystemRoot"]
    } else {
        &["PATH"]
    };
    for key in inherited {
        if let Ok(value) = std::env::var(key) {
            environment.insert(key.to_string(), value);
        }
    }
    HelperConfig {
        executable: program.to_path_buf(),
        arguments: Vec::new(),
        working_directory: program.parent().unwrap_or(program).to_path_buf(),
        environment,
    }
}

/// Whether something already listens on 127.0.0.1:`port` (a TCP connect succeeds within 500 ms).
pub fn port_in_use(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::sha256_hex as sha;
    use crate::seams::BoxFuture;
    use crate::testing::{FakeFetch, temp_dir};
    use std::sync::Mutex;

    /// Recorded runs. A tar run makes `sni` in its folder, as extracting the archive would, or
    /// exits 1 when `fail` is set.
    #[derive(Default)]
    struct FakeTar {
        calls: Mutex<Vec<RunSpec>>,
        fail: bool,
    }

    impl FakeTar {
        fn calls(&self) -> Vec<RunSpec> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Runner for FakeTar {
        fn run(&self, spec: RunSpec) -> BoxFuture<'_, io::Result<RunResult>> {
            self.calls.lock().unwrap().push(spec.clone());
            if !self.fail && spec.args.first().is_some_and(|a| a == "-xf") {
                fs::write(spec.dir.join("sni"), "exe").unwrap();
            }
            let code = if self.fail { 1 } else { 0 };
            Box::pin(async move {
                Ok(RunResult {
                    code: Some(code),
                    timed_out: false,
                    output: b"log".to_vec(),
                })
            })
        }
    }

    const MAC_URL: &str = "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-darwin-universal.tar.gz";
    const LINUX_URL: &str = "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-linux-amd64-notray.tar.xz";
    const WIN_URL: &str =
        "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-windows-amd64.zip";

    fn build_for(bytes: &[u8], url: &str) -> SniBuild {
        SniBuild {
            version: VERSION.to_string(),
            url: url.to_string(),
            size: bytes.len() as u64,
            sha256: sha(bytes),
        }
    }

    /// The stages reported, with repeats of the same stage in a row dropped.
    fn stages_of(log: &Mutex<Vec<String>>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for stage in log.lock().unwrap().iter() {
            if out.last() != Some(stage) {
                out.push(stage.clone());
            }
        }
        out
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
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
    fn pinned_builds_are_the_measured_release() {
        let mac = pinned(Os::MacOs).unwrap();
        assert_eq!(
            mac.url,
            "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-darwin-universal.tar.gz"
        );
        assert_eq!(mac.size, 17_314_935);
        assert_eq!(
            mac.sha256,
            "450fbe83ab0a120b92c7a94a80d1ee3c4362d69eae16fe9b483b6edd441e1e51"
        );
        let win = pinned(Os::Windows).unwrap();
        assert_eq!(
            win.url,
            "https://github.com/alttpo/sni/releases/download/v0.0.100/sni-v0.0.100-windows-amd64.zip"
        );
        assert_eq!(win.size, 10_084_810);
        assert_eq!(
            win.sha256,
            "50e2965fe35c3c3bd9a887e03e6f58c39548eaa30318b3519e22b1cb7ca8d624"
        );
        assert_eq!(pinned(Os::Linux).is_some(), cfg!(target_arch = "x86_64"));
        for build in [Some(mac), Some(win), pinned(Os::Linux)]
            .into_iter()
            .flatten()
        {
            assert_eq!(build.version, VERSION);
            assert!(build.size <= MAX_RECIPE_DOWNLOAD);
        }
    }

    #[test]
    fn program_path_per_os() {
        let dir = Path::new("/data/sni");
        let mac = program_path(Os::MacOs, dir);
        assert_eq!(mac.file_name().unwrap(), "sni");
        assert_eq!(mac.parent().unwrap().file_name().unwrap(), VERSION);
        let win = program_path(Os::Windows, dir);
        assert_eq!(win.file_name().unwrap(), "sni.exe");
        assert_eq!(win.parent().unwrap().file_name().unwrap(), VERSION);
    }

    #[tokio::test]
    async fn macos_install_unpacks_the_program_and_removes_old_versions() {
        let dir = temp_dir("sni-mac");
        let old = dir.join("v0.0.99");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("sni"), "old").unwrap();
        let home = home(&dir);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("lock"), "kept").unwrap();
        let bytes = b"archive bytes";
        let build = build_for(bytes, MAC_URL);
        let fetch = FakeFetch::new();
        fetch.answer(MAC_URL, 200, bytes.to_vec());
        let runner = FakeTar::default();
        let log = Mutex::new(Vec::new());
        let report = |p: RecipeProgress| log.lock().unwrap().push(p.stage);

        let program = install(&*fetch, &runner, Os::MacOs, &build, &dir, &report)
            .await
            .unwrap();

        assert_eq!(program, program_path(Os::MacOs, &dir));
        assert!(program.is_file());
        let version_dir = dir.join(VERSION);
        let partial = dir.join("v0.0.100.partial");
        assert_eq!(
            runner.calls(),
            vec![RunSpec {
                program: PathBuf::from("/usr/bin/tar"),
                args: vec![
                    "-xf".to_string(),
                    partial.join(ARCHIVE).display().to_string(),
                    "-C".to_string(),
                    partial.display().to_string(),
                    "--strip-components".to_string(),
                    "1".to_string(),
                    "sni-v0.0.100-darwin-universal/sni".to_string(),
                ],
                dir: partial.clone(),
                timeout: Duration::from_secs(300),
            }]
        );
        assert!(!version_dir.join(ARCHIVE).exists());
        assert!(!partial.exists());
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(home.join("lock")).unwrap(), "kept");
        assert_eq!(
            stages_of(&log),
            ["Downloading SNI 0.0.100", "Unpacking SNI"]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn linux_runs_tar_and_strips_the_xz_name() {
        let dir = temp_dir("sni-linux");
        let bytes = b"archive bytes";
        let build = build_for(bytes, LINUX_URL);
        let fetch = FakeFetch::new();
        fetch.answer(LINUX_URL, 200, bytes.to_vec());
        let runner = FakeTar::default();

        install(&*fetch, &runner, Os::Linux, &build, &dir, &|_| {})
            .await
            .unwrap();

        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].program, PathBuf::from("tar"));
        assert_eq!(calls[0].args[6], "sni-v0.0.100-linux-amd64-notray/sni");
        assert!(program_path(Os::Linux, &dir).is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn windows_extracts_only_sni_exe_from_the_zip() {
        let dir = temp_dir("sni-win");
        let bytes = zip_with(&[("README.txt", b"notes"), ("sni.exe", b"exe bytes")]);
        let build = build_for(&bytes, WIN_URL);
        let fetch = FakeFetch::new();
        fetch.answer(WIN_URL, 200, bytes.clone());
        let runner = FakeTar::default();

        let program = install(&*fetch, &runner, Os::Windows, &build, &dir, &|_| {})
            .await
            .unwrap();

        assert_eq!(program, program_path(Os::Windows, &dir));
        assert_eq!(fs::read(&program).unwrap(), b"exe bytes");
        assert!(!dir.join(VERSION).join("README.txt").exists());
        assert!(runner.calls().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn windows_zip_without_sni_exe_fails() {
        let dir = temp_dir("sni-win-missing");
        let bytes = zip_with(&[("README.txt", b"notes")]);
        let build = build_for(&bytes, WIN_URL);
        let fetch = FakeFetch::new();
        fetch.answer(WIN_URL, 200, bytes);

        let err = install(
            &*fetch,
            &FakeTar::default(),
            Os::Windows,
            &build,
            &dir,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.starts_with("pallago couldn't unpack SNI"), "{err}");
        assert!(!dir.join("v0.0.100.partial").exists());
        assert!(!dir.join(VERSION).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn checksum_mismatch_is_refused_and_nothing_is_made() {
        let dir = temp_dir("sni-mismatch");
        let build = build_for(b"expected", MAC_URL);
        let fetch = FakeFetch::new();
        fetch.answer(MAC_URL, 200, b"tampered".to_vec());
        let runner = FakeTar::default();

        let err = install(&*fetch, &runner, Os::MacOs, &build, &dir, &|_| {})
            .await
            .unwrap_err();

        assert_eq!(
            err,
            "The SNI download wasn't the file pallago expected, so pallago didn't use it. Try again."
        );
        assert!(!dir.join(VERSION).exists());
        assert!(runner.calls().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn failed_tar_leaves_no_partial_or_version_folder() {
        let dir = temp_dir("sni-tar-fail");
        let bytes = b"archive bytes";
        let build = build_for(bytes, MAC_URL);
        let fetch = FakeFetch::new();
        fetch.answer(MAC_URL, 200, bytes.to_vec());
        let runner = FakeTar {
            fail: true,
            ..FakeTar::default()
        };

        let err = install(&*fetch, &runner, Os::MacOs, &build, &dir, &|_| {})
            .await
            .unwrap_err();

        assert!(err.starts_with("pallago couldn't unpack SNI"), "{err}");
        assert!(!dir.join("v0.0.100.partial").exists());
        assert!(!dir.join(VERSION).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn installed_is_none_until_the_program_exists() {
        let dir = temp_dir("sni-installed");
        assert_eq!(installed(Os::MacOs, &dir), None);
        let program = program_path(Os::MacOs, &dir);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "exe").unwrap();
        assert_eq!(installed(Os::MacOs, &dir), Some(program));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn launch_config_sets_every_variable_and_no_arguments() {
        let program = Path::new("/data/sni/v0.0.100/sni");
        let home = Path::new("/data/sni/home");
        let config = launch_config(program, home);
        assert_eq!(config.executable, program);
        assert!(config.arguments.is_empty());
        assert_eq!(config.working_directory, program.parent().unwrap());
        let env = &config.environment;
        assert_eq!(env["SNI_GRPC_LISTEN_HOST"], "127.0.0.1");
        assert_eq!(env["SNI_USB2SNES_LISTEN_ADDRS"], "127.0.0.1:23074");
        assert_eq!(env["SNI_RETROARCH_HOSTS"], "127.0.0.1:55355");
        assert_eq!(env["SNI_FXPAKPRO_DISABLE"], "true");
        assert_eq!(env["SNI_EMUNW_DISABLE"], "true");
        assert_eq!(env["SNI_PROXY_DISABLE"], "true");
        let home = home.display().to_string();
        assert_eq!(env["HOME"], home);
        assert_eq!(env["XDG_CONFIG_HOME"], home);
        assert_eq!(env["LOCALAPPDATA"], home);
        if let Ok(path) = std::env::var("PATH") {
            assert_eq!(env["PATH"], path);
        }
    }

    #[test]
    fn reset_home_empties_the_folder() {
        let dir = temp_dir("sni-home");
        let home = home(&dir);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("old.log"), "log").unwrap();
        reset_home(&home);
        assert!(!home.join("old.log").exists());
        assert!(home.is_dir());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn port_in_use_sees_a_listener_only_while_it_lives() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(port_in_use(port));
        drop(listener);
        assert!(!port_in_use(port));
    }
}
