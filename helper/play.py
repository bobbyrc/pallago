"""One-shot and long-running jobs for the Play flow, run by the app with the bundled Python.

CLI, one subcommand per call:

  play.py info <patch>                  prints one JSON line, the patch file's manifest:
                                        {"game", "player_name", "server", "base_checksum", "base_checksums", "result_file_ending"}
  play.py rom <patch> <rom>             checks the ROM is the one the patch needs; prints {"ok": true}
  play.py patch <patch> <rom> <output>  writes the patched game to <output> with Archipelago's own patch code (Ocarina of
                                        Time: pallago's own, since Archipelago has no handler for it); prints {"ok": true}
  play.py site-files <game> <path> <path>
                                        checks the ROM and the settings file the website gave the player for a game
                                        whose ROM is made there (Final Fantasy); prints {"name", "rom", "settings"}

A <rom> is the game file itself or a .zip holding exactly one game file.
  play.py client <address>              runs Archipelago's BizHawk Client headless against the room at <address>,
                                        talking to the game through the RetroArch bridge; runs until stopped
  play.py own <game> <address> <player> <rom>
                                        runs Archipelago's own client for <game> headless against the room at <address>
                                        (slot <player>, patched <rom>); prints "Running handler for <game>" once the
                                        client has reached the game; runs until stopped
  play.py sni-client <address>          runs Archipelago's SNI Client headless against the room at <address>, talking to the game through pallago's SNI; runs until stopped
  play.py base <game> <rom>... <output> builds the base ROM of a game made from several ROMs ("parts" in its games/ file)
                                        with Archipelago's own code, from one ROM per part in that order; prints {"ok": true}

Every failure prints {"error": "<plain words>"} as the last line of stdout and exits 1.
"""

import asyncio
import functools
import glob
import hashlib
import json
import logging
import os
import socket
import re
import sys
import tempfile
import threading
import time
import urllib.parse
import zipfile

import yaml

SNI_ADDRESS = "ws://127.0.0.1:23074"  # pallago's own SNI, started bound to loopback

# rom-games: one JSON file per ROM game, beside helper/ in the repository and in the packaged runtime (games/README.md).
GAMES_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "games")
GAME_KEYS = {"format", "game", "console", "core", "link"}
OPTIONAL_KEYS = {"client", "ready_line", "parts", "base", "core_options", "needs_sni", "patch", "connector", "finished_rom"}
FINISHED_KEYS = {"site", "made_from", "about", "rom"}
ROM_KEYS = {"extension", "skip", "title_at", "title", "name_at", "name_length", "original_sizes"}
ROM_LIMIT = 16 * 1024 * 1024
ANY_ROM_LIMIT = 64 * 1024 * 1024  # read_rom serves every game: GBA ROMs reach 32 MiB, N64 64 MiB
PATCH_ENTRY_LIMIT = 64 * 1024  # a patch's small YAML entry, such as Mystic Quest's setup.yaml
SETTINGS_LIMIT = 1024 * 1024  # the website's settings file is untrusted input; real ones are far smaller


class PlayError(Exception):
    """A failure the player can act on; its message is shown as is."""


def game_file_problem(game) -> str | None:
    """What is wrong with one parsed game file, or None. desktop/crates/pallago-core/src/game_files.rs checks the same."""
    if not isinstance(game, dict):
        return "not a JSON object"
    if unknown := sorted(set(game) - GAME_KEYS - OPTIONAL_KEYS):
        return f"unknown keys {unknown}"
    if missing := sorted(GAME_KEYS - set(game)):
        return f"missing keys {missing}"
    if game["format"] != 1:
        return f"unknown format {game['format']}"
    if game["link"] not in ("bridge", "sni", "own"):
        return f"unknown link {game['link']!r}"
    if (game["link"] == "own") != ("client" in game) or (game["link"] == "own") != ("ready_line" in game):
        return 'client and ready_line go with link "own", and only with it'
    if "needs_sni" in game and (game["needs_sni"] is not True or game["link"] != "own"):
        return 'needs_sni is true, and goes with link "own" only'
    if "base" in game and game["base"] != "rom_file":
        return f"unknown base {game['base']!r}"
    if "parts" in game:
        parts = game["parts"]
        if not isinstance(parts, dict) or set(parts) != {"module", "roms"} or not parts["roms"] or any(
                not isinstance(rom, dict) or set(rom) != {"label", "options", "md5_constant"} for rom in parts["roms"]):
            return 'parts must be {"module", "roms": [{"label", "options", "md5_constant"}, ...]}'
    if "patch" in game:
        patch = game["patch"]
        if not isinstance(patch, dict) or set(patch) != {"handler", "patch_file_ending", "base_checksums", "result_file_ending"}:
            return 'patch must be {"handler", "patch_file_ending", "base_checksums", "result_file_ending"}'
        if patch["handler"] not in PATCHERS:
            return f"unknown patch handler {patch['handler']!r}"
        if not all(isinstance(patch[key], str) and patch[key].startswith(".")
                   for key in ("patch_file_ending", "result_file_ending")):
            return "patch file endings must start with a dot"
        sums = patch["base_checksums"]
        if not isinstance(sums, list) or not sums or not all(
                isinstance(c, str) and re.fullmatch(r"[0-9a-f]{32}", c) for c in sums):
            return "patch base_checksums must be a non-empty list of 32 lowercase hex characters"
    if "connector" in game:
        if not isinstance(game["connector"], str) or not game["connector"].endswith(".lua"):
            return 'connector must be a file name ending in ".lua"'
        if game["link"] != "own":
            return 'connector goes with link "own", and only with it'
    if "finished_rom" in game:
        return finished_problem(game["finished_rom"])
    return None


