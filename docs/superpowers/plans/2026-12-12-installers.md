# Wave 3, installers stream: Windows and Linux installers

Goal: installable Pallago builds for Windows (NSIS `.exe`, x86_64) and Linux (`.deb` and AppImage,
x86_64), built, installed and smoke-tested in CI. Windows signing is wired in but off.
Spec: `docs/superpowers/specs/2026-12-12-cross-platform-rust-design.md`.

## Decisions

- **Linux build container: Ubuntu 22.04** (`packaging/linux/Containerfile`). Tauri 2 needs
  WebKitGTK 4.1, and 22.04 is the oldest Ubuntu that ships it. A manylinux_2_28 base has no
  WebKitGTK 4.1, so the app couldn't be built there.
- **Glibc floor: 2.35.** That is Ubuntu 22.04's glibc. `build-tauri-linux.sh` extracts the
  `.deb`, reads the newest `GLIBC_x.y` symbol version that any ELF file in it needs (the app, the
  bundled Python, `_speedups`, the wheels), and fails the build if it is newer than 2.35. The first
  CI build measured 2.34 as the newest version anything needs, so the check has headroom. Distros
  at or above the floor: Ubuntu 22.04+, Debian 12+, Fedora 36+, and Linux Mint 21+. The installed
  app also needs WebKitGTK 4.1, which the `.deb` declares as a dependency.
- **The container keeps its state in named volumes** (`pallago-linux-build`, `-dev`, `-target`,
  `-node`, `-cargo`), mounted over `build/`, `helper/.dev`, `desktop/target` and
  `desktop/ui/node_modules`. Only `build/installers/` is shared with the host. A macOS runtime or
  dev venv in the checkout is never overwritten by a Linux one, and the next local build reuses the
  volumes. `podman volume rm pallago-linux-build …` resets them.
- **Podman by default** (`PALLAGO_CONTAINER_ENGINE=docker` switches). CI runs the same script, and
  Podman is preinstalled on `ubuntu-latest`.
- **Resource layout unchanged.** Tauri copies `build/runtime/` to its resource folder through the
  wave-2 `tauri.bundle.conf.json`: the install folder on Windows (`%LOCALAPPDATA%\Pallago`),
  `/usr/lib/Pallago` for the `.deb`, and `usr/lib/Pallago` inside the AppImage.
- **Per-OS Tauri config:** `tauri.windows.conf.json` sets the per-user NSIS install.
  `tauri.linux.conf.json` sets a `.desktop` template (`packaging/linux/pallago.desktop`, which has
  `Exec=… %F` and `MimeType=application/x-apemerald;`) and installs the shared-mime-info package
  `packaging/linux/apemerald-mime.xml`, which maps `*.apemerald` to `application/x-apemerald`.
  `tauri.conf.json`'s file association gains that `mimeType`.
- **Single instance on Windows and Linux** through `tauri-plugin-single-instance`, a dependency
  only for those targets. A second launch passes its arguments to the running app, which resolves
  them against the second launch's working folder, emits them as `open-files`, and comes to the
  front. On Linux the plugin uses the D-Bus session bus.
- **The native title bar** was already the default on Windows and Linux: only
  `tauri.macos.conf.json` sets the overlay title bar. No change was needed.
- **`PALLAGO_APPEARANCE`** is read only in debug builds.

## Windows signing (off in this wave)

`packaging/build-tauri-windows.ps1` signs only when `PALLAGO_WIN_SIGN_ENDPOINT`,
`PALLAGO_WIN_SIGN_ACCOUNT` and `PALLAGO_WIN_SIGN_PROFILE` are all set. Otherwise it prints
"unsigned build" and continues. When they are set, it:

1. signs every `.exe`, `.dll` and `.pyd` under `build/runtime/` (the bundled Python) before
   bundling;
2. passes Tauri a `bundle.windows.signCommand` that calls the script back with `-SignFile %1`. Tauri
   then signs the app exe, the uninstaller and finally the installer.

Each signature is `signtool sign /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256
/dlib Azure.CodeSigning.Dlib.dll /dmdf metadata.json`, as Microsoft documents for Artifact
Signing. The script writes `metadata.json` from the three variables. It downloads the dlib from the
`Microsoft.ArtifactSigning.Client` NuGet package, unless `PALLAGO_WIN_SIGN_DLIB` names it.
`PALLAGO_WIN_SIGN_DRY_RUN=1` prints each command instead. CI runs the hook in that mode with
placeholder values, which checks that signtool is found, the dlib downloads, and the command is
composed correctly.

### What the user sets up later

1. **Finish identity validation** for the `bcraig-code-signing` account
   (endpoint `https://eus.codesigning.azure.net/`).
2. **Create a certificate profile** (Public Trust) on that account. Its name becomes
   `PALLAGO_WIN_SIGN_PROFILE`.
3. **Create an app registration** (service principal) in the same tenant. Give it the
   **Artifact Signing Certificate Profile Signer** role on the account, or on the profile.
4. **Choose how CI signs in**, either way through DefaultAzureCredential:
   - *Preferred, no stored secret:* add a federated credential for this repository's release
     workflow to the app registration, and give that job `permissions: id-token: write` and an
     `azure/login` step.
   - *Or a client secret:* store it and let `EnvironmentCredential` read `AZURE_TENANT_ID`,
     `AZURE_CLIENT_ID` and `AZURE_CLIENT_SECRET`.
5. **GitHub values**, set on a protected `release` environment and not on the repository:
   - `AZURE_TENANT_ID` and `AZURE_CLIENT_ID`;
   - `AZURE_CLIENT_SECRET`, only with the secret option;
   - `PALLAGO_WIN_SIGN_PROFILE`.

   `PALLAGO_WIN_SIGN_ENDPOINT` (`https://eus.codesigning.azure.net/`) and
   `PALLAGO_WIN_SIGN_ACCOUNT` (`bcraig-code-signing`) aren't secret; they can be plain environment
   variables.
