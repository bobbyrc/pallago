# Agent guide: pallago

A cross-platform Archipelago client and tracker for macOS, Windows and Linux: a Rust and Tauri 2
app plus a bundled Python helper that runs Archipelago and Universal Tracker. Read `README.md` for
the overview and the commands. Design intent lives in `docs/design.md` and `docs/superpowers/specs/`.
Decisions already made are recorded in `docs/superpowers/plans/`, so check there before you
re-litigate one.

## Commands

- `mise run test` is the full check: Rust fmt, clippy and tests, the screens' type check, component
  tests and Playwright, helper `unittest` and packaging `unittest`. Run it before every commit.
  CI runs the same thing and fails if the tree is dirty afterwards.
- `mise run setup` once per checkout, because the helper tests need `helper/.dev`.
- Use `mise run dev` or `mise run room` to see a change against a real room. `/send <player> <item>`
  in the room console gives items.
- After a visible screen change, run `mise run screenshots` and commit the PNGs in
  `desktop/ui/screenshots/`.

## Code map

- `desktop/crates/pallago-core/src/`, the logic. Keep it UI-free and covered by tests.
  - `ap_client.rs` handles the WebSocket, the handshake and reconnects.
  - `session.rs` holds `apply(packet, state)`, a pure state reducer.
  - `availability.rs` is the availability supervisor: it runs the helper and retires it.
  - `helper.rs` holds the helper's wire types and launch config.
  - `process.rs` is the child process and its line reader.
  - `platform.rs` holds the OS-specific paths, RetroArch discovery and launch.
  - `data_folder.rs` moves the old "Pallago" settings folder to "pallago" once, before anything reads settings.
  - `play_supervisor.rs` starts and stops the game's processes; `play_checklist.rs` is the Play
    checklist and `supported_game`, built from `game_files.rs`.
  - `api.rs` is the contract with the screens; `app.rs` implements it for the whole app.
  - `seams.rs` defines the traits for processes, sockets, HTTP and the OS; `testing.rs` holds the
    shared fakes.
  - Also `catalog.rs`, `host.rs`, `room_link.rs`, `regions.rs`, `settings.rs` and `packets.rs`.
- `desktop/src-tauri/` is the window shell and the Tauri commands (`src/main.rs`).
- `desktop/ui/` holds the Svelte screens. `e2e/states.ts` lists every screen state.
- `helper/availability_helper.py` speaks newline-delimited JSON on stdin and stdout.
  `helper/adapters.py` turns slot data into one game's options.
- `packaging/` builds the Python runtime, the per-OS installers, and signs and notarizes them.
<!-- overlay: -->
- `overlay.rs` folds the session into the stream overlay's state and feed events; `overlay_server.rs`
  serves the widget pages and the feed on 127.0.0.1. The pages are `desktop/ui/overlay.html` and
  `desktop/ui/src/overlay/` (themes and their contract: its `README.md`); the feed is
  `docs/overlay-feed.md`.
- recipes: `recipes/*.json` are the PC game recipes, bundled into the app. `recipe.rs` reads and
  validates them and finds the game; `recipe_setup.rs` downloads, sets up, journals, removes and
  launches; `app_recipes.rs` is the app's side of it.
- rom-games: `games/*.json` are the ROM games pallago can start, one file each; `games/README.md`
  has the format and how to add one. `game_files.rs` bundles them (`BUNDLED`) and holds the cores
  (`CORES`); `helper/play.py` reads the same files from `games/` beside `helper/`, which
  `packaging/build_runtime.py` copies into the runtime; the screens' fake imports them too.
  `helper/hooks/<name>.py` holds one game's own client start or patcher, loaded by `play.py` by the `client`
  or `patch.handler` name in its `games/` file.

## Behaviour that is easy to break

- **The server sends the initial `ReceivedItems` only if the slot already has items.** It arrives
  in the same frame, right after `Connected`. Don't assume an empty list arrives.
- **Once the helper has replied `unavailable`, it ignores later `items` requests.** The availability
  supervisor retires the helper at that point and keeps the room key, so it doesn't relaunch on
  every frame. Every `items` request must get a reply within 30 s, or the supervisor marks
  availability failed.
- **The installed app is read-only at runtime.** Archipelago's writes go to the per-user app data
  folder, through `PALLAGO_AP_USER_DIR`. Bytecode is precompiled, and the helper runs with
  `PYTHONDONTWRITEBYTECODE=1`.
- **A packaged app never falls back to the dev helper in `helper/.dev`.** Only debug builds
  (`mise run app`, `mise run dev`) do.
- **macOS signing:** sign every Mach-O under the app's resources one by one, then the app. Never
  use `codesign --deep`. `packaging/sign-macos.sh` does this. No entitlements are needed under the
  hardened runtime, so add one only with evidence.
- **Windows signing** runs only in `sign-windows.yml`, in the `release` environment (deployments
  from `main` and `v*` tags), signing in to Azure Artifact Signing with GitHub OIDC. There is no
  client secret; don't add one, and never let that job run on `pull_request`. GitHub's OIDC
  subject names the owner and repository by numeric ID, and Azure's federated credential must
  match it exactly. The setup is in `docs/superpowers/plans/2026-12-12-installers.md`.
- **RetroArch needs the core's `.info` file as well as the core.** Without it, RetroArch 1.22.2
  crashes on the `GET_STATUS` network command (fixed upstream in libretro/RetroArch#18585, not yet
  released). Flatpak and distro builds ship their own read-only info files, so pallago installs it
  only for the other builds. The folders in `platform.rs` are measured on real installs by
  `retroarch-paths.yml`; change them only with that workflow green.