def finished_problem(finished) -> str | None:
    """What is wrong with a game file's finished_rom key, or None. Only its shape: check_finished reads the ROM."""
    if not isinstance(finished, dict) or set(finished) != FINISHED_KEYS:
        return f"finished_rom must have exactly the keys {sorted(FINISHED_KEYS)}"
    if not isinstance(finished["site"], str) or not finished["site"].startswith("https://"):
        return "finished_rom site must start with https://"
    if finished["made_from"] not in ("settings", "patch"):
        return f"unknown made_from {finished['made_from']!r}"
    if not isinstance(finished["about"], str):
        return "finished_rom about must be a sentence"
    rom = finished["rom"]
    if not isinstance(rom, dict) or not ROM_KEYS <= set(rom) <= ROM_KEYS | {"patch_name"}:
        return f"finished_rom rom must have the keys {sorted(ROM_KEYS)}, and optionally patch_name"
    if "patch_name" in rom and (finished["made_from"] != "patch" or not (
            isinstance(rom["patch_name"], list) and len(rom["patch_name"]) == 2
            and all(isinstance(part, str) for part in rom["patch_name"]))):
        return 'patch_name goes only with made_from "patch", as [entry, key]'
    numbers = [rom[key] for key in ("skip", "title_at", "name_at", "name_length")]
    if not isinstance(rom["original_sizes"], list) or not all(
            type(n) is int for n in numbers + rom["original_sizes"]):
        return "finished_rom rom takes whole numbers, and original_sizes is a list of them"
    if not isinstance(rom["extension"], str) or not isinstance(rom["title"], str) or not rom["title"].isascii():
        return "finished_rom rom extension must be text, and title ASCII text"
    return None


@functools.cache
def rom_games(folder: str = GAMES_DIR) -> dict[str, dict]:
    """Every ROM game pallago can start, by Archipelago game name, from its file in games/."""
    games = {}
    for path in sorted(glob.glob(os.path.join(folder, "*.json"))):
        with open(path, encoding="utf-8") as f:
            game = json.load(f)
        if problem := game_file_problem(game):
            raise ValueError(f"games/{os.path.basename(path)}: {problem}")
        games[game["game"]] = game
    if not games:
        raise ValueError(f"no game files in {folder}")
    return games


def parts() -> dict[str, tuple[str, list[tuple[str, str, str]]]]:
    """smz3: games whose base ROM Archipelago builds from several ROMs. Per game: the module that builds it, and per part
    the label a player understands, the settings group whose rom_file Archipelago reads, and that module's MD5 constant."""
    return {name: (game["parts"]["module"], [(rom["label"], rom["options"], rom["md5_constant"])
                                             for rom in game["parts"]["roms"]])
            for name, game in rom_games().items() if "parts" in game}


def site_name(game: str) -> str:
    """The host of the website a finished ROM is made on, for the messages: finalfantasyrandomizer.com."""
    return urllib.parse.urlsplit(rom_games()[game]["finished_rom"]["site"]).hostname


def patch_value(patch_file: str, entry: str, key: str):
    """One key of a patch zip's YAML entry; None when the zip, the entry or the key is missing."""
    try:
        with zipfile.ZipFile(patch_file) as z:
            if z.getinfo(entry).file_size > PATCH_ENTRY_LIMIT:
                return None
            with z.open(entry) as f:
                raw = f.read(PATCH_ENTRY_LIMIT + 1)  # the declared size can lie
            doc = None if len(raw) > PATCH_ENTRY_LIMIT else yaml.safe_load(raw)
    except (OSError, KeyError, zipfile.BadZipFile, yaml.YAMLError, RecursionError):
        return None
    return doc.get(key) if isinstance(doc, dict) else None


