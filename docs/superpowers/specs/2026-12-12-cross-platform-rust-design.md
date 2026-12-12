# Pallago on macOS, Windows and Linux: a Rust and Tauri rewrite of the front end

Status: draft, 2026-12-12. Replaces the Swift app (`app/`) once the new app reaches parity.

## Intent

Pallago exists so that someone with no Archipelago experience can download one app and join a
game, make a player file, host a game, or play one. Today that works only on macOS, because the
front end is SwiftUI. The user wants the same app, with the same design, on Windows and Linux too,
and asked for the front end to be rewritten in Rust to get there.

"Same design" means:

- **The same architecture** as `docs/design.md`. Decisions 1, 2, 4, 5 and 6 still hold. The app
  is its own Archipelago client for the tracker. A bundled, pinned Python runs Archipelago's own
  per-game code: the availability helper, `catalog.py`, `host.py`, `play.py` and the RetroArch
  bridge. That Python is not ported.
- **The same screens and flows**: Home, Join, Make my player file, Host a game, Play, the
  tracker window with Activity, recent rooms, and patch files opened from the file manager.
- **The same look**: the Cartridge look in `specs/2026-12-09-client-tracker-ui-design.md` and
  its mockups, in light and dark, matching the evidence screenshots under `docs/superpowers/`.

## Goals

