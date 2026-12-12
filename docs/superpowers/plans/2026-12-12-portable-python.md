# Wave 1, portable-python: the Python helpers on Windows and Linux

Goal: Pallago's Python (`helper/`, `bridge/`, `packaging/*.py`) runs and passes its tests on
Windows and Linux as well as macOS. No wire protocol changes. See
`docs/superpowers/specs/2026-12-12-cross-platform-rust-design.md`.

## Commands

| What | macOS / Linux | Windows (PowerShell) |
|---|---|---|
| Build `helper/.dev` | `helper/setup-dev.sh` (or `mise run setup`) | `helper/setup-dev.ps1` |
| Helper tests | `helper/test.sh` (or `mise run test:helper`) | `helper/test.ps1` |
| Bridge tests | `uv run --no-project --python 3.13 helper/dev.py bridge-test` | same |
| Packaging tests | `cd packaging && python3 -m unittest test_fuse` | same, with `python` |

All the wrappers call one script, `helper/dev.py` (`setup`, `test`, `bridge-test`), through
`uv run --no-project --python 3.13`. uv and git are the only prerequisites. The script keeps the
old stamp format in `helper/.dev/.requirements-installed`, so existing checkouts don't reinstall.

CI: `.github/workflows/python-xplat.yml` runs setup and the three suites on `windows-latest` and
`ubuntu-latest`. macOS stays on `ci.yml`.

## POSIX assumptions found, their fixes, and the tests that cover them

| # | Where | Assumption | Fix | Test |
|---|---|---|---|---|
| 1 | `helper/setup-dev.sh`, `test.sh` | bash, `shasum`, `cp -R`, `venv/bin/python`, `:` as the `PYTHONPATH` separator | One portable `helper/dev.py`. It uses `Scripts\python.exe` on Windows, `os.pathsep`, `hashlib`, `shutil.copytree`, and a `TemporaryDirectory` for the Universal Tracker clone, because git's read-only pack files break a plain `rmtree` on Windows. Thin `.sh` and `.ps1` wrappers. | `helper/test_dev.py`, plus every CI run on both OSes |
| 2 | `availability_helper.py`, `catalog.py`, `host.py` (`__main__`) | The protocol stdout is opened with `os.fdopen(.., "w")`. On Windows that writes `\r\n` and encodes with the ANSI code page. | `encoding="utf-8", newline="\n"` | `test_catalog …utf8_without_crlf`, `test_host InspectWireTests` |
| 3 | Same three helpers | stdin is read as UTF-8. Python on Windows decodes pipes with the ANSI code page, so a name like "Zoë" from the app arrives as mojibake. | `sys.stdin.reconfigure(encoding="utf-8")` | `test_catalog …utf8_without_crlf` sends UTF-8 bytes and expects "Zoë" back in the YAML |
| 4 | `play.py` | `print()` to stdout, same as #2 | `sys.stdout.reconfigure(encoding="utf-8", newline="\n")` | `test_play test_info_over_the_wire_is_utf8_with_lf` |
| 5 | `host.py serve` | `os.kill(os.getpid(), SIGTERM)` to stop the server when stdin closes. On Windows that is `TerminateProcess`: no save, exit code 15. | `signal.raise_signal(SIGTERM)` runs MultiServer's own handler. MultiServer uses `add_signal_handler` on POSIX and `signal.signal` on Windows. | `test_host ServeTests` (exit 0 and an `.apsave` after stdin closes) |
| 6 | `bridge/ra_bizhawk_bridge.py` | On UDP with nothing listening, only `ConnectionRefusedError` (macOS) is caught. Windows reports the ICMP port-unreachable as `ConnectionResetError`, on the next `recv` too, including in the drain loop. | Catch `ConnectionError` in both places | `test_bridge UnreachableRetroArchTest` |
| 7 | `bridge/ra_bizhawk_bridge.py` | The UDP socket can `recv` before it has sent anything. POSIX binds it on the first `sendto`; Windows raises `WinError 10022` (found by Windows CI: 11 of 12 bridge tests errored). | `sock.bind(("", 0))` in `RetroArch.__init__`, which is what POSIX did implicitly | every `BridgeTest` on Windows, and `UnreachableRetroArchTest` |
| 8 | `packaging/test_fuse.py` | `cc -arch` and `lipo` exist | Skip the two tests that need them when they are missing. `test_nonempty_out_raises` no longer builds dylibs. `fuse.py` itself is macOS-only tooling (universal2) and is unchanged. | the suite itself on Linux and Windows |

Checked and left alone:
- **Process groups.** No Python code uses them. Stopping children is the app's job: wave 2 core
  stops each helper by closing stdin, then kills it by PID.
- **Path joins** such as `user_dir + "/Players"` and `d + "/p.yaml"`. Windows accepts `/`.
- **YAML written without an encoding.** `yaml.safe_dump` escapes non-ASCII by default, so the
  bytes are ASCII. `catalog.validate` already writes UTF-8.
- **`~` and case-insensitive file systems.** None of this Python expands `~` or compares paths by
  case. Paths come in absolute from the app.

## Live check (RetroArch on ubuntu-latest)

`python-xplat.yml` installs `retroarch`, `libretro-mgba`, `xvfb`, `xauth` and `dbus-x11` from
Ubuntu. It runs RetroArch headless with
`dbus-run-session -- xvfb-run -a retroarch --appendconfig ra.cfg -L mgba_libretro.so test.gba`,
using `make_test_rom.py`'s ROM and a config with `network_cmd_enable`, the null audio driver,
`video_driver = "gl"` and `pause_nonactive = "false"`. It then measures a few things and runs
`live_check.py` through the bridge. Without `dbus-run-session`, RetroArch aborts on a GameMode
D-Bus error. The step is `continue-on-error`: it is a measurement, not a gate.

Measured on ubuntu-latest (x86_64), RetroArch 1.22.2+dfsg-2ubuntu1, mGBA core 0.10.5:

- `GET_STATUS`: `PLAYING game_boy_advance,test,crc32=f9b41f73`.
- Round trip: 1.2 ms median, against 16.5 ms on macOS. With Xvfb and null audio, RetroArch most
  likely runs without frame pacing, so frames come far faster than 60 per second. This is not a
  measure of a real desktop's per-frame timing. Re-measure on a real Linux desktop in wave 3.
- `READ_CORE_MEMORY` chunk limit: 1024, 2048, 4096 and 8192 bytes all answer, in about 1.2–1.5 ms.
  On macOS, 4096 timed out. The bridge's 1024-byte chunks are safe on both.
- `live_check.py` passes: the ROM name read, guarded writes (the passing guard wrote, the failing
  guard didn't), resume after a guarded write, a guarded write while playing in 33 ms, and an
  Emerald-shaped tick in 5.5 ms (the client polls every 125 ms).
- Windows: no live check. GitHub's Windows runners have no RetroArch package or display, so this
  is left for wave 3, on a real Windows machine.

## Results

- CI (`python-xplat.yml`) on ubuntu-latest: helper 53 tests OK, bridge 12 OK, packaging 8 OK
  (2 skipped: they need macOS's lipo/cc), and the live check passed.
- CI on windows-latest: helper 53 tests OK and packaging 8 OK (2 skipped). Bridge: see fix #7.
- macOS: `mise run test` passes locally (Swift 120, helper 53, packaging 8), and `ci.yml` is green.
- Archipelago itself needed no patch on either OS.