def check_finished(game: str, data: bytes, patch_file: str | None) -> str:
    """The player's name in a finished ROM of game, or the PlayError saying why it isn't one."""
    finished = rom_games()[game]["finished_rom"]
    rom = finished["rom"]
    title = rom["title"].encode("ascii")
    title_at = rom["skip"] + rom["title_at"]
    has_title = data[title_at:title_at + len(title)] == title
    if not has_title and len(data) in rom["original_sizes"]:
        raise PlayError(f"That's your original {game} ROM. Choose the one the website made.")
    name_at = rom["skip"] + rom["name_at"]
    name = data[name_at:name_at + rom["name_length"]].replace(b"\0", b"").decode("utf-8", "replace").strip()
    if not has_title or not name:
        raise PlayError(f"That isn't a {game} ROM from {site_name(game)}.")
    if finished["made_from"] == "patch" and "patch_name" in rom and patch_file is not None:
        entry, key = rom["patch_name"]
        if patch_value(patch_file, entry, key) != name:
            raise PlayError("That ROM was made from a different game's file. Make it again from this game's file.")
    return name


def check_file(game: str, path: str, patch_file: str | None = None) -> str:
    """check_finished on the file at path; a file over ROM_LIMIT is no ROM of the game."""
    with open(path, "rb") as f:
        data = f.read(ROM_LIMIT + 1)
    if len(data) > ROM_LIMIT:
        raise PlayError(f"That isn't a {game} ROM from {site_name(game)}.")
    return check_finished(game, data, patch_file)


def settings_manifest(path: str) -> dict | None:
    """The manifest of a ROM from a game that starts from the website's settings file, or None if the file is no such ROM."""
    games = {name: game for name, game in rom_games().items() if game.get("finished_rom", {}).get("made_from") == "settings"}
    extension = os.path.splitext(path)[1].lower()
    failures = {}
    for game, spec in games.items():
        try:
            name = check_file(game, path)
        except PlayError as e:
            failures[game] = e
            continue
        except OSError:
            return None
        return {"game": game, "player_name": name, "server": "", "base_checksum": "", "base_checksums": [],
                "result_file_ending": spec["finished_rom"]["rom"]["extension"]}
    same_ending = [game for game in games if games[game]["finished_rom"]["rom"]["extension"] == extension]
    if len(same_ending) == 1 and same_ending[0] in failures:
        raise failures[same_ending[0]]  # the file says what game it is, so say why it isn't a ROM of it
    return None


def read_manifest(patch: str) -> dict:
    if not zipfile.is_zipfile(patch) and (manifest := settings_manifest(patch)):
        return manifest
    try:
        with zipfile.ZipFile(patch) as z:
            manifest = json.loads(z.read("archipelago.json"))
    except (OSError, KeyError, zipfile.BadZipFile, ValueError) as e:
        raise PlayError("This isn't an Archipelago patch file, or it is damaged.") from e
    if not isinstance(manifest, dict):
        raise PlayError("This isn't an Archipelago patch file, or it is damaged.")
    if not manifest.get("game") or not manifest.get("player_name"):
        raise PlayError("This patch file doesn't say which game or player it is for.")
    checksums = checksums_of(manifest.get("base_checksum"))
    ending = manifest.get("result_file_ending") or ""
    # A game Archipelago registers no patch handler for (Ocarina of Time) gets both from its games/ file only, so a
    # crafted patch can't name the ROM that passes the check before pallago decompresses it.
    if own := rom_games().get(manifest["game"], {}).get("patch"):
        checksums, ending = own["base_checksums"], own["result_file_ending"]
    # An auto patch (Zillion's) writes neither into its manifest; the handler Archipelago registered for the file has both.
    if not checksums or not ending:
        handler = registered_handler(patch)
        checksums = checksums or checksums_of(getattr(handler, "hash", None))
        ending = ending or getattr(handler, "result_file_ending", None) or ""
    return {
        "game": manifest["game"],
        "player_name": manifest["player_name"],
        "server": manifest.get("server") or "",
        "base_checksum": checksums[0] if checksums else "",
        "base_checksums": checksums,
        "result_file_ending": ending,
    }


def checksums_of(raw) -> list[str]:
    """A base checksum is a string, or a list when the patch accepts several base ROMs (e.g. cartridge and Advance
    Collection); lowercase, empties dropped."""
    checksums = [raw] if isinstance(raw, str) else [c for c in raw or [] if isinstance(c, str)]
    return [c.lower() for c in checksums if c]


def registered_handler(patch: str):
    """The patch handler class Archipelago registered for this file's ending, or None."""
    use_user_dir()
    import worlds  # noqa: F401  registers every world's patch handler
    from worlds.Files import AutoPatchRegister
    return AutoPatchRegister.get_handler(patch)


def use_user_dir() -> None:
    # Archipelago caches these paths on first use, so set them before anything else reads them.
    if user_dir := os.environ.get("PALLAGO_AP_USER_DIR"):
        os.makedirs(user_dir, exist_ok=True)
        import Utils
        Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir


