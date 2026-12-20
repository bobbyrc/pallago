"""One-shot catalog of the bundled Archipelago: its games, a game's options, and player settings files.

Run from the Archipelago directory (or with it on PYTHONPATH). Each command prints exactly one JSON line on stdout:

  catalog.py games
      -> {"version": "0.6.9", "games": ["A Link to the Past", ...],
          "installed": [{"file": "x.apworld", "game": "...", "error": "..." or null}, ...],
          "world_versions": {"Stardew Valley": "7.4.25", ...}}: "installed" is every .apworld in Archipelago's
          user worlds folder, with why it didn't load ("game" is "" when unknown); "world_versions" is each listed
          game's world version ("0.0.0" when the world names none), and "descriptions" is each listed game's
          docstring ("" when none); "builtin" is the package names of Archipelago's own worlds, which a user world
          file of the same name can't replace.
  catalog.py roms
      -> {"version": "0.6.9", "games": [{"game", "hashes": [md5, ...], "patch_file_endings": [".aplttp"],
          "rom_file_ending": ".sfc", "description": "..."}, ...]}: every game Archipelago has loaded, except its
          hidden worlds. "hashes" (the base ROM's MD5s, [] when Archipelago can't check it), "patch_file_endings"
          and "rom_file_ending" are empty unless Archipelago patches a ROM for the game. A game whose base ROM
          Archipelago builds from several ROMs (SMZ3) also has "parts": [{"label", "hashes", "rom_file_ending"}].
  catalog.py options <game>
      -> {"game": "...", "groups": [{"name": "Game Options", "collapsed": false, "options": [OPTION, ...]}, ...]}
      OPTION = {"key", "name", "description", "type", "default", ...}, where type is one of
        "toggle" (default: bool), "choice" ("choices": [{"value", "label"}], default: a value),
        "range" ("min", "max", "named": [{"label", "value"}] for values with a name, default: int, or a string
          such as "random" that is then also listed in "named"),
        "text" ("choices" may suggest values; default: string),
        "set" and "list" ("keys": the values allowed, default: a sorted list of some of them),
        "dict" ("keys", optional "min" and "max": a count per key, default: {key: count} without zero counts).
      Only options Archipelago shows on its simple options page are listed; the rest keep their defaults, and so do
      lists, sets and dicts without a known set of keys (plando, item links).
  catalog.py write   (stdin: {"game": "...", "name": "...", "options": {"key": value, ...}})
      -> {"yaml": "<file text>"}, after Archipelago's own generator has loaded the file.
Problems the user can fix reply {"error": "<plain sentence>"}; a crash exits non-zero with a traceback on stderr.
"""
import json
import os
import sys
import tempfile
import traceback
import zipfile
from inspect import cleandoc

import yaml

NAME_LIMIT = 16  # Archipelago cuts longer names to this length when it generates


def load_worlds():
    from worlds.AutoWorld import AutoWorldRegister
    return AutoWorldRegister.world_types


def listed_games(worlds) -> list[str]:
    """The games the Library offers: every world except the hidden ones and the generic and tracker worlds."""
    return [n for n, w in worlds.items() if not w.hidden and n not in ("Archipelago", "Universal Tracker")]


def describe_world(world) -> str:
    """The world's docstring, cleaned, with every line break turned into a space ("" when it has none)."""
    return " ".join(cleandoc(world.__doc__ or "").split())


def list_games() -> dict:
    from Utils import __version__
    worlds = load_worlds()
    names = sorted(listed_games(worlds), key=str.casefold)
    # recipes: each game's world_version ("7.4.25"), which PC game recipes match against.
    versions = {n: worlds[n].world_version.as_simple_string() for n in names}
    descriptions = {n: describe_world(worlds[n]) for n in names}
    return {"version": __version__, "games": names, "installed": installed_worlds(), "world_versions": versions,
            "descriptions": descriptions, "builtin": builtin_packages()}


def builtin_packages() -> list[str]:
    """The world folders (and bundled .apworld stems) in Archipelago's own worlds folder. A user world file of the
    same name is never used: the built-in one wins."""
    import worlds
    return sorted({os.path.splitext(s.path)[0] for s in worlds.world_sources if s.relative})


def manifest_game(path: str) -> str:
    try:
        with zipfile.ZipFile(path) as z:
            name = next((n for n in z.namelist() if n.count("/") == 1 and n.endswith("/archipelago.json")), None)
            return str(json.loads(z.read(name)).get("game") or "") if name else ""
    except (OSError, zipfile.BadZipFile, ValueError, AttributeError):
        return ""


