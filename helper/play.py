"""One-shot and long-running jobs for the Play flow, run by the app with the bundled Python.

CLI, one subcommand per call:

  play.py info <patch>                  prints one JSON line, the patch file's manifest:
                                        {"game", "player_name", "server", "base_checksum", "base_checksums", "result_file_ending"}
  play.py rom <patch> <rom>             checks the ROM is the one the patch needs; prints {"ok": true}
  play.py patch <patch> <rom> <output>  writes the patched game to <output> with Archipelago's own patch code;
                                        prints {"ok": true}

A <rom> is the game file itself or a .zip holding exactly one game file.
  play.py client <address>              runs Archipelago's BizHawk Client headless against the room at <address>,
                                        talking to the game through the RetroArch bridge; runs until stopped

Every failure prints {"error": "<plain words>"} as the last line of stdout and exits 1.
"""

import hashlib
import json
import os
import sys
import tempfile
import zipfile


class PlayError(Exception):
    """A failure the player can act on; its message is shown as is."""


def read_manifest(patch: str) -> dict:
    try:
        with zipfile.ZipFile(patch) as z:
            manifest = json.loads(z.read("archipelago.json"))
    except (OSError, KeyError, zipfile.BadZipFile, ValueError) as e:
        raise PlayError("This isn't an Archipelago patch file, or it is damaged.") from e
    if not isinstance(manifest, dict):
        raise PlayError("This isn't an Archipelago patch file, or it is damaged.")
    if not manifest.get("game") or not manifest.get("player_name"):
        raise PlayError("This patch file doesn't say which game or player it is for.")
    # base_checksum is a string, or a list when the patch accepts several base ROMs (e.g. cartridge and Advance Collection).
    raw = manifest.get("base_checksum") or ""
    checksums = [raw] if isinstance(raw, str) else [c for c in raw if isinstance(c, str)]
    checksums = [c.lower() for c in checksums if c]
    return {
        "game": manifest["game"],
        "player_name": manifest["player_name"],
        "server": manifest.get("server") or "",
        "base_checksum": checksums[0] if checksums else "",
        "base_checksums": checksums,
        "result_file_ending": manifest.get("result_file_ending") or "",
    }


def use_user_dir() -> None:
    # Archipelago caches these paths on first use, so set them before anything else reads them.
    if user_dir := os.environ.get("PALLAGO_AP_USER_DIR"):
        os.makedirs(user_dir, exist_ok=True)
        import Utils
        Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir


def read_rom(manifest: dict, rom: str) -> bytes:
    """The ROM's bytes, from the file or from the one game file inside a zip, checked against the patch."""
    game = manifest["game"]
    try:
        if zipfile.is_zipfile(rom):
            with zipfile.ZipFile(rom) as z:
                ending = manifest["result_file_ending"].lower()
                names = [n for n in z.namelist() if not n.startswith("__MACOSX/") and n.lower().endswith(ending)]
                if len(names) != 1:
                    raise PlayError(f"That zip should hold exactly one {game} ROM ({ending} file).")
                data = z.read(names[0])
        else:
            with open(rom, "rb") as f:
                data = f.read()
    except (OSError, zipfile.BadZipFile) as e:
        raise PlayError(f"Couldn't read that ROM: {e}") from e
    if manifest["base_checksums"] and hashlib.md5(data).hexdigest() not in manifest["base_checksums"]:
        raise PlayError(f"That ROM isn't the version {game} needs.")
    return data


_UNSET = object()


def use_rom_file(game: str, path: str):
    """Points the world's own rom_file setting at path; returns (group, previous value or _UNSET) so the caller can restore it."""
    import settings
    from worlds.AutoWorld import AutoWorldRegister
    group = getattr(settings.get_settings(), AutoWorldRegister.world_types[game].settings_key)
    previous = vars(group).get("rom_file", _UNSET)
    group.rom_file = path
    return group, previous


def patch(patch_file: str, rom: str, output: str) -> None:
    manifest = read_manifest(patch_file)
    rom_bytes = read_rom(manifest, rom)
    use_user_dir()
    import worlds  # registers every world's patch handler
    from worlds.Files import AutoPatchRegister
    handler = AutoPatchRegister.get_handler(patch_file)
    if handler is None:
        raise PlayError(f"pallago can't patch {manifest['game']} games yet.")
    container = handler(patch_file)
    # bridge-consoles: NES worlds build their base themselves (headerless ROM plus their own iNES header).
    # shortcut: only .nes builds its base through the world's own rom_file setting, move every game to it when a second console needs it
    if manifest["result_file_ending"].lower() == ".nes":
        with tempfile.TemporaryDirectory(prefix="pallago-base-") as tmp:
            base = os.path.join(tmp, "base" + manifest["result_file_ending"])
            with open(base, "wb") as f:
                f.write(rom_bytes)
            group, previous = use_rom_file(manifest["game"], base)
            try:
                os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
                container.patch(output)
            finally:
                # The override must not outlive the temp file, or Archipelago's autosave can write a dead path into host.yaml.
                # Restore what host.yaml had, so a player's own rom_file survives too.
                if previous is _UNSET:
                    vars(group).pop("rom_file", None)
                else:
                    vars(group)["rom_file"] = previous
        return
    # Feed the player's ROM in directly instead of through host.yaml's rom_file setting.
    handler.source_data = rom_bytes
    os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
    container.patch(output)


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


def main(argv: list[str]) -> int:
    try:
        match argv:
            case ["info", patch_file]:
                print(json.dumps(read_manifest(patch_file)))
            case ["rom", patch_file, rom]:
                read_rom(read_manifest(patch_file), rom)
                print(json.dumps({"ok": True}))
            case ["patch", patch_file, rom, output]:
                patch(patch_file, rom, output)
                print(json.dumps({"ok": True}))
            case ["client", address]:
                client(address)
            case _:
                raise PlayError("usage: play.py info|rom|patch|client ...")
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
