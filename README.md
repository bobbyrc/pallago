# Pallago

A client and tracker for [Archipelago](https://archipelago.gg) multiworld randomizers, for macOS,
Windows and Linux.

Archipelago ships no macOS build, and many of its games need BizHawk, which doesn't run on a Mac.
Pallago's goal is one download: connect to a room, see what you've checked and what you can reach
next, and patch your ROM and launch the emulator, without installing Python or building
anything.

## Status

Early, and not released yet.

| Works today | Not yet |
|---|---|
| **Home**: drop a patch file, or choose Join a game, Make my player file or Host a game; recent rooms with Resume | Compact mode |
| **Join**: paste an archipelago.gg room link or an address, then pick your name from the room's players | Chat, hints, item lists |
| **Make my player file**: for any game the bundled Archipelago ships; list, set and dict options keep their defaults | Editing list, set and dict options |
| **Host a game**: on archipelago.gg (with a share link) or on this computer (same Wi-Fi or a forwarded port 38281, optional password; stops on quit) | The archipelago.gg upload path is unverified against the live site |
| **Play** a **Pokémon Emerald** patch file: a checklist (RetroArch, the mGBA core, your ROM, plain or zipped, checked and remembered; the room address when the patch lacks it), then Play patches the game, opens RetroArch, links it through the bridge and joins the tracker | Other emulated games; a room password at Play; noticing RetroArch closing after launch |
| Joining a room as a tracker, with reconnect and back-off | |
| Tracker window: checks by region, Available / All / Done filters, Activity list, light and dark | |
| Which checks are reachable now ("available") for **Pokémon Emerald** | Availability for other games (they show a plain "can't work this out" note) |
| macOS: a universal, Developer ID signed, notarized app in a dmg that bundles its own Python and the RetroArch bridge, and opens `.apemerald` files. Windows (NSIS installer) and Linux (AppImage, .deb) builds are previews: unsigned, checked in CI only | SNI (SNES games) |

The design is in [`docs/design.md`](docs/design.md) (architecture) and
[`docs/superpowers/specs/`](docs/superpowers/specs/) (UI).

## Install

Releases are not published yet. To get a build now, run `mise run installer` on the computer you
want to install on (see [Building installers](#building-installers)).

- **macOS:** open `Pallago.dmg` and drag Pallago to Applications.
- **Windows:** run the NSIS installer. It is unsigned for now, so SmartScreen warns. Signing with
  Azure Artifact Signing comes later.
- **Linux:** run the AppImage, or install the `.deb`. Both are unsigned.

On every OS, install RetroArch yourself and bring your own ROM.

## How it works

```
Pallago (Tauri app: a native window that shows web-page screens)
├─ desktop/ui/                  Svelte screens, shown in the OS web view
├─ desktop/src-tauri/           window shell and Tauri commands (what the screens can call)
├─ desktop/crates/pallago-core  the logic in Rust: protocol client, session state,
│                               availability supervisor, Play; no UI code
└─ bundled resources
     ├─ python/                        Python 3.13 bundled for each OS
     ├─ Archipelago/                   pinned Archipelago source + Universal Tracker
     ├─ helper/availability_helper.py  newline-delimited JSON on stdin/stdout
     ├─ helper/play.py                 reads patch files, checks and patches the ROM, runs the game client
     └─ bridge/ra_bizhawk_bridge.py    lets Archipelago's BizHawk client talk to RetroArch
```

The app sends the helper the room's slot data and every item received. The helper rebuilds the
player's world with Archipelago and [Universal Tracker](https://github.com/FarisTheAncient/Archipelago)
and replies with the locations reachable now. Per-game adapters in `helper/adapters.py` turn server
slot data into game options, and only games with an adapter get availability.

## Development

You need [mise](https://mise.jdx.dev) and [uv](https://docs.astral.sh/uv/). mise installs Node and
Rust for the project. On Linux, also install the webkit2gtk and GTK development packages listed in
[`.github/workflows/app.yml`](.github/workflows/app.yml).

```sh
mise run setup     # once: clones Archipelago + Universal Tracker into helper/.dev, builds a venv
mise run app       # the Tauri app in dev, with the dev helper
mise run dev       # the app plus a fresh local Pokémon Emerald room
mise run test      # Rust, screens, helper and packaging tests
```

`mise run dev` does not fill in the join form. Join `127.0.0.1:38281` as **Bridge**. The terminal
becomes the room's server console:

```
/send Bridge Stone Badge
/exit                      # stops the room and the app
```

| Task | What it does |
|---|---|
| `mise run app` | The Tauri app in dev, with the dev helper (needs `mise run setup`) |
| `mise run dev` | The app plus a fresh local room on `127.0.0.1:38281` |
| `mise run room [player]` | Just the local room, on `127.0.0.1:38281` |
| `mise run test` | Rust fmt, clippy and tests, the screens' type check, component tests and Playwright, helper tests, packaging tests |
| `mise run screenshots` | Rewrites the committed screenshots in `desktop/ui/screenshots/` |
| `mise run installer` | Builds this OS's installer into `build/installers/` |
| `mise run dmg` | macOS: builds `build/installers/Pallago.dmg` |
| `mise run clean` | Deletes `build/`, keeps `helper/.dev` and `desktop/target` |

`mise run test` writes its screenshots to the ignored `test-results/` folder. Only
`mise run screenshots` changes the committed ones.

Version pins (Python, the Archipelago commit, the Universal Tracker tag) live in
[`helper/pins.env`](helper/pins.env). Development and packaging both read them.

## Building installers

```sh
mise run installer   # this OS's installer: dmg, NSIS .exe, or AppImage and .deb
mise run dmg         # macOS only: build/installers/Pallago.dmg
```

`mise run dmg` signs and notarizes the build when `PALLAGO_SIGN_IDENTITY` is set, and uses an
ad-hoc signature otherwise. Signing and notarization need, once per Mac:

- a **Developer ID Application** certificate in the login keychain. Set
  `PALLAGO_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)"`;
- a notarytool keychain profile named `pallago-notary`. Create it with
  `xcrun notarytool store-credentials pallago-notary`, run in your own terminal so the
  credentials never land in a file or a log.

The scripts under `packaging/` do the work:

| Script | What it does |
|---|---|
| `build-runtime.sh`, `build-runtime.ps1`, `build_runtime.py` | Build the portable Python runtime into `build/runtime`. They rerun only when the pins or the helper change |
| `build-tauri-macos.sh` | Builds the universal `Pallago.app` and `build/installers/Pallago.dmg` |
| `build-tauri-windows.ps1` | Builds the NSIS installer |
| `build-tauri-linux.sh` | Builds the AppImage and `.deb` |
| `sign-macos.sh` | Signs each Mach-O under the app one by one, then the app. Never `--deep` |
| `check-bundle.sh` | Runs the bundled helper on both architectures, checks the signature, that the binary is universal, and that the app launches |
| `notarize.sh` | Submits, staples, and requires Gatekeeper to report `Notarized Developer ID` |

## Repository layout

| Path | Contents |
|---|---|
| `desktop/` | The app. `src-tauri/` is the window shell and commands; `crates/pallago-core/` is the logic, with no UI; `ui/` is the Svelte screens |
| `helper/` | The Python availability helper, its adapters, tests and dev setup |
| `packaging/` | Runtime build, installer scripts, signing, notarization |
| `bridge/` | The RetroArch bridge for Archipelago's BizHawk clients, bundled into the app |
| `docs/` | Design docs, UI spec and mockups, implementation plans, screenshots |

## CI

[`ci.yml`](.github/workflows/ci.yml) runs `mise run setup` and then `mise run test` on a
self-hosted Apple Silicon Mac for every pull request and every push to `main`. It fails if the
tests leave the working tree dirty.

Per-OS workflows cover Windows and Linux on GitHub-hosted runners: `core.yml` (Rust), `ui.yml`,
`app.yml` (Tauri), `python-xplat.yml`, `runtime.yml` and `installers.yml`. Because the repository
is public, pull requests from outside contributors need a maintainer's approval before any
workflow runs.