def installed_worlds() -> list[dict]:
    """Each .apworld in the user worlds folder: its game, and why Archipelago didn't load it (None when it did)."""
    import worlds
    folder = worlds.user_folder
    if not folder or not os.path.isdir(folder):
        return []
    loaded = {os.path.normcase(os.path.abspath(w.__file__)): game for game, w in load_worlds().items()}
    out = []
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".apworld") or name.startswith(("_", ".")):
            continue
        path = os.path.normcase(os.path.abspath(os.path.join(folder, name)))
        game = next((g for f, g in loaded.items() if f.startswith(path + os.sep)), None)
        error = None
        if game is None:
            stem = name[:-len(".apworld")]
            # A copy of a built-in world whose manifest names no game: name the built-in world's game.
            builtin = os.path.normcase(os.path.abspath(os.path.join(worlds.local_folder, stem))) + os.sep
            game = manifest_game(path) or next((g for f, g in loaded.items() if f.startswith(builtin)), "")
            # Import errors are keyed by the file's stem, version refusals by the game.
            error = worlds.failed_world_loads.get(stem) or worlds.failed_world_loads.get(game)
            if not error and game in load_worlds():
                error = f"Archipelago already includes {game}, so this copy isn't used."
            error = error or "Archipelago didn't load this file."
        out.append({"file": name, "game": game, "error": error})
    return out


def list_roms() -> dict:
    """Every game Archipelago has loaded (hidden worlds such as the generic "Archipelago" and Universal
    Tracker left out); the ROM fields are filled only for the games Archipelago patches a ROM for."""
    from Utils import __version__
    from worlds.Files import AutoPatchRegister
    worlds = load_worlds()
    games: dict[str, dict] = {}

    def entry(game: str) -> dict:
        return games.setdefault(game, {"game": game, "hashes": [], "patch_file_endings": [], "rom_file_ending": "",
                                       "description": describe_world(worlds[game]) if game in worlds else ""})

    for name in listed_games(worlds):
        entry(name)
    # file_endings, not patch_types: patch_types keeps one class per game, so Red and Blue would lose Red.
    for ending, patch in sorted(AutoPatchRegister.file_endings.items()):
        game = entry(patch.game)
        game["rom_file_ending"] = getattr(patch, "result_file_ending", "")
        known = getattr(patch, "hash", None)
        for md5 in [known] if isinstance(known, str) else (known or []):
            if md5 not in game["hashes"]:
                game["hashes"].append(md5)
        game["patch_file_endings"].append(ending)
    for game in games.values():
        game["hashes"].sort()
    # smz3: each part's MD5 comes from the world's own constant, so a new pin can't leave a stale copy here.
    import importlib
    from play import parts, rom_games
    for name, (module_name, game_parts) in parts().items():
        if name in games:
            module = importlib.import_module(module_name)
            games[name]["parts"] = [{"label": label, "hashes": [getattr(module, constant)],
                                     "rom_file_ending": games[name]["rom_file_ending"]}
                                    for label, _, constant in game_parts]
    # patch: Archipelago registers no patch handler for these (Ocarina of Time's .apz5), so its games/ file says what pallago patches.
    for name, spec in rom_games().items():
        if "patch" in spec and name in games:
            games[name].update(hashes=sorted(spec["patch"]["base_checksums"]),
                               rom_file_ending=spec["patch"]["result_file_ending"],
                               patch_file_endings=[spec["patch"]["patch_file_ending"]])
    return {"version": __version__, "games": sorted(games.values(), key=lambda g: g["game"].casefold())}


def option_keys(option, world, groups: bool) -> list[str]:
    """The values a list, set or dict option accepts, as Archipelago's own options page offers them."""
    if option.valid_keys:
        keys = option.valid_keys
        return list(keys) if isinstance(keys, (list, tuple)) else sorted(keys)
    if option.verify_item_name:
        names, everything = world.item_names, "Everything"
        named_groups = world.item_name_groups
    elif option.verify_location_name:
        names, everything = world.location_names, "Everywhere"
        named_groups = world.location_name_groups
    else:
        return []
    # Sets also take the game's named groups, such as "Badges"; counts take single items only.
    extra = sorted(g for g in named_groups if g != everything) if groups and option.convert_name_groups else []
    return extra + sorted(set(names) - set(extra))


