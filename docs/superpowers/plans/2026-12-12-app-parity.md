# macOS parity checklist: the Tauri app against the Swift app

Status: 2026-12-12, wave 2 app stream. One row per item in README's "Works today" column.

## How the checks were run

- **The real Tauri app**, not the browser fake: the debug build `desktop/target/debug/pallago`
  (dev helper from `helper/.dev`), and the packaged `Pallago.app` for the last row.
- **Driven through the macOS accessibility API** (Orca's computer-use CLI), in the background,
  reading the window's accessibility tree after each step. Native Open dialogs were driven in the
  foreground with the user's approval.
- **Light and dark** were forced per run with `PALLAGO_APPEARANCE=light|dark`, a shell-only switch
  that sets the window's theme without changing the system setting.
- **No real user data:** every run used a temporary `HOME`, so settings, recent rooms, hosted games
  and the installed mGBA core went to a scratch folder.
- **The local room** was `MultiServer.py` on `127.0.0.1:38281` with a fresh Emerald seed (as
  `mise run room`), its console fed from a file so `/send` and `/send_location` could be typed.
  **The archipelago.gg stand-in** for links was a static file server on `127.0.0.1:8099` serving
  `/room/localroom` and `/api/room_status/localroom` (`{"players":[["Bridge","Pokemon Emerald"]],
  "last_port":38281}`), so the link `http://127.0.0.1:8099/room/localroom` resolved exactly as an
  archipelago.gg link does.
- Screenshots are window captures at 1×, under `evidence/rust-app/`. The Swift captures they pair
  with are listed per row.

## Checklist

| Works today (README) | How it was checked in the real Tauri app | Rust evidence | Swift evidence | Result |
|---|---|---|---|---|
| **Home**: drop a patch file, or choose Join, Make my player file or Host; recent rooms with Resume | Home rendered in both modes. Choosing a patch through the drop zone's Open dialog opened Play. Recent rooms appeared after joins, and Resume (by keyboard) went through Join to the tracker | `home-light`, `home-recent-light`, `home-recent-dark` | `specs/evidence-join/home-*`, `home-recent-*` | Pass. Drag and drop from Finder not exercised (needs a real drag); the screens' drop handler is unit-tested |
| **Join**: a room link or an address, then pick your name | Link: `http://127.0.0.1:8099/room/localroom` → player list from the stand-in → "Room: 127.0.0.1:38281" → Join → tracker. Address: `127.0.0.1:38281` → name typed → Join → tracker | `join-link-pick-light`, `join-address-dark` | `specs/evidence-join/join-link-*`, `join-pick-*` | Pass |
| **Make my player file** | Pokémon Emerald chosen from the catalog, name typed. Copy put the real YAML (from `catalog.py`) on the clipboard and showed "Copied". Save went through the real save panel and wrote the same YAML; "Saved to …" and Show in folder appeared, and Show in folder opened Finder with the file selected | `player-file-emerald-light`, `player-file-emerald-dark`, `player-file-copied-light`, `player-file-copied-dark` | `plans/evidence/player-file-emerald-*` | Pass. No "Saved to" screenshot: in the background the save panel saved into its last-used folder, another project's scratch folder, so that capture showed a foreign path and was not kept |
| **Host a game** on this computer, then join it | Two player files chosen through the Open dialog (foreground), "On this computer", Create game. `host.py serve` listened on `*:38281` (design decision 6), the screen showed the LAN address, and "Join as Bridge" joined the tracker. Closing the window stopped the hosted game | `host-light`, `host-collect-light`, `host-ready-this-computer-light`, `host-joined-tracker-light` | `plans/evidence/host-collect-*`, `host-ready-*`, `host-joined-tracker-light` | Pass, light only. **Gap:** no dark Host captures (each run needs a foreground Open dialog). The archipelago.gg route was not run: it uploads to the live site |
| **Play** a Pokémon Emerald patch: checklist, patch, RetroArch, bridge, tracker | The hosted game's Bridge patch opened through the Open dialog, and at launch as a command-line argument (the queued open-files path). The checklist asked for the room address, found `/Applications/RetroArch.app`, and Install downloaded the mGBA core into the temp home | `play-checklist-light`, `play-checklist-core-light`, `play-checklist-dark` | `plans/evidence/play-checklist-*` | **Not verified end to end.** Choosing the ROM was refused by the agent's own permission layer before anything ran, so patching, RetroArch through LaunchServices, the bridge and the tracker join from Play were not reached |
| Joining a room as a tracker, with reconnect and back-off | Joins as above, Disconnect, and rejoin. A server drop while connected was not staged | (tracker rows) | — | Pass for join and disconnect. Reconnect and back-off are covered by `ap_client` tests only |
| **Tracker window**: checks by region, Available / All / Done, Activity, light and dark | After `/send Bridge Stone Badge` and `/send Bridge HM01 Cut`, Activity listed both and Available grew from 18 to 23. After `/send_location Bridge Route 102 - Item`, the count went to 1 of 194 and Route 102 left Available. The same in dark through the address join (Knuckle Badge; Route 104 location). Filters and regions worked by keyboard | `tracker-joined-light`, `tracker-after-send-light`, `tracker-after-location-light`, `tracker-after-send-dark`, `tracker-after-location-dark` | `specs/evidence-join/joined-tracker-*`, `plans/evidence/tracker-*`, `tracker-live-light` | Pass |
| Which checks are reachable now, for Pokémon Emerald | The availability helper ran in the real app: "18 available now" on join, 23 after the badge and HM, 22 after the location | (tracker rows) | `plans/evidence/available-*` | Pass |
| A universal, signed, notarized app that bundles Python and the bridge, and opens `.apemerald` from Finder | See "Packaged app" below | `packaged-open-apemerald-light`, `packaged-open-apemerald-dark`, `packaged-tracker-light` | | Pass, opened with `open -a` (the same open-documents event Finder sends), not a literal double-click |

## Accessibility (accessibility tree, not VoiceOver)

By the coordinator's decision this was checked from the macOS accessibility tree of the real app,
which is what VoiceOver reads, and not with VoiceOver speaking.

| Rule (from `2026-12-12-ui.md`) | Home | Join | Tracker |
|---|---|---|---|
| Every control named | Buttons read "Join a game Paste the room link…", "Resume Pokemon Emerald as Bridge" | "Room link" field, "Who are you?" radios named "Bridge Pokemon Emerald", "Password (only if your host set one)" | "Show checks" radio group (Available, All, Done); regions read "Route 102 , 1 available , 0 of 1 done"; Disconnect |
| Headings | "Ready to play?", "RECENT" | "Join a game" | "N of 194 checks", "ACTIVITY" |
| State exposed | — | radio value | radio values; region rows report "(expanded)"; check marks named "Done" / "Not done yet" on Play |
| Keyboard path | Tab reaches every button in order; Return on Resume opens Join and joins | Tab and Return | Tab to the filters, arrow keys move within the radio group, Tab to a region, Return expands it |
| Visible focus | `a11y-focus-home-dark` | | `a11y-tracker-keyboard-dark` |

Finding: two recent rooms with the same game and player both read "Resume Pokemon Emerald as
Bridge", so a screen reader can't tell them apart (the visible text shows the room). The name
should include the room. Left for wave 3.

## Packaged app

Built with `PALLAGO_SIGN_IDENTITY="Developer ID Application: …" mise run desktop-dmg`, which runs `packaging/build-tauri-macos.sh` (about two minutes, plus notarization).

| Check | Result |
|---|---|
| Universal binary | `lipo -archs` on `Contents/MacOS/pallago`: `x86_64 arm64` |
| Bundled runtime | `Contents/Resources` holds `python/bin/python3.13`, `Archipelago/`, `helper/`, `bridge/`; `.complete` removed |
| App signature | `sign-macos.sh` signed each Mach-O, then the app; `codesign --verify --deep --strict` valid |
| Notarization | `notarize.sh build/Pallago.dmg`: `status: Accepted`, stapled; `stapler validate` worked |
| Gatekeeper, dmg | `spctl -a -t open --context context:primary-signature -vv`: `accepted`, `source=Notarized Developer ID` |
| Gatekeeper, app inside the dmg | `spctl -a -vv` on the mounted `Pallago.app` and on a copy: `accepted`, `source=Notarized Developer ID` |
| Document type | Info.plist declares `.apemerald` with UTI `io.github.bobbyrc.pallago.apemerald` (Viewer, Owner); LaunchServices lists the UTI as claimed after `lsregister -f` |
| Cold launch with a patch | `open -a Pallago.app AP_…_P1_Bridge.apemerald` with the app not running: the app started on Play for Pokémon Emerald as Bridge, so the file queued before the screens subscribed was delivered (`packaged-open-apemerald-light`, `-dark`) |
| Open into the running app | From Home, the same `open -a`: Play again, one process |
| Bundled helper under the hardened runtime | Resume into the local room: Connected, tracker "2 of 194", "21 available now", with the helper running from `Contents/Resources/python` (`packaged-tracker-light`) |
| Quit | The close button ended the app and its helper |

Gaps: not a literal Finder double-click. The Swift Pallago uses the same bundle identifier, so which copy Finder picks by default depends on the machine; `open -a` sends the same open-documents event to the chosen copy. Runs used a temporary HOME, so no real settings were touched.

## Other findings

- **Compressed WebSocket:** the room logs "your client does not support compressed websocket
  connections! It may stop working in the future." pallago-core's WebSocket client
  (tokio-tungstenite) does not offer permessage-deflate. Not a parity failure today; a risk
  for wave 3.
- **Native dialogs and automation:** the background accessibility path can't drive macOS Open
  and Save panels, so those steps needed the foreground.