def read_rom(manifest: dict, rom: str, patch_file: str | None = None) -> bytes:
    """The ROM's bytes, from the file or from the one game file inside a zip, checked against the patch,
    or for a finished ROM by the game's own check."""
    game = manifest["game"]
    finished = rom_games().get(game, {}).get("finished_rom")
    ending = (finished["rom"]["extension"] if finished else manifest["result_file_ending"]).lower()
    too_big = f"That file is too big to be a {game} ROM."
    try:
        if zipfile.is_zipfile(rom):
            with zipfile.ZipFile(rom) as z:
                names = [n for n in z.namelist() if not n.startswith("__MACOSX/") and n.lower().endswith(ending)]
                if len(names) != 1:
                    raise PlayError(f"That zip should hold exactly one {game} ROM ({ending} file).")
                if z.getinfo(names[0]).file_size > ANY_ROM_LIMIT:
                    raise PlayError(too_big)
                with z.open(names[0]) as f:
                    data = f.read(ANY_ROM_LIMIT + 1)  # the declared size can lie
        else:
            with open(rom, "rb") as f:
                data = f.read(ANY_ROM_LIMIT + 1)
    except (OSError, zipfile.BadZipFile) as e:
        raise PlayError(f"Couldn't read that ROM: {e}") from e
    if len(data) > ANY_ROM_LIMIT:
        raise PlayError(too_big)
    if finished:
        name = check_finished(game, data, patch_file)
        if finished["made_from"] == "settings" and name != manifest["player_name"]:
            raise PlayError(f"That ROM was made for {name}, but you're {manifest['player_name']} in this game.")
        return data
    if manifest["base_checksums"] and hashlib.md5(data).hexdigest() not in manifest["base_checksums"]:
        if game in (built := parts()):
            labels = " and ".join(label for label, _, _ in built[game][1])
            raise PlayError(f"pallago builds {game} from your {labels} ROMs. Add the folders holding them to the Library.")
        raise PlayError(f"That ROM isn't the version {game} needs.")
    return data


_UNSET = object()


def use_rom_file(game: str, path: str):
    """Points the world's own rom_file setting at path; returns (group, previous value or _UNSET) so the caller can restore it."""
    import settings
    from worlds.AutoWorld import AutoWorldRegister
    return set_rom_file(getattr(settings.get_settings(), AutoWorldRegister.world_types[game].settings_key), path)


def base_file_name(game: str, ending: str) -> str:
    """The name for the temp base ROM: the world's default rom_file name (Zillion's patcher reads only a file with
    exactly that name), else base<ending>."""
    import settings
    from worlds.AutoWorld import AutoWorldRegister
    group = getattr(settings.get_settings(), AutoWorldRegister.world_types[game].settings_key)
    default = getattr(type(group), "rom_file", None)
    return plain_file_name(str(default) if default else None, ending)


def plain_file_name(name: str | None, ending: str) -> str:
    """name when it is a plain file name (no folder, not "." or ".."), else base<ending>."""
    if not name or name in (".", "..") or "/" in name or "\\" in name:
        return "base" + ending
    return name


def set_rom_file(group, path: str):
    """Points one settings group's rom_file at path; returns (group, previous value or _UNSET) for restore_rom_file."""
    previous = vars(group).get("rom_file", _UNSET)
    group.rom_file = path
    return group, previous


def restore_rom_file(group, previous) -> None:
    """Undoes use_rom_file: restores what host.yaml had, so a player's own rom_file survives too."""
    if previous is _UNSET:
        vars(group).pop("rom_file", None)
    else:
        vars(group)["rom_file"] = previous


def patch_oot(game: str, patch_file: str, rom_bytes: bytes, output: str) -> None:
    """Patches Ocarina of Time with Archipelago's own patch code. Archipelago registers no patch handler for its .apz5."""
    import n64_decompress
    from worlds.oot.N64Patch import apply_patch_file
    from worlds.oot.Rom import Rom
    try:
        data = n64_decompress.decompress(rom_bytes)
    except ValueError as e:
        raise PlayError(f"That ROM isn't the version {game} needs.") from e
    with zipfile.ZipFile(patch_file) as z:
        members = [n for n in z.namelist() if n.endswith(".zpf")]
    if not members:
        raise PlayError(f"This patch file doesn't hold a {game} patch.")
    # shortcut: the patched ROM stays decompressed (64 MiB); Archipelago recompresses with a native x86_64-only program. Upgrade if a core refuses it.
    with tempfile.TemporaryDirectory(prefix="pallago-oot-") as tmp:
        base = os.path.join(tmp, "base.z64")
        with open(base, "wb") as f:
            f.write(data)
        # force_use: read exactly this file, not Archipelago's cached ZOOTDEC.z64 (the size is already 64 MiB, so no decompression).
        rom = Rom(base, force_use=True)
        apply_patch_file(rom, patch_file, sub_file=members[0])
        os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
        try:
            rom.write_to_file(output + ".tmp")
            os.replace(output + ".tmp", output)
        finally:
            if os.path.exists(output + ".tmp"):
                os.remove(output + ".tmp")


