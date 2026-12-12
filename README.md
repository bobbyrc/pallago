# Pallago

A native macOS client and tracker for [Archipelago](https://archipelago.gg) multiworld randomizers.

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
| **Host a game**: on archipelago.gg (with a share link) or on this Mac (same Wi-Fi or a forwarded port 38281, optional password; stops on quit) | The archipelago.gg upload path is unverified against the live site |
| **Play** a **Pokémon Emerald** patch file: a checklist (RetroArch, the mGBA core, your ROM, plain or zipped, checked and remembered; the room address when the patch lacks it), then Play patches the game, opens RetroArch, links it through the bridge and joins the tracker | Other emulated games; a room password at Play; noticing RetroArch closing after launch |
| Joining a room as a tracker, with reconnect and back-off | |
| Tracker window: checks by region, Available / All / Done filters, Activity list, light and dark | |
| Which checks are reachable now ("available") for **Pokémon Emerald** | Availability for other games (they show a plain "can't work this out" note) |
| A universal, Developer ID signed, notarized `Pallago.app` that bundles its own Python and the RetroArch bridge, and opens `.apemerald` files from Finder | SNI (SNES games) |

The design is in [`docs/design.md`](docs/design.md) (architecture) and
[`docs/superpowers/specs/`](docs/superpowers/specs/) (UI).

## How it works

```
Pallago.app
├─ SwiftUI app (app/)                  joins the room over WebSocket as a tracker
│    └─ AvailabilityService            starts and supervises the helper, one per room
└─ Contents/Resources
     ├─ python/                        Python 3.13, universal2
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

You need macOS 14 or later, Xcode (not just the Command Line Tools), [mise](https://mise.jdx.dev)
and [uv](https://docs.astral.sh/uv/).

```sh
mise run setup     # once: clones Archipelago + Universal Tracker into helper/.dev, builds a venv
mise run dev       # the app from source plus a fresh local Pokémon Emerald room
mise run test      # Swift, helper and packaging tests
```

`mise run dev` fills in the connect form for you, so just click **Connect**. The terminal becomes
the room's server console:

```
/send Bridge Stone Badge
/send Bridge HM01 Cut
/exit                      # stops the room and the app
```

Other tasks (`mise tasks` lists them all):

| Task | What it does |
|---|---|
| `mise run run` | The app from source, no room |
| `mise run demo [light\|dark]` | The app with built-in sample data, no network |
| `mise run room [player]` | Just the local room, on `127.0.0.1:38281` |
| `mise run probe <address> <player>` | Connects to a room, prints one line of progress and exits |
| `mise run build` | Debug build of the app |
| `mise run clean` | Deletes `app/.build` and `build/`, keeps `helper/.dev` |

`mise.toml` sets `DEVELOPER_DIR` to Xcode, because the Command Line Tools lack SwiftUI's and
Swift Testing's macros. Without mise, export
`DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` yourself.

Version pins (Python, the Archipelago commit, the Universal Tracker tag) live in
[`helper/pins.env`](helper/pins.env). Development and packaging both read them.

## Building the app

```sh
mise run app       # build/Pallago.app, universal, ad-hoc signed: fine for local use
mise run release   # Developer ID signed, checked, notarized and stapled
```

`release` needs, once per Mac:

- a **Developer ID Application** certificate in the login keychain. Set
  `PALLAGO_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)"`;
- a notarytool keychain profile named `pallago-notary`. Create it with
  `xcrun notarytool store-credentials pallago-notary`, run in your own terminal so the
  credentials never land in a file or a log.

The scripts under `packaging/` do the work:

| Script | What it does |
|---|---|
| `build-runtime.sh` | Fuses the arm64 and x86_64 Python builds into `build/runtime`. It reruns only when the pins or the helper change |
| `build-app.sh` | Assembles and signs the bundle |
| `check-bundle.sh` | Runs the bundled helper on both architectures and re-verifies the signature |
| `notarize.sh` | Submits, staples, and requires Gatekeeper to report `Notarized Developer ID` |

## Rust app (preview)

A Rust and Tauri rewrite lives in `desktop/`. `desktop/crates/pallago-core` holds the logic,
`desktop/ui` holds the Svelte screens and `desktop/src-tauri` is the window shell. It will replace
the Swift app once it reaches parity on macOS, Windows and Linux. Until then, the Swift app above
is the one to use. CI builds it on all three systems (`.github/workflows/app.yml`).

`mise run desktop` runs it in dev with the dev helper (run `mise run setup` first).
`mise run desktop-dmg` builds a Developer ID signed, notarized `Pallago.dmg` (needs the same
keychain setup as `release`). `mise run test` now also runs the Rust tests and the screens' checks.

## Repository layout

| Path | Contents |
|---|---|
| `app/` | Swift package. `Pallago` is the SwiftUI app; `PallagoCore` holds the protocol client, session state and availability service |
| `helper/` | The Python availability helper, its adapters, tests and dev setup |
| `packaging/` | Runtime fusing, app assembly, signing, notarization |
| `bridge/` | The RetroArch bridge for Archipelago's BizHawk clients, bundled into the app |
| `docs/` | Design docs, UI spec and mockups, implementation plans, screenshots |

## CI

GitHub Actions runs `mise run setup` and then `mise run test` on a self-hosted Apple Silicon
runner for every pull request and every push to `main`. Because the repository is public, pull
requests from outside contributors need a maintainer's approval before any workflow runs.
