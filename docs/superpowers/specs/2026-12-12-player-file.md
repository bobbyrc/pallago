# Player file: make the settings file a host asks for

Stream "player-file" of the easy-onboarding wave. A newcomer told "send me your YAML" opens Pallago, picks
their game, chooses a player name, changes a few options or none, and saves or shares the file.

## What the player sees (`PlayerFileView`)

- **Left:** "Your game", a search field and every game the bundled Archipelago can generate.
- **Right:** "Make your player file", with one sentence on what the file is for. Before a game is picked
  it says "Pick your game from the list to start".
- **Player name** card: the field plus Archipelago's rules in plain words (up to 16 characters, different
  from everyone else's). A name that breaks a rule shows why, in the hint colour, and disables Save.
- **Game options** card: "Everything starts at <game>'s usual settings. Change only what your group agreed
  on." The common options come first and the rest sit under a collapsed "More options (N)", in the game's own
  groups. Each row shows the option's name, the first paragraph of its description (the full text is in
  the tooltip and the accessibility hint) and one control:
  - on/off: a switch
  - one of a list: a menu
  - a number: a field, a stepper and the allowed range, plus a menu of named values ("Normal", "Random")
    when the game defines any
  - text: a field, plus a menu of suggestions when the game gives some
- **Footer:** Share… and Save…. Both ask Archipelago to build and check the file first. Save opens a save
  panel named `<name> - <game>.yaml`. Share opens the macOS share menu for a temporary copy. After a save,
  the footer says where the file went.
- **Remembered per game:** the name, the changed options and where the file was last saved
  (`UserDefaults` key `playerFile.<game>`). Picking that game again restores them.
- "‹ Home" (or Esc) calls `onDone`.

Screenshots: `docs/superpowers/plans/evidence/player-file-*.png` (light and dark).

### Which options count as common

Archipelago has no "common" flag, so the rule is: the first 8 options of the game's first group that isn't
collapsed. Authors list their important options first, and the first is usually Goal. The rule skips
Archipelago's generic `progression_balancing` and `accessibility`, which newcomers should leave alone. Every
other option goes under More options. `OptionLayout.split` holds the rule, and its tests pin it.

### Which options are shown at all

These are the options Archipelago shows on its own simple web options page (`Visibility.simple_ui`), and
only the kinds that have a simple control: on/off, choice, number and text. Lists, sets and dictionaries
(starting inventory, excluded locations, plando) are left out, so the generator uses their defaults. The
file holds only the options the player changed, so it stays short and the host's Archipelago fills in the
rest.

## `helper/catalog.py`

A one-shot command-line script, one process per request, documented at its top:

| Command | Reply (one JSON line on stdout) |
|---|---|
| `games` | `{"version", "games": [...]}`, every world that isn't hidden, sorted |
| `options <game>` | `{"game", "groups": [{"name", "collapsed", "options": [...]}]}` |
| `write` (request on stdin) | `{"yaml": "..."}` |

A problem the user can fix replies `{"error": "<plain sentence>"}`. A crash exits non-zero with a
traceback on stderr. As in `availability_helper.py`, fd 1 is moved to stderr before Archipelago is imported,
so nothing Archipelago prints can corrupt the reply.

- **Option schema:** read from Archipelago's own `get_option_groups` and option classes (the same source as
  `Options.generate_yaml_templates`). A default that isn't one of the listed values, such as ALttP's
  `"random"` medallions or The Witness's `"random"` range, is added to the choices, so the player sees it and
  can pick it again.
- **Validation:** `write` checks the name with the rules in `Generate.handle_name`, said plainly. It then
  loads the finished file through `Generate.read_weights_yamls` and `Generate.roll_settings`, the code a
  host's generator runs. A file Pallago saves is one Archipelago has accepted.
- **File shape:** a comment line, then `name`, `description`, `game`, and `requires` (the Archipelago
  version and the world version, as in Archipelago's own templates), then the game's section with the
  changed options.

## Swift (`PallagoCore/Catalog.swift`)

- `Catalog.live()` runs `catalog.py` with the frozen `HelperConfig.running("catalog.py")`: the bundled
  helper inside an `.app`, the dev checkout under `swift run`, never the dev checkout from an `.app`.
- `Catalog.runOnce` runs the process with stdin and stderr as temp files. Then there is no SIGPIPE if the
  script exits early, and a noisy stderr can't stall it. It stops the script after 120 s.
- The game list is cached in `~/Library/Caches/Pallago/catalog/<version>/games.json`. The version is read
  from `__version__` in the bundled `Archipelago/Utils.py`, without starting Python. Options are not cached,
  because a request takes about a second.
- `playerNameProblem` mirrors the Python name rules for instant feedback. Python's check is the one that
  counts.

## Packaging

`build-runtime.sh` copies every `helper/*.py` except `test_*.py` into the bundle. `build-app.sh` rebuilds
the runtime when any of those files changes. The host and play streams rely on this.

## Verification

- `helper/test_catalog.py`: game list, the option schemas for Pokemon Emerald and A Link to the Past, name
  rules, rejected values, and a CLI `write` whose output `Generate.py` turns into a multiworld `.zip` in a
  temp directory.
- `app/Tests/PallagoCoreTests/CatalogTests.swift`: decoding, error replies, the stdin request, game-list
  caching, the `running("catalog.py")` launch config, the version read, `runOnce` (input, failure,
  timeout), layout, changed options, drafts and file names. It also runs the dev `catalog.py` end to end.
- A one-off sweep wrote a defaults-only file for every listed game (about 100) and validated each one. None
  failed.
- `mise run app` built `build/Pallago.app` with `helper/catalog.py` inside. The bundled Python ran
  `catalog.py games` and `write` with the bundled environment and listed the games.

## Not done

- The Save and Share panels were not clicked through in the running app. The file they write is the
  `write` output covered by the tests above.
- Extra games (`.apworld` files) install from the Library's Community games screen (added later by the
  community stream); the game list then includes them.
- Options that are lists, sets or dictionaries can't be edited, and Archipelago's presets aren't offered.