PATCHERS = {"oot": patch_oot}


def patch(patch_file: str, rom: str, output: str) -> None:
    manifest = read_manifest(patch_file)
    rom_bytes = read_rom(manifest, rom, patch_file)
    use_user_dir()
    if patcher := rom_games().get(manifest["game"], {}).get("patch"):
        PATCHERS[patcher["handler"]](manifest["game"], patch_file, rom_bytes, output)
        return
    import worlds  # registers every world's patch handler
    from worlds.Files import AutoPatchRegister
    handler = AutoPatchRegister.get_handler(patch_file)
    if handler is None:
        raise PlayError(f"pallago can't patch {manifest['game']} games yet.")
    container = handler(patch_file)
    # bridge-consoles: worlds whose file says "base": "rom_file" (the NES ones: headerless ROM plus their own iNES
    # header) build their base themselves, from the world's own rom_file setting.
    if rom_games().get(manifest["game"], {}).get("base") == "rom_file":
        with tempfile.TemporaryDirectory(prefix="pallago-base-") as tmp:
            base = os.path.join(tmp, base_file_name(manifest["game"], manifest["result_file_ending"]))
            with open(base, "wb") as f:
                f.write(rom_bytes)
            group, previous = use_rom_file(manifest["game"], base)
            try:
                os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
                container.patch(output)
            finally:
                # The override must not outlive the temp file, or Archipelago's autosave can write a dead path into host.yaml.
                restore_rom_file(group, previous)
        return
    # Feed the player's ROM in directly instead of through host.yaml's rom_file setting.
    handler.source_data = rom_bytes
    os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
    container.patch(output)


def build_base(game: str, roms: list[str], output: str) -> None:
    """Builds the base ROM of a game with parts with the world's own get_base_rom_bytes(), from one ROM per part, and
    writes it to output only when its MD5 is the one the game's patches need."""
    built = parts()
    if game not in built or len(roms) != len(built[game][1]):
        raise PlayError(f"pallago doesn't build a base ROM for {game}.")
    module_name, game_parts = built[game]
    use_user_dir()
    import importlib
    import settings
    import worlds  # noqa: F401  registers every world's settings and patch handler
    from Utils import read_snes_rom
    from worlds.Files import AutoPatchRegister
    settings.no_gui = True  # a missing ROM must raise, never open Archipelago's file dialog
    module = importlib.import_module(module_name)
    for (label, _, constant), rom in zip(game_parts, roms):
        try:
            with open(rom, "rb") as f:
                data = bytes(read_snes_rom(f))
        except OSError as e:
            raise PlayError(f"Couldn't read your {label} ROM: {e}") from e
        if hashlib.md5(data).hexdigest() != getattr(module, constant):
            raise PlayError(f"That {label} ROM isn't the version {game} needs.")
    build = module.get_base_rom_bytes
    overrides = []
    try:
        for (_, key, _), rom in zip(game_parts, roms):
            overrides.append(set_rom_file(getattr(settings.get_settings(), key), rom))
        vars(build).pop("base_rom_bytes", None)  # the world caches its image on the function: never reuse another call's
        data = build()
    finally:
        vars(build).pop("base_rom_bytes", None)
        for group, previous in overrides:
            restore_rom_file(group, previous)
    if hashlib.md5(data).hexdigest() != AutoPatchRegister.patch_types[game].hash:
        raise PlayError(f"pallago couldn't build {game} from your ROMs: the result isn't the ROM its patches need.")
    os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
    temp = output + ".tmp"
    with open(temp, "wb") as f:
        f.write(data)
    os.replace(temp, output)