def describe(key: str, option, world) -> dict | None:
    import Options

    def choices(lookup: dict) -> list[dict]:
        return [{"value": name, "label": option.get_option_name(i)} for i, name in lookup.items()]

    doc = cleandoc(option.__doc__) if option.__doc__ else ""
    out = {"key": key, "name": getattr(option, "display_name", key), "description": doc}
    default = option.default
    if issubclass(option, Options.Toggle):
        out.update(type="toggle", default=bool(default))
    elif issubclass(option, Options.TextChoice):
        out.update(type="text", choices=choices(option.name_lookup),
                   default=option.name_lookup.get(default, default) if isinstance(default, int) else str(default))
    elif issubclass(option, Options.Choice):
        listed = choices(option.name_lookup)
        default = option.name_lookup.get(default, default)
        if all(c["value"] != default for c in listed):  # e.g. "random", which the yaml accepts but isn't an option
            listed.insert(0, {"value": default, "label": str(default).replace("_", " ").title()})
        out.update(type="choice", choices=listed, default=default)
    elif issubclass(option, Options.Range):
        named = getattr(option, "special_range_names", {})
        listed = [{"label": n.replace("_", " ").title(), "value": v} for n, v in named.items()]
        if not isinstance(default, int):  # e.g. "random"
            listed.insert(0, {"label": str(default).replace("_", " ").title(), "value": default})
        out.update(type="range", min=option.range_start, max=option.range_end, named=listed, default=default)
    elif issubclass(option, Options.FreeText):
        out.update(type="text", choices=[], default=str(default))
    elif issubclass(option, Options.OptionCounter) and (keys := option_keys(option, world, groups=False)):
        out.update(type="dict", keys=keys, min=option.min, max=option.max,
                   default={k: v for k, v in sorted(default.items()) if v})
    elif issubclass(option, (Options.OptionSet, Options.OptionList)) and (keys := option_keys(option, world, groups=True)):
        out.update(type="set" if issubclass(option, Options.OptionSet) else "list", keys=keys, default=sorted(default))
    else:
        return None  # free-form lists, sets and dicts: no simple control, so the default stands
    return out


def game_options(game: str) -> dict:
    from Options import Visibility, get_option_groups
    world = load_worlds().get(game)
    if world is None:
        return {"error": f"This copy of Archipelago doesn't include {game}."}
    collapsed = {g.name: g.start_collapsed for g in world.web.option_groups}
    groups = []
    for name, options in get_option_groups(world, Visibility.simple_ui).items():
        described = [d for k, o in options.items() if (d := describe(k, o, world)) is not None]
        if described:
            groups.append({"name": name, "collapsed": collapsed.get(name, False), "options": described})
    return {"game": game, "groups": groups}


def name_problem(name: str) -> str | None:
    """Archipelago's own name rules (Generate.handle_name), said plainly. None means the name is fine."""
    if not name.strip():
        return "Choose a player name."
    if name != name.strip():
        return "A player name can't start or end with a space."
    if len(name) > NAME_LIMIT:
        return f"A player name can be at most {NAME_LIMIT} characters."
    if name == "Archipelago":
        return "“Archipelago” is reserved. Choose another player name."
    if any(c in name for c in "{}%"):
        return "A player name can't contain { } or %."
    return None


def write(request: dict) -> dict:
    from Utils import __version__
    game, name, values = request["game"], request["name"], request.get("options", {})
    if problem := name_problem(name):
        return {"error": problem}
    world = load_worlds().get(game)
    if world is None:
        return {"error": f"This copy of Archipelago doesn't include {game}."}
    requires: dict = {"version": __version__}
    if (world_version := world.world_version.as_simple_string()) != "0.0.0":
        requires["game"] = {game: world_version}
    data = {"name": name, "description": f"{game} settings for {name}, made with pallago",
            "game": game, "requires": requires, game: values}
    text = ("# Archipelago player settings. Send this file to whoever is hosting the game.\n"
            + yaml.safe_dump(data, sort_keys=False, allow_unicode=True))
    if problem := validate(text):
        return {"error": problem}
    return {"yaml": text}


def validate(text: str) -> str | None:
    """Loads the file the way Generate.py does. Returns a plain sentence when it's rejected."""
    import Generate
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "player.yaml")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        try:
            for weights in Generate.read_weights_yamls(path):
                Generate.roll_settings(weights)
        except Exception as e:
            causes = []
            while e is not None:
                causes.append(str(e))
                e = e.__cause__ or e.__context__
            return "Archipelago rejected these settings: " + " ".join(c for c in causes if c)
    return None


def run(argv: list[str], stdin) -> dict:
    if argv[:1] == ["games"]:
        return list_games()
    if argv[:1] == ["roms"]:
        return list_roms()
    if argv[:1] == ["options"] and len(argv) == 2:
        return game_options(argv[1])
    if argv[:1] == ["write"]:
        return write(json.load(stdin))
    raise SystemExit("usage: catalog.py games | roms | options <game> | write < request.json")


if __name__ == "__main__":
    # Keep fd 1 for the reply only: Archipelago and C extensions print to fd 1 directly.
    # Windows would write \r\n and use the ANSI code page; the wire is UTF-8 with \n.
    sys.stdin.reconfigure(encoding="utf-8")
    out = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    import play
    play.use_user_dir()
    try:
        reply = run(sys.argv[1:], sys.stdin)
    except SystemExit:
        raise
    except Exception:
        traceback.print_exc()
        sys.exit(1)
    out.write(json.dumps(reply) + "\n")
    out.flush()
