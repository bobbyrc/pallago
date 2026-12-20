# community-check

Checks every game on the community list (`INDEX_URL` in `desktop/crates/pallago-core/src/community.rs`) against
pallago without playing any of them: download, verify, install, load in pallago's Archipelago, read the options,
write a player file with default options, generate a one-player game, serve it, and start the tracker. The last
full run is summarised in `docs/community-games-report.md`.

```sh
mise run setup                                     # once: helper/.dev, which the image is built from
mise run community-check                           # every world; about 40 minutes with 2 jobs
mise run community-check -- --only ahit,sburbelago --keep   # some worlds, keeping their downloads and logs
uv run --no-project --python 3.13 python tools/community-check/check.py report RESULTS.json  # the report's tables
```

The results go to `pallago-community-check.json` in the temp folder unless `--out` says otherwise. `--keep` keeps
the work folder (each world's download, `result.json` and `container.log`) and prints where it is: delete it
yourself afterwards. Don't commit downloads or per-game logs.

## How it stays safe

A community game file is other people's Python code. It runs only inside the container.

- **Host (`check.py`, standard library only).** Fetches the list, picks each world's version exactly as
  `community::releases` does (newest eligible version; on a size or SHA-256 mismatch, the next older ones, as
  `community::download` does), downloads from GitHub release hosts only, refuses anything over 64 MB, checks the
  size and SHA-256, and reads the zip's file list and `archipelago.json` as `community::inspect` does. It never
  imports or runs a downloaded file.
- **Container (`in_container.py`).** One `podman run --rm` per world with `--network none`, `--read-only`, a tmpfs
  `/tmp`, user 1000, `--cap-drop all`, `no-new-privileges`, 1400 MB memory, 1.5 CPUs, 256 pids and a 420 s limit.
  The only mounts are the world's own folder read-only (`/in`) and one writable output folder (`/out`), both
  fresh under the temp folder.
- **Image.** Built from what `helper/dev.py setup` puts in `helper/.dev`: the pinned Python (`PYTHON_VERSION`), the
  pinned Archipelago with Universal Tracker, and the same filtered requirements, installed with the pinned uv. The
  build (not the check) uses the network. Remove it with `podman rmi localhost/pallago-community-check`.

## What each stage runs

The same helper code pallago runs, imported from `helper/` in the image:

| Stage | pallago's call |
|---|---|
| download, install | `community::releases`, `download`, `inspect`, `install` (ported to Python in `check.py`) |
| load | `catalog.py games`: the file is in `installed` with no error, and its game is offered |
| options | `catalog.py options <game>`, and its reply serialises as JSON |
| settings | `catalog.py write` with no options set, which Archipelago's generator then reads |
| inspect | `host.py inspect` on that file |
| generate | `host.py generate`: a one-player game |
| serve | `host.py serve`, then `ap_client.rs`'s handshake (GetDataPackage, Connect as a tracker) until `Connected` |
| tracker | `availability_helper.Session` with the `Connected` packet's `slot_data` and missing locations |

A stage is `ok`, `failed` with its error line (an exception's last line), or `timed out`; the tracker stage can also be
`unavailable: <reason>`, the reason pallago shows "no tracker" for (`no_adapter` for every game without an adapter
in `helper/adapters.py`).

## The report

`check.py report` prints the tables in `docs/community-games-report.md`: totals per stage and per class, and every
world that fails. `classify` in `check.py` gives each failure a class (a: the world, or what the sandbox lacks; b:
another Archipelago version; c: pallago) from that error line, through the `RULES` table. A failure no rule
matches gets class `?`: read its `container.log` (run with `--keep`) and add a rule.

The host stage also reads each world's Python files with `ast` (parsed, never run) for imports of the packages in
`WATCHED`, split into those imported on load and those imported only inside functions or client modules.

## What it can't tell

Anything that needs the real game or a ROM: whether the game's own client or mod connects, whether items arrive in
the game, and whether a world that reads a ROM while generating would generate with one (those fail at generate,
asking for the ROM). Generation uses each world's default options only, with one player; a world that needs other
games in the same room (a meta-world) fails here but may work in a real multiworld. The serve stage checks the
server side of pallago's handshake, not pallago's Rust decoding of the packets.

## Tests

`mise run test:community-check` (part of `mise run test`) tests the host stage's picking and verification against
the fixture `community.rs` tests use. No network, no Podman.