def site_files(game: str, paths: list[str]) -> dict:
    """Checks the ROM and the settings file the website gave the player for a settings-first game, and says which is which."""
    finished = rom_games().get(game, {}).get("finished_rom")
    if not finished or finished["made_from"] != "settings":
        raise PlayError(f"pallago doesn't take website files for {game}.")
    extension = finished["rom"]["extension"]
    site = site_name(game)
    roms = [p for p in paths if p.lower().endswith(extension.lower())]
    settings = [p for p in paths if p.lower().endswith((".yaml", ".yml"))]
    if len(paths) != 2 or len(roms) != 1 or len(settings) != 1:
        raise PlayError(f"Choose both files the website gave you: the game ({extension}) and your settings file (.yaml).")
    not_settings = f"That isn't a settings file from {site}."
    try:
        with open(settings[0], "rb") as f:
            raw = f.read(SETTINGS_LIMIT + 1)
        if len(raw) > SETTINGS_LIMIT:
            raise PlayError(not_settings)
        documents = [doc for doc in yaml.safe_load_all(raw.decode("utf-8")) if doc is not None]
    except (OSError, UnicodeDecodeError, yaml.YAMLError, RecursionError) as e:  # RecursionError: deeply nested YAML
        raise PlayError(not_settings) from e
    if not documents or not all(isinstance(doc, dict) for doc in documents):
        raise PlayError(not_settings)
    if len(documents) > 1:
        raise PlayError("That settings file holds more than one player. Choose the one the website gave you.")
    doc = documents[0]
    if doc.get("game") != game:
        raise PlayError(f"That settings file is for another game. Choose the one {site} gave you.")
    name = doc.get("name")
    if not isinstance(name, str) or not name or not isinstance(doc.get(game), dict):
        raise PlayError(not_settings)
    try:
        rom_name = check_file(game, roms[0])
    except OSError as e:
        raise PlayError(f"Couldn't read that ROM: {e}") from e
    if rom_name != name:
        raise PlayError("The ROM and the settings file come from different runs on the website. "
                        "Choose the two from the same run.")
    return {"name": name, "rom": os.path.abspath(roms[0]), "settings": os.path.abspath(settings[0])}


def client_args(address: str, environ: dict[str, str]) -> list[str]:
    """The BizHawk client's arguments. The room's password comes from the environment, so it never
    shows on a command line."""
    args = ["--nogui", "--connect", address]
    if password := environ.get("PALLAGO_ROOM_PASSWORD"):
        args += ["--password", password]
    return args


def client(address: str) -> None:
    sys.argv = [sys.argv[0], "--nogui"]  # Utils reads --nogui from argv when first imported
    use_user_dir()
    import worlds  # noqa: F401  every world's BizHawk handler registers on import
    from worlds._bizhawk.context import launch
    launch(*client_args(address, dict(os.environ)))


def gauntlet_address(player: str, address: str) -> str:
    """The room address with the slot name in front of the host, where CommonClient reads it from a connect URL."""
    name = urllib.parse.quote(player, safe="")
    scheme, sep, rest = address.partition("://")
    return f"{scheme}://{name}@{rest}" if sep else f"{name}@{address}"


def own_args(game: str, address: str, player: str, environ: dict[str, str]) -> list[str]:
    """The arguments for the game's client launch(). The room's password comes from the environment, as in client_args."""
    client = rom_games()[game]["client"]
    if client == "gauntlet":
        address = gauntlet_address(player, address)
    args = ["--nogui", "--connect", address]
    if client == "ladx":
        args.append("--no-magpie")  # Magpie listens on every interface; pallago keeps listeners on 127.0.0.1
    if password := environ.get("PALLAGO_ROOM_PASSWORD"):
        args += ["--password", password]
    return args


def sni_client_args(address: str, environ: dict[str, str]) -> list[str]:
    """The SNI client's arguments. The room's password comes from the environment, so it never
    shows on a command line."""
    args = ["--nogui", "--snes", SNI_ADDRESS, "--connect", address]
    if password := environ.get("PALLAGO_ROOM_PASSWORD"):
        args += ["--password", password]
    return args


class LinkMarker(logging.Handler):
    """Prints the link line once, on the first log record that starts with the client's marker."""

    def __init__(self, game: str, marker: str, stream) -> None:
        super().__init__()
        self.game, self.marker, self.stream = game, marker, stream
        self.sent = False

    def emit(self, record: logging.LogRecord) -> None:
        if not self.sent and record.getMessage().startswith(self.marker):
            self.sent = True
            print(f"Running handler for {self.game}", file=self.stream, flush=True)


def start_ladx(argv: list[str], rom: str) -> None:
    from worlds.ladx.LinksAwakeningClient import launch
    launch(*argv)


GAUNTLET_LINE = "pallago: the game is running in RetroArch"  # games/gauntlet-legends.json's ready_line


def mark_gauntlet_running(socket_class) -> None:
    # The client's own "Connected to Retroarch" also follows a CONTENTLESS reply, so mark the game being loaded instead.
    status = socket_class.status
    marked = False

    async def tapped(self):
        nonlocal marked
        reply = await status(self)
        if not marked and reply and ("GET_STATUS PLAYING" in reply or "GET_STATUS PAUSED" in reply):
            marked = True
            logging.getLogger("Client").info(GAUNTLET_LINE)
        return reply

    socket_class.status = tapped


def start_gauntlet(argv: list[str], rom: str) -> None:
    from worlds.gl.GauntletLegendsClient import RetroSocket, launch
    mark_gauntlet_running(RetroSocket)
    launch(*argv)


SHIM_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "bridge")


