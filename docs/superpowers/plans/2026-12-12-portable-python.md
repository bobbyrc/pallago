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
| 7 | `packaging/test_fuse.py` | `cc -arch` and `lipo` exist | Skip the two tests that need them when they are missing. `test_nonempty_out_raises` no longer builds dylibs. `fuse.py` itself is macOS-only tooling (universal2) and is unchanged. | the suite itself on Linux and Windows |

Checked and left alone:
- **Process groups.** No Python code uses them. Stopping children is the app's job: wave 2 core
  stops each helper by closing stdin, then kills it by PID.
- **Path joins** such as `user_dir + "/Players"` and `d + "/p.yaml"`. Windows accepts `/`.
- **YAML written without an encoding.** `yaml.safe_dump` escapes non-ASCII by default, so the
  bytes are ASCII. `catalog.validate` already writes UTF-8.
- **`~` and case-insensitive file systems.** None of this Python expands `~` or compares paths by
  case. Paths come in absolute from the app.

## Live check (RetroArch on ubuntu-latest)

See "Results" below.

## Results

(filled in at the end of the stream)