1. One Rust and Tauri app that does everything the Swift app does today (the README's "Works
   today" column), on macOS, Windows and Linux.
2. One download per OS that installs with no terminal, Python or build step.
3. Play works for Pokémon Emerald on all three OSes through RetroArch and the bridge.
4. The logic layer is Rust, has no UI code, and carries over every behaviour the Swift tests
   cover today.

## Non-goals

- New features beyond parity. Compact mode, chat, hints, item lists and other games stay where
  the README puts them.
- Porting any Python. Decision 1 stands.
- SNI and SNES games.
- Using BizHawk on Windows or Linux, even though it runs there. One emulator route (RetroArch
  plus the bridge) on every OS keeps one code path and one set of tests.

## Anti-goals

These would make it a failure even if it technically works:

- A Windows or Linux build that asks the player to install Python, Archipelago or anything other
  than RetroArch and their ROM.
- A Mac app that is worse than today's. That includes losing dark mode, keyboard navigation,
  VoiceOver labels, opening a patch file from Finder, or notarization.
- Removing the Swift app before the Rust app has reached parity on macOS.
- Any server or port the app opens on all network interfaces beyond the two exceptions in
  decision 6.

## Constraints

- **Python:** a relocatable CPython 3.13 per target, from python-build-standalone: macOS
  universal2, Windows x86_64, and Linux x86_64 on glibc. Pin `setuptools<81`, as decision 5
  requires. Archipelago and Universal Tracker are pinned in `helper/pins.env`, as today.
- **The installed app is read-only.** Archipelago writes go to the per-user app data directory
  through `PALLAGO_AP_USER_DIR`. Bytecode is precompiled and the helper runs with
  `PYTHONDONTWRITEBYTECODE=1`, as today.
- **The wire contract with the helpers is unchanged:** the helpers' newline-delimited JSON on
  stdin and stdout, and their command-line arguments.
- **The repository is public.** No workflow triggers that run untrusted code. Signing
  credentials never enter the repository or the logs.
- **macOS minimum:** stays at 14.

## Approaches considered

| | Tauri 2 (**picked by the user**) | Slint | egui or iced |
|---|---|---|---|
| Logic | Rust | Rust | Rust |
| Screens | HTML, CSS and TypeScript in the OS web view (WebKit, WebView2, WebKitGTK) | Slint markup compiled into Rust | Rust |
| Installers and signing | Built in for all three OSes, plus an updater | Do it yourself | Do it yourself |
| Look | Anything CSS can do; the Cartridge mockups are already HTML | Native-ish styles per OS | Looks like a developer tool |
| Costs | The screens are not Rust; WebKitGTK quirks on Linux | Smaller ecosystem; the licence needs an attribution or GPL | Weak accessibility; works against beginners |

Tauri was picked because installers, signing and approachable screens on three OSes matter most
for beginners, and the logic stays all Rust.

## Architecture

```
Pallago (Tauri app)
├─ ui/ (TypeScript)             screens only: renders state, sends user intents
│     ▲ events (state snapshots)   │ commands (join, host, play, …)
├─ src-tauri/ (Rust, thin)      Tauri commands, events, windows, file-open, menus
│     │
├─ pallago-core (Rust crate)    the logic: no Tauri, no UI
│     • ap_client     WebSocket, Tracker or TextOnly tags, reconnect with back-off
│     • session       apply(packet, &mut state), a pure reducer
│     • availability  supervises availability_helper.py, one per room
│     • helper        child process, line-delimited JSON, wire types
│     • room_link, catalog, host, play (checklist, supervisor, process)
└─ resources/                   python/, Archipelago/, helper/*.py, bridge/
```

- **Rust owns all state.** The screens hold no protocol logic. They get state through Tauri
  events and act through Tauri commands, the way SwiftUI views read `PallagoCore` today. That
  keeps decision 2 true and keeps the logic testable without a window.
- **`pallago-core` is a port of `PallagoCore`, file for file.** It runs on tokio. The test fakes
  `FakeChannel`, `FakeTransport` and `ManualSleeper` become traits with fake implementations.
  Timer tests use tokio's paused clock instead of real sleeps.
- **The helper reader delivers each line as it arrives.** That fixes issue #6 by construction.
- **Frontend:** Svelte 5 with Vite and TypeScript (**my call**: the smallest runtime, compiled
  away, and close to the HTML mockups). The Cartridge styles come from the mockups and
  `Theme.swift` as CSS custom properties, with `prefers-color-scheme` for light and dark.

### Per-OS differences

| | macOS | Windows | Linux |
|---|---|---|---|
| Package | `.app` in a `.dmg`, universal | NSIS installer, x86_64 | AppImage and `.deb`, x86_64 |
| Signing | Developer ID, hardened runtime, notarization, existing keychain profile | Azure Trusted Signing (**user's decision**) | none; publish SHA-256 checksums |
| App data | `~/Library/Application Support/Pallago` | `%APPDATA%\Pallago` | `$XDG_DATA_HOME/pallago` |
| Settings and recent rooms | a JSON file in app data (**my call**; replaces `UserDefaults`) | same | same |
| Finding RetroArch | `/Applications/RetroArch.app`, or ask | the standard install folder and Steam, or ask | `retroarch` on PATH, Flatpak `org.libretro.RetroArch`, or ask |
| mGBA core | `.dylib` from buildbot.libretro.com | `.dll` | `.so` (Flatpak: its own cores folder) |
| Opening `.apemerald` | file association in `Info.plist` | registry association by the installer | `.desktop` MIME type |

- **Signing on macOS:** sign every Mach-O under `Contents/Resources` one by one, then the app,
  as AGENTS.md requires. Never `--deep`. Tauri's own signing step must be made to follow that
  rule or be replaced by `packaging/` scripts.
- **Launching RetroArch on macOS** goes through LaunchServices (`open -a`) rather than as a child
  process, which fixes issue #7. **My call**; the builder confirms that the bridge can still find
  and supervise it.
- **Updates** use Tauri's updater, with signed update manifests on GitHub Releases. That replaces
  the planned Sparkle (**my call**).

## Migration

1. Build the new app in `desktop/` beside `app/`. The Swift app keeps working and stays in CI.
2. Reach parity on macOS. That means a checklist, one row for each item in the README's "Works
   today" column, each with a screenshot pair (light and dark) next to the Swift evidence.
3. Bring up Windows and Linux: packaging, RetroArch discovery, and an Emerald run on each.
4. Delete `app/`. Update `docs/design.md` (goal, non-goals, decision 5's Python targets,
   Distribution), the README and AGENTS.md. `mise run test` then runs `cargo test`, the frontend
   tests, and the Python tests.

## Testing and evidence

- **`pallago-core`:** every behaviour in `app/Tests/PallagoCoreTests` gets a Rust test. That
  includes the easy-to-break rules in AGENTS.md: the initial `ReceivedItems` arrives only if the
  slot has items, and the helper is retired after `unavailable`, with a 30 s reply limit.
- **The helper, bridge and packaging Python tests** stay as they are, and run on all three OSes.
- **Screens:** component tests against a mocked command and event layer. Screenshots for every
  screen, light and dark, per OS.
- **End to end:** one Emerald run per OS against a local room, using the same steps as the play
  stream's run. The ROM is read only, never committed.
- **CI (user's decision):** macOS stays on the self-hosted runner. Windows and Linux use
  GitHub-hosted runners (`windows-latest`, `ubuntu-latest`), triggered on `push` and
  `pull_request` only, with outside PRs still needing approval. Each job builds and runs every
  test. The Emerald runs that need the ROM happen on the user's machines, never in CI.
- **Windows signing (user's decision):** Azure Trusted Signing in the release job. Its
  credentials live in GitHub Actions secrets, never in the repository. Setting up the account
  and Microsoft's identity check is a task for the user.

## Calls made after review (**my calls**)

- **Python portability fixes are allowed.** That covers small changes in `helper/`, `bridge/`
  and `packaging/` so they run on Windows and Linux, for example `host.py`'s
  `os.kill(..., SIGTERM)` and path handling. Each one is covered by an existing or new test, and
  none changes the wire contract. That is not porting.
- **Expect the bridge to need fixes on each OS.** Its timing (one reply per frame, the
  1024-byte chunks, the pause lag) was measured only on macOS with RetroArch 1.22.2. Re-measure
  it with `bridge/live_check.py` on Windows and Linux before the Emerald run, and record the
  results in `docs/design.md`.
- **Hosting on this computer:** the host screen adds one plain sentence per OS about its
  firewall. On Windows, allow Pallago when Windows asks. On Linux, open port 38281 if a firewall
  is on. Nothing else changes.
- **Updater: not part of parity.** Sparkle was never shipped. The Tauri updater, its signing key
  and its release pipeline are a later stream.
- **Accessibility:** derive a checklist from the Swift views: every control labelled for screen
  readers, a full keyboard path through each flow, visible focus, light and dark. It is a
  parity gate on macOS and is checked on Windows and Linux.
- **Screenshots** of every screen, light and dark, are a gate on every OS.
- **Architectures:** macOS universal; Windows and Linux x86_64 only. ARM64 for Windows and
  Linux comes later.

## Left to the builder

- The Rust crates for WebSocket, JSON and processes (tokio-tungstenite, serde and the like).
- The Svelte component structure, and how state snapshots are split into events.
- How `packaging/` scripts and Tauri's bundler divide the work, within the signing rule above.
- The order of work inside each migration step, and how it splits into streams.