def serve_shim(shim, rom: str) -> None:
    try:
        asyncio.run(shim.serve(rom))
    except Exception as e:
        print(json.dumps({"error": f"pallago couldn't start the link to MegaMan Battle Network 3: {e}"}), flush=True)
        os._exit(1)  # the app sees the client stop, and the shim dies with it


def start_mmbn3(argv: list[str], rom: str) -> None:
    # Mirrors MMBN3Client.py's __main__, minus its base-ROM check and patching, which pallago already did.
    sys.path.insert(0, SHIM_DIR)
    import ra_mmbn3_shim
    threading.Thread(target=serve_shim, args=(ra_mmbn3_shim, rom), daemon=True).start()
    import Utils
    Utils.init_logging("MMBN3Client")
    from CommonClient import get_base_parser, server_loop
    from MMBN3Client import MMBN3Context, gba_sync_task

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = MMBN3Context(args.connect, args.password)
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="Server Loop")
        ctx.run_cli()
        ctx.gba_sync_task = asyncio.create_task(gba_sync_task(ctx), name="GBA Sync")
        await ctx.exit_event.wait()
        ctx.server_address = None
        await ctx.shutdown()
        if ctx.gba_sync_task:
            await ctx.gba_sync_task

    asyncio.run(main())


RETROARCH_COMMANDS = ("127.0.0.1", 55355)  # pallago's RetroArch command port, NETWORK_CONFIG in play_supervisor.rs


def wait_for_retroarch(address: tuple[str, int]) -> None:
    """Returns once RetroArch answers on its command port. A plain socket on purpose: the Windows bug the Zillion
    client waits out (python/cpython#91227) breaks asyncio's UDP transport, not this."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(1)
        while True:
            try:
                s.sendto(b"VERSION", address)
                s.recvfrom(64)
                return
            except OSError:  # nothing listening yet (Windows reports that as a reset) or no answer in time
                time.sleep(0.5)


def send_sms(ctx, loop, address: tuple[str, int]) -> None:
    """Types the Zillion client's /sms command for the player, once RetroArch answers."""
    wait_for_retroarch(address)
    loop.call_soon_threadsafe(ctx.command_processor(ctx), "/sms")


def start_zillion(argv: list[str], rom: str) -> None:
    # Mirrors worlds/zillion/client.py's main(), minus its patching (pallago already patched) and its print of the
    # arguments, which hold the room's password.
    import colorama
    import Utils
    Utils.init_logging("ZillionClient")
    from CommonClient import get_base_parser, server_loop
    from worlds.zillion.client import ZillionContext, zillion_sync_task

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = ZillionContext(args.connect, args.password)
        # The client waits for /sms only on Windows; every OS waits here, and pallago sends it once RetroArch answers.
        ctx.look_for_retroarch.clear()
        threading.Thread(target=send_sms, args=(ctx, asyncio.get_running_loop(), RETROARCH_COMMANDS),
                         daemon=True).start()
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="ServerLoop")
        ctx.run_cli()
        sync_task = asyncio.create_task(zillion_sync_task(ctx))
        await ctx.exit_event.wait()
        ctx.server_address = None
        await sync_task
        await ctx.shutdown()

    colorama.just_fix_windows_console()
    asyncio.run(main())


def serve_lua_host(host, game: str, connector: str, lua_dir: str, rom: str, listening) -> None:
    try:
        host.serve(connector, lua_dir, rom, listening=listening)
    except host.HostError as e:
        print(json.dumps({"error": str(e)}), flush=True)
        os._exit(1)  # the app sees the client stop, and the host dies with it
    except Exception as e:
        print(json.dumps({"error": f"pallago couldn't start the link to {game}: {e}"}), flush=True)
        os._exit(1)


def start_lua_host(game: str, connector: str, rom: str) -> None:
    """Runs the game's Archipelago Lua script in pallago's Lua host, against RetroArch, beside the game's own client."""
    sys.path.insert(0, SHIM_DIR)
    import ra_lua_host
    import Utils  # after use_user_dir(), so its paths are the app's
    lua_dir = os.path.join(os.path.dirname(os.path.abspath(Utils.__file__)), "data", "lua")
    listening = threading.Event()
    threading.Thread(target=serve_lua_host, args=(ra_lua_host, game, connector, lua_dir, rom, listening),
                     daemon=True).start()
    listening.wait()  # the client starts after this: its first refused connect would stop it for good


def run_client(argv: list[str], log_name: str, module: str, context: str, sync: str) -> None:
    # Mirrors the __main__ block of Archipelago's client module, minus its GUI and its patch and launch steps.
    import importlib
    import Utils
    Utils.init_logging(log_name)
    from CommonClient import get_base_parser, server_loop
    client = importlib.import_module(module)

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = getattr(client, context)(args.connect, args.password)
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="Server Loop")
        ctx.run_cli()
        sync_task = f"{sync}_sync_task"  # the client's own attribute name, as its __main__ block sets it
        setattr(ctx, sync_task, asyncio.create_task(getattr(client, sync_task)(ctx), name="Sync"))
        await ctx.exit_event.wait()
        ctx.server_address = None
        await ctx.shutdown()
        if task := getattr(ctx, sync_task):
            await task

    asyncio.run(main())