- **pallago's own RetroArch (`<data>/retroarch`) must never write to the player's RetroArch
  folders.** RetroArch ignores `savefile_directory` and `savestate_directory` when the folder doesn't
  exist and falls back to `~/Documents/RetroArch`, so `write_config` creates every folder first. On
  macOS it would also unpack its bundled assets into `~/Library/Application Support/RetroArch`, so
  the config turns that off and uses RGUI. Never test with a copy of the player's `retroarch.cfg`:
  duplicate keys resolve to the player's folders.
- **RetroArch ignores a single `QUIT`** while `quit_press_twice` is on, so pallago sends it twice.
- **Pins:** change versions in `helper/pins.env`. Editing pins, the helper or the runtime scripts
  makes the next installer build rebuild the runtime, which takes minutes. The runtime's Python archive
  (`PYTHON_BUILD`, one `PYTHON_SHA256_<target>` each) and uv (`UV_VERSION`) are pinned there too. To bump: pick
  the python-build-standalone release the new uv resolves (`uv python list --only-downloads --output-format json`),
  copy each target's `install_only_stripped` checksum from that release's `SHA256SUMS` and check one download
  against it, write the uv version into every `astral-sh/setup-uv` step, `packaging/linux/Containerfile` and `uv` in
  `mise.toml`'s `[tools]`, and
  diff the macOS runtime's `python` folder before and after.
- evermore: **ap-soeclient and OpenSSL are built from pinned source** by `packaging/build_runtime.py`, with
  `packaging/soeclient.patch`. To bump the client: set `SOECLIENT_COMMIT`, then `APCLIENTPP_COMMIT` and
  `WSWRAP_COMMIT` to the commits its submodules point at (`git submodule status` in a clone), and each `*_SHA256` to
  the SHA-256 of `https://github.com/<repo>/archive/<commit>.tar.gz`. To bump OpenSSL (stay on 3.x: the client's
  vendored asio does not build against 4), set `OPENSSL_VERSION` and `OPENSSL_SHA256` from the release's `.sha256`
  file on github.com/openssl/openssl. **Every OpenSSL security release for the pinned line means a bump.** Then
  `build_runtime.py --soeclient-only` and `packaging/smoke_soeclient.py` must pass; the patch must still apply
  in full, and its TLS host check and `/pallago-password` command (the only way the password reaches the client) must stay.
- **On macOS, RetroArch starts through LaunchServices (`open`), so macOS charges its file access to
  RetroArch, not pallago (issue #7).**
- rom-games: **A ROM game's facts live only in its `games/` file.** Don't add a game name to Rust or
  Python code; give the file a key instead, and teach both readers (`game_files.rs` and
  `play.py`'s `game_file_problem`), which refuse unknown keys.
- **Tests write only to temp dirs and bind 127.0.0.1.**
- **In Python tests, never call `readline()` on a child's stdout and then `communicate()`.**
  `communicate()` reads the raw pipe and drops what `readline()` had buffered (issue #11). Use
  `read_stdout()` in `helper/test_availability.py`.
- **Real-game runs on the Mac** read the user's ROM and never copy or commit it. A run that must
  change the user's RetroArch config needs the user's approval, a backup, and a byte-identical
  restore checked by checksum afterwards.
- **A temp `HOME` does not isolate RetroArch on macOS.** pallago starts it through `open`, and
  LaunchServices gives the app the login session's environment, so it still resolves its default
  folders under the real `~/Library/Application Support/RetroArch` and `~/Documents/RetroArch` (a
  live run once created `cht/<core>` there). For a live run use
  `cargo run --example pallago-live-start` with `--protect` on both folders: it starts RetroArch
  directly, under `sandbox-exec`, with writes to them denied. Record a listing of both folders
  before and after, and run one live check at a time (port 55355 is shared).
<!-- overlay: -->
- **The overlay server binds 127.0.0.1 only, checks the `Host` header and sends no CORS headers.**
  Keep all three; they are what keeps websites out. Nothing listens until the streamer turns it on.
- **In development the overlay pages come from `desktop/ui/dist`** (Tauri's asset resolver reads it
  when `devUrl` is set), so run `npm run build` before trying the overlay in `mise run app`.
- recipes: **A recipe reproduces the game's official Archipelago setup guide file for file.** Do not
  invent a different layout (another mods folder, a hand-copied loader). Tests use a fake
  installer through the `Runner` seam; never run a real installer or touch a real game folder.
  A recipe lists in `protect` every game-folder file its installer or uninstaller replaces or
  deletes, found by a real before-and-after checksum run, never by reading source alone (that
  missed SMAPI rewriting and then deleting `steam_appid.txt`).

## Conventions

- Tests come first for behaviour changes. Reuse the fakes in `testing.rs`. Make timer tests
  deterministic with tokio's paused clock (`#[tokio::test(start_paused = true)]`), not real sleeps.
- Rust: `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` must stay clean.
- Write commit subjects in the imperative with a type prefix (`feat:`, `fix:`, `chore:`, `docs:`,
  `ci:`), and explain why in the body.
- Never commit secrets. Signing and notarization credentials live in the login keychain: the
  Developer ID certificate and the `pallago-notary` profile.
- `build/`, `helper/.dev/`, `desktop/target/`, `desktop/ui/node_modules/` and `test-results/` are
  generated and gitignored.
- macOS jobs run on a self-hosted Mac; Windows and Linux jobs run on GitHub-hosted runners. The
  repository is public, so never add workflow triggers that run untrusted code without approval,
  such as `pull_request_target`.
- The name is written 'pallago', lowercase, in user-facing text (screens, messages, docs prose). Code identifiers, crate and type names, paths and bundle names are not user-facing text.