6. The signing job runs only on release tags, never on `pull_request`. The repository is public.

The signing job needs signtool 10.0.2261.755 or newer (not the 20348 SDK), the .NET 8 runtime and
the Visual C++ redistributable, all as Microsoft documents. `windows-latest` has them.

Status (2026-12-13): identity validation is complete. The app registration `pallago-github-signing`
holds the Artifact Signing Certificate Profile Signer role on the account `bcraig-code-signing`, and
its federated credential trusts `repo:bobbyrc@4584779/pallago@1490764216:environment:release`.
GitHub sends this subject with the owner's and repository's numeric IDs; the name-only form
`repo:bobbyrc/pallago:environment:release` was rejected (AADSTS700213). The `release` environment
(deployments from `main` and `v*` tags only) holds the variables `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`
and `PALLAGO_WIN_SIGN_PROFILE`. These are IDs, not secrets, and no client secret exists.
`.github/workflows/sign-windows.yml` builds, signs and verifies the installer. Its first run
(2026-12-13, run 49130996583) signed 71 runtime files, the app, the uninstaller and the installer, all
verified Valid after a silent install.

## CI (`.github/workflows/installers.yml`)

The workflow runs on `pull_request` and on pushes to `main` that touch `desktop/`, `packaging/`,
`helper/` or the workflow. Both jobs run on GitHub-hosted runners, with `permissions: contents: read`
and no secrets.

- **Windows:**
  1. Build with `build-tauri-windows.ps1`, then dry-run the signing hook and upload the installer.
  2. Install it silently (`/S`). Check for the app exe, the runtime beside it, the Start-menu
     entry and the per-user `.apemerald` key.
  3. Run `packaging/smoke.py --resources %LOCALAPPDATA%\Pallago`.
  4. Launch the app and check it is still running after 10 s. Check that a second launch with a
     file exits and leaves the first one running.
  5. Uninstall silently. Check the app is gone and that stand-in user data in `%APPDATA%\Pallago`
     is kept.
- **Linux:**
  1. Build with `build-tauri-linux.sh` under Podman and upload the `.deb`, the AppImage and
     `SHA256SUMS-linux.txt`.
  2. Install the `.deb` with `apt install ./…`. Check the `.desktop` file's `Exec` and `MimeType`,
     and that the MIME glob is registered.
  3. Run `smoke.py` against the installed `/usr/lib/Pallago`.
  4. Launch the installed app, then the AppImage, under Xvfb with a D-Bus session. Each must run
     for 10 s and hand a second launch over.
  5. Smoke-test the AppImage's extracted runtime, then remove the `.deb` and check it is gone.

## Tasks

- [x] Single instance, debug-only `PALLAGO_APPEARANCE`, and a `file_args` unit test (`desktop/src-tauri`)
- [x] Per-OS Tauri config, the `.desktop` template and the MIME package
- [x] `packaging/linux/Containerfile` and `packaging/build-tauri-linux.sh`
- [x] `packaging/build-tauri-windows.ps1` with the signing hook
- [x] `.github/workflows/installers.yml`
- [x] CI green on the PR, artifacts downloadable
- [x] Separate review of the final diff against the acceptance criteria

## Not verified

- **A real double-click of an `.apemerald` file** on Windows or Linux, by a person in a desktop
  session. CI checks the registry key, the `.desktop` `MimeType`, the MIME glob and the
  second-launch hand-over, but no file manager.
- **Windows signing itself.** Only the dry run is checked, because there is no certificate profile
  yet.
- **The AppImage on a distro other than the CI runner**, and the `.deb` on Ubuntu 22.04 itself. The
  glibc check stands in for those.
- **RetroArch discovery and an Emerald run** on Windows or Linux. That is out of scope for this
  wave, by the user's decision.

## Review

- **CI evidence on PR #14.**
  - Windows: the installer is unsigned and the signing dry run found signtool 10.0.26100 and the
    dlib. It installed per-user to `%LOCALAPPDATA%\Pallago`, with `Pallago.lnk` in the Start
    menu and `.apemerald` mapped to "Archipelago Patch". `smoke ok` from the install folder. A
    second launch exited 0 and left the first one running. The uninstall removed the app and kept
    `%APPDATA%\Pallago`.
  - Linux: the `.deb` installed to `/usr/bin/pallago` and `/usr/lib/Pallago`, with `Exec=pallago %F`
    and the MIME glob registered. `smoke ok` from the installed location. Launch and hand-over
    passed under Xvfb, and the AppImage passed the same launch and a smoke check of its extracted
    runtime. The glibc check measured 2.34.
- **Separate review of the diff against the acceptance criteria.** Fixed from it:
  - Docker needs `-f Containerfile`.
  - The signtool search now skips the unsupported 20348 SDK.
  - `Cargo.lock` now only adds the plugin. Cargo had also moved `dirs-sys` and `os_pipe` to a newer
    `windows-sys`.

  Not changed:
  - Rootless Podman on `ubuntu-latest` works in CI.
  - `bridge/` is not in the path filters, because the brief names the filters. Runtime CI still
    covers a bridge-only change.
  - The Windows launch uses the hosted runner's real profile, which is disposable.
- **Fixed in CI:** under rootless Podman, the container's chown gave the installers to a sub-UID.
  It now chowns only under Docker.
- **Local:** `mise run test` passed. By the user's decision, a local amd64 Podman build is
  optional; the one tried was stopped.
