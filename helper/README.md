# helper/

Python that Pallago bundles: `availability_helper.py`, `catalog.py`, `host.py`, `play.py`.
They run on macOS, Windows and Linux. You need `uv` and `git`.

| What | macOS / Linux | Windows (PowerShell) |
|---|---|---|
| Build `helper/.dev` (Archipelago, Universal Tracker and a venv) | `helper/setup-dev.sh` | `helper/setup-dev.ps1` |
| Helper tests (extra arguments go to `unittest`) | `helper/test.sh` | `helper/test.ps1` |
| Bridge tests | `uv run --no-project --python 3.13 helper/dev.py bridge-test` | same |

Each wrapper calls `helper/dev.py`. Versions are pinned in `pins.env`.