def start_oot(argv: list[str], rom: str) -> None:
    run_client(argv, "OoTClient", "OoTClient", "OoTContext", "n64")


def start_tloz(argv: list[str], rom: str) -> None:
    import Zelda1Client
    from settings import get_settings
    Zelda1Client.DISPLAY_MSGS = get_settings()["tloz_options"]["display_msgs"]  # set in Zelda1Client's __main__ block
    run_client(argv, "ZeldaClient", "Zelda1Client", "ZeldaContext", "nes")


# own-clients: how to start each game's own client, by the "client" id in its games/ file.
OWN_CLIENTS = {
    "ladx": start_ladx,
    "gauntlet": start_gauntlet,
    "mmbn3": start_mmbn3,
    "zillion": start_zillion,
    "oot": start_oot,
    "tloz": start_tloz,
}


def own(game: str, address: str, player: str, rom: str) -> None:
    spec = rom_games().get(game, {})
    if spec.get("link") != "own":
        raise PlayError(f"pallago can't start {game} yet.")
    if spec.get("needs_sni"):  # evermore: a native client the app starts itself, beside SNI
        raise PlayError(f"{game}'s client is started by the app, not by play.py.")
    marker, start = spec["ready_line"], OWN_CLIENTS[spec["client"]]
    sys.argv = [sys.argv[0], "--nogui"]  # Utils reads --nogui from argv when first imported
    use_user_dir()
    # Archipelago's clients log to the "Client" logger. Utils.init_logging clears only the root handlers, so this one survives.
    client_log = logging.getLogger("Client")
    client_log.setLevel(logging.INFO)  # some clients never call init_logging, which would leave the root at WARNING
    client_log.addHandler(LinkMarker(game, marker, sys.stdout))
    if connector := spec.get("connector"):
        start_lua_host(game, connector, rom)
    start(own_args(game, address, player, dict(os.environ)), rom)


def announce_handlers() -> None:
    """Prints the line the supervisor waits for (the BizHawk client logs the same one) each time a game is recognised."""
    from worlds.AutoSNIClient import AutoSNIClientRegister
    original = AutoSNIClientRegister.get_handler

    async def get_handler(ctx):
        handler = await original(ctx)
        if handler is not None:
            print(f"Running handler for {getattr(handler, 'game', 'the game')}", flush=True)
        return handler

    AutoSNIClientRegister.get_handler = staticmethod(get_handler)


def sni_client(address: str) -> None:
    sys.argv = [sys.argv[0], *sni_client_args(address, dict(os.environ))]  # Utils reads --nogui from argv when first imported
    use_user_dir()
    import worlds  # noqa: F401  every world's SNI handler registers on import
    announce_handlers()
    import asyncio
    import colorama
    import SNIClient
    # The same steps as SNIClient's own __main__ block.
    import Utils
    Utils.init_logging("SNIClient", exception_logger="Client")
    colorama.just_fix_windows_console()
    asyncio.run(SNIClient.main())
    colorama.deinit()


def main(argv: list[str]) -> int:
    try:
        match argv:
            case ["info", patch_file]:
                print(json.dumps(read_manifest(patch_file)))
            case ["rom", patch_file, rom]:
                read_rom(read_manifest(patch_file), rom, patch_file)
                print(json.dumps({"ok": True}))
            case ["patch", patch_file, rom, output]:
                patch(patch_file, rom, output)
                print(json.dumps({"ok": True}))
            case ["site-files", game, *paths]:
                print(json.dumps(site_files(game, paths)))
            case ["client", address]:
                client(address)
            case ["own", game, address, player, rom]:
                own(game, address, player, rom)
            case ["sni-client", address]:
                sni_client(address)
            case ["base", game, *rest] if len(rest) >= 2:
                build_base(game, rest[:-1], rest[-1])
                print(json.dumps({"ok": True}))
            case _:
                raise PlayError("usage: play.py info|rom|patch|site-files|client|own|sni-client|base ...")
    except PlayError as e:
        print(json.dumps({"error": str(e)}), flush=True)
        return 1
    except Exception as e:  # anything else is a bug or a broken install; still answer in one line
        print(f"{type(e).__name__}: {e}", file=sys.stderr)
        print(json.dumps({"error": f"Something went wrong: {e}"}), flush=True)
        return 1
    return 0


if __name__ == "__main__":
    # Windows would write \r\n and use the ANSI code page; the wire is UTF-8 with \n.
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    sys.exit(main(sys.argv[1:]))
