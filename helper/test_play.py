import ast
import asyncio
import contextlib
import copy
import glob
import inspect
import hashlib
import io
import json
import logging
import os
import re
import subprocess
import sys
import tempfile
import types
import unittest
import zipfile
from unittest import mock

import play
import hooks
import hooks.gauntlet
import hooks.mmbn3
import hooks.oot
import hooks.tloz
import hooks.zillion

HELPER = os.path.dirname(os.path.abspath(__file__))
ARCHIPELAGO = os.path.join(HELPER, ".dev", "Archipelago")  # made by `mise run setup`
SNI_RS = os.path.join(HELPER, "..", "desktop", "crates", "pallago-core", "src", "sni.rs")

# The manifest of a real .apemerald from a locally generated seed; payload files left out.
MANIFEST = {
    "compatible_version": 6, "version": 7, "server": "", "player": 1, "player_name": "Bridge",
    "game": "Pokemon Emerald", "patch_file_ending": ".apemerald",
    "procedure": [["apply_bsdiff4", ["base_patch.bsdiff4"]], ["apply_tokens", ["token_data.bin"]]],
    "base_checksum": "605b89b67018abcea91e693a4dd25be3", "result_file_ending": ".gba",
}


class PlayTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def patch_file(self, manifest=MANIFEST, name="AP_1_P1_Bridge.apemerald") -> str:
        path = os.path.join(self.tmp.name, name)
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("archipelago.json", json.dumps(manifest))
        return path

    def run_main(self, *args) -> tuple[int, dict]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = play.main(list(args))
        return code, json.loads(out.getvalue().splitlines()[-1])

    def test_info_reads_the_manifest(self):
        code, info = self.run_main("info", self.patch_file())
        self.assertEqual(code, 0)
        self.assertEqual(info, {"game": "Pokemon Emerald", "player_name": "Bridge", "server": "",
                                "base_checksum": "605b89b67018abcea91e693a4dd25be3",
                                "base_checksums": ["605b89b67018abcea91e693a4dd25be3"], "result_file_ending": ".gba"})

    def test_info_lists_every_accepted_base_checksum(self):
        first, second = "50a1089600603a94e15ecf287f8d5a1f", "87a1bd6577b6702f97a60fc55772ad74"
        _, info = self.run_main("info", self.patch_file({**MANIFEST, "base_checksum": [first, second]}))
        self.assertEqual(info["base_checksum"], first)
        self.assertEqual(info["base_checksums"], [first, second])

    def test_plain_string_checksum_is_the_only_one(self):
        _, info = self.run_main("info", self.patch_file())
        self.assertEqual(info["base_checksums"], ["605b89b67018abcea91e693a4dd25be3"])

    def test_info_fills_what_the_manifest_lacks_from_the_registered_handler(self):
        # An auto patch (Zillion's .apzl) writes only the game, the player, the server and versions.
        bare = {"compatible_version": 5, "version": 7, "server": "", "player": 1, "player_name": "Bridge", "game": "Zillion",
                "patch_file_ending": ".apzl"}

        class Handler:
            hash = "D4BF9E7BCF9A48DA53785D2AE7BC4270"
            result_file_ending = ".sms"

        with mock.patch("play.registered_handler", return_value=Handler) as registered:
            code, info = self.run_main("info", self.patch_file(bare, "AP_1_P1_Bridge.apzl"))
        self.assertEqual(code, 0)
        registered.assert_called_once()
        self.assertEqual(info, {"game": "Zillion", "player_name": "Bridge", "server": "",
                                "base_checksum": "d4bf9e7bcf9a48da53785d2ae7bc4270",
                                "base_checksums": ["d4bf9e7bcf9a48da53785d2ae7bc4270"], "result_file_ending": ".sms"})

    def test_info_keeps_the_manifests_own_checksum_and_ending(self):
        class Handler:
            hash = ["ffffffffffffffffffffffffffffffff"]
            result_file_ending = ".bin"

        with mock.patch("play.registered_handler", return_value=Handler) as registered:
            _, info = self.run_main("info", self.patch_file())
        registered.assert_not_called()
        self.assertEqual(info["base_checksums"], ["605b89b67018abcea91e693a4dd25be3"])
        self.assertEqual(info["result_file_ending"], ".gba")

    def test_info_leaves_them_empty_when_the_handler_has_neither(self):
        bare = {k: v for k, v in MANIFEST.items() if k not in ("base_checksum", "result_file_ending")}
        with mock.patch("play.registered_handler", return_value=None):
            _, info = self.run_main("info", self.patch_file(bare))
        self.assertEqual((info["base_checksum"], info["base_checksums"], info["result_file_ending"]), ("", [], ""))

    def test_info_keeps_the_room_address(self):
        _, info = self.run_main("info", self.patch_file({**MANIFEST, "server": "archipelago.gg:38281"}))
        self.assertEqual(info["server"], "archipelago.gg:38281")

    def test_info_over_the_wire_is_utf8_with_lf(self):
        path = self.patch_file({**MANIFEST, "player_name": "Zoë"})
        run = subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.abspath(play.__file__)), "play.py"),
                              "info", path], capture_output=True, timeout=120)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertTrue(run.stdout.endswith(b"\n"))
        self.assertNotIn(b"\r\n", run.stdout)
        self.assertEqual(json.loads(run.stdout.decode("utf-8"))["player_name"], "Zoë")

    def test_not_a_patch_file(self):
        path = os.path.join(self.tmp.name, "notes.apemerald")
        with open(path, "w") as f:
            f.write("hello")
        code, out = self.run_main("info", path)
        self.assertEqual(code, 1)
        self.assertIn("isn't an Archipelago patch file", out["error"])

    def test_manifest_that_is_not_an_object(self):
        code, out = self.run_main("info", self.patch_file(["not", "a", "manifest"]))
        self.assertEqual(code, 1)
        self.assertIn("isn't an Archipelago patch file", out["error"])

    def test_manifest_without_player(self):
        code, out = self.run_main("info", self.patch_file({"game": "Pokemon Emerald"}))
        self.assertEqual(code, 1)
        self.assertIn("which game or player", out["error"])

    def test_patch_refuses_the_wrong_rom(self):
        rom = os.path.join(self.tmp.name, "rom.gba")
        with open(rom, "wb") as f:
            f.write(b"not emerald")
        output = os.path.join(self.tmp.name, "out", "game.gba")
        code, out = self.run_main("patch", self.patch_file(), rom, output)
        self.assertEqual(code, 1)
        self.assertEqual(out["error"], "That ROM isn't the version Pokemon Emerald needs.")
        self.assertFalse(os.path.exists(output))

    def rom_manifest(self, data: bytes) -> str:
        return self.patch_file({**MANIFEST, "base_checksum": hashlib.md5(data).hexdigest()})

    def test_rom_accepts_the_right_file(self):
        rom = os.path.join(self.tmp.name, "rom.gba")
        with open(rom, "wb") as f:
            f.write(b"emerald")
        self.assertEqual(self.run_main("rom", self.rom_manifest(b"emerald"), rom), (0, {"ok": True}))

    def test_rom_accepts_any_listed_checksum(self):
        rom = os.path.join(self.tmp.name, "rom.gba")
        with open(rom, "wb") as f:
            f.write(b"collection")
        manifest = {**MANIFEST, "base_checksum": ["0" * 32, hashlib.md5(b"collection").hexdigest()]}
        self.assertEqual(self.run_main("rom", self.patch_file(manifest), rom), (0, {"ok": True}))

    def test_rom_refuses_a_checksum_not_in_the_list(self):
        rom = os.path.join(self.tmp.name, "rom.gba")
        with open(rom, "wb") as f:
            f.write(b"neither")
        manifest = {**MANIFEST, "base_checksum": ["0" * 32, "1" * 32]}
        code, out = self.run_main("rom", self.patch_file(manifest), rom)
        self.assertEqual(code, 1)
        self.assertEqual(out["error"], "That ROM isn't the version Pokemon Emerald needs.")

    def test_yoshis_island_wants_the_1_0_rom_and_refuses_rev_1(self):
        # Archipelago's world accepts only the 1.0 hash; the owner's Rev 1 has another. md5 is faked
        # because a synthetic file can't have a real ROM's hash.
        rev_1, v1_0 = "ce1e3e33b6e39d37b43d7de599f9e785", "cb472164c5a71ccd3739963390ec6a50"
        manifest = {**MANIFEST, "game": "Yoshi's Island", "base_checksum": v1_0, "result_file_ending": ".sfc"}
        rom = os.path.join(self.tmp.name, "yi.sfc")
        with open(rom, "wb") as f:
            f.write(b"synthetic")

        def md5_as(digest):
            return mock.patch.object(play.hashlib, "md5", return_value=mock.Mock(hexdigest=lambda: digest))

        with md5_as(rev_1):
            code, out = self.run_main("rom", self.patch_file(manifest), rom)
        self.assertEqual((code, out["error"]), (1, "That ROM isn't the version Yoshi's Island needs."))
        with md5_as(v1_0):
            self.assertEqual(self.run_main("rom", self.patch_file(manifest), rom), (0, {"ok": True}))

    def test_a_single_rom_for_smz3_names_the_two_it_is_built_from(self):
        rom = os.path.join(self.tmp.name, "sm.sfc")
        with open(rom, "wb") as f:
            f.write(b"sm")
        manifest = {**MANIFEST, "game": "SMZ3", "base_checksum": "3a177ba9879e3dd04fb623a219d175b2",
                    "result_file_ending": ".sfc"}
        code, reply = self.run_main("rom", self.patch_file(manifest, "AP_1_P1_Bridge.apsmz3"), rom)
        self.assertEqual(code, 1)
        self.assertEqual(reply["error"], "pallago builds SMZ3 from your Super Metroid (Japan, USA) and A Link to the "
                                         "Past (Japan 1.0) ROMs. Add the folders holding them to the Library.")

    def test_rom_inside_a_zip(self):
        rom = os.path.join(self.tmp.name, "Emerald.zip")
        with zipfile.ZipFile(rom, "w") as z:
            z.writestr("Pokemon Emerald.GBA", b"emerald")
            z.writestr("__MACOSX/._Pokemon Emerald.GBA", b"resource fork")
            z.writestr("readme.txt", b"hi")
        self.assertEqual(self.run_main("rom", self.rom_manifest(b"emerald"), rom), (0, {"ok": True}))

    def test_zip_with_two_roms(self):
        rom = os.path.join(self.tmp.name, "Two.zip")
        with zipfile.ZipFile(rom, "w") as z:
            z.writestr("a.gba", b"emerald")
            z.writestr("b.gba", b"ruby")
        code, out = self.run_main("rom", self.rom_manifest(b"emerald"), rom)
        self.assertEqual(code, 1)
        self.assertIn("exactly one", out["error"])

    def test_client_takes_the_password_from_the_environment(self):
        address = "archipelago.gg:38281"
        self.assertEqual(play.client_args(address, {}), ["--nogui", "--connect", address])
        self.assertEqual(play.client_args(address, {"PALLAGO_ROOM_PASSWORD": ""}), ["--nogui", "--connect", address])
        self.assertEqual(
            play.client_args(address, {"PALLAGO_ROOM_PASSWORD": "hunter2"}),
            ["--nogui", "--connect", address, "--password", "hunter2"],
        )

    def test_sni_client_takes_the_password_from_the_environment(self):
        address = "archipelago.gg:38281"
        self.assertEqual(play.sni_client_args(address, {}),
                         ["--nogui", "--snes", "ws://127.0.0.1:23074", "--connect", address])
        self.assertEqual(play.sni_client_args(address, {"PALLAGO_ROOM_PASSWORD": ""}),
                         ["--nogui", "--snes", "ws://127.0.0.1:23074", "--connect", address])
        self.assertEqual(
            play.sni_client_args(address, {"PALLAGO_ROOM_PASSWORD": "hunter2"}),
            ["--nogui", "--snes", "ws://127.0.0.1:23074", "--connect", address, "--password", "hunter2"],
        )

    def test_bad_usage(self):
        code, out = self.run_main("frobnicate")
        self.assertEqual(code, 1)
        self.assertIn("usage", out["error"])


class SniHandlersTest(unittest.TestCase):
    def setUp(self):
        from worlds.AutoSNIClient import AutoSNIClientRegister
        self.register = AutoSNIClientRegister
        # Restore the registry's own staticmethod, not the function behind it.
        self.addCleanup(setattr, AutoSNIClientRegister, "get_handler", AutoSNIClientRegister.__dict__["get_handler"])

    def run_get_handler(self, found) -> str:
        async def stub(ctx):
            return found
        self.register.get_handler = staticmethod(stub)
        play.announce_handlers()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result = asyncio.run(self.register.get_handler(None))
        self.assertIs(result, found)
        return out.getvalue()

    def test_announces_the_game_when_a_handler_is_found(self):
        handler = type("Handler", (), {"game": "Super Metroid"})()
        self.assertEqual(self.run_get_handler(handler), "Running handler for Super Metroid\n")

    def test_says_nothing_when_no_handler_is_found(self):
        self.assertEqual(self.run_get_handler(None), "")

    def test_the_pinned_archipelago_has_what_sni_client_relies_on(self):
        import SNIClient
        from worlds.AutoSNIClient import AutoSNIClientRegister
        self.assertTrue(inspect.iscoroutinefunction(SNIClient.main))
        self.assertTrue(callable(AutoSNIClientRegister.get_handler))


class SniGamesTableTest(unittest.TestCase):
    """The games/ files with "link": "sni" must match the SNES games the pinned Archipelago has an SNI client for."""

    LEFT_OUT = {}

    def sni_row_games(self) -> set[str]:
        return {name for name, game in play.rom_games().items() if game["link"] == "sni"}

    def archipelago_sni_games(self) -> set[str]:
        games = set()
        for path in glob.glob(os.path.join(ARCHIPELAGO, "worlds", "*", "**", "*.py"), recursive=True):
            world = os.path.relpath(path, os.path.join(ARCHIPELAGO, "worlds")).split(os.sep)[0]
            if world.startswith("_"):  # _bizhawk is the shared client, not a game
                continue
            with open(path, encoding="utf-8") as f:
                text = f.read()
            client = re.search(r"^class \w+\(SNIClient\):", text, re.M)
            if not client:
                continue
            # `game = "..."` or `game: str = "..."`, after the class line.
            game = re.search(r'^\s*game\s*(?::\s*str\s*)?=\s*"([^"]+)"', text[client.end():], re.M)
            if game:
                games.add(game.group(1))
        return games

    def test_sni_games_match_archipelago(self):
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        table = self.sni_row_games()
        overlap = sorted(table & set(self.LEFT_OUT))
        self.assertFalse(overlap, f"These games are both in games/ and in LEFT_OUT: {overlap}.")
        expected = table | set(self.LEFT_OUT)
        archipelago = self.archipelago_sni_games()
        missing = sorted(archipelago - expected)
        extra = sorted(expected - archipelago)
        self.assertFalse(
            missing or extra,
            f"The SNES games don't match the pinned Archipelago's SNI clients. Not in games/ or LEFT_OUT: "
            f"{missing or 'none'}. In games/ or LEFT_OUT but not in Archipelago: {extra or 'none'}. "
            f"Add or remove files in games/ (with \"link\": \"sni\"), "
            f"or LEFT_OUT in helper/test_play.py with the reason.",
        )


class SniVersionTest(unittest.TestCase):
    def test_sni_pin_matches_archipelago(self):
        with open(os.path.join(ARCHIPELAGO, "setup.py"), encoding="utf-8") as f:
            archipelago = re.search(r'^SNI_VERSION = "([^"]+)"', f.read(), re.M)
        self.assertIsNotNone(archipelago, "couldn't find SNI_VERSION in the pinned Archipelago's setup.py")
        with open(SNI_RS, encoding="utf-8") as f:
            pallago = re.search(r'pub const VERSION: &str = "([^"]+)";', f.read())
        self.assertIsNotNone(pallago, "couldn't find VERSION in desktop/crates/pallago-core/src/sni.rs")
        self.assertEqual(
            pallago.group(1), archipelago.group(1),
            f"The pinned Archipelago bundles SNI {archipelago.group(1)} but pallago pins {pallago.group(1)} "
            f"(VERSION in sni.rs). A pin bump changed Archipelago's SNI, so decide whether pallago moves too.",
        )


class GamesTableTest(unittest.TestCase):
    """pallago's startable ROM games (games/*.json) must include every GBA game Archipelago has."""

    def table_rows(self) -> list[tuple[str, str]]:
        return [(game["game"], game["console"]) for game in play.rom_games().values()]

    def archipelago_gba_games(self) -> set[str]:
        games = set()
        for path in glob.glob(os.path.join(ARCHIPELAGO, "worlds", "*", "*.py")):
            if os.path.basename(os.path.dirname(path)).startswith("_"):  # _bizhawk is the shared client, not a game
                continue
            with open(path, encoding="utf-8") as f:
                text = f.read()
            if not re.search(r"^class \w+\(BizHawkClient\):", text, re.M):
                continue
            if not re.search(r'^\s*system = "GBA"\s*$', text, re.M):
                continue
            game = re.search(r'^\s*game = "([^"]+)"', text, re.M)
            if game:
                games.add(game.group(1))
        return games

    def test_gba_games_match_archipelago(self):
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        rows = self.table_rows()
        self.assertIn(("Pokemon Red and Blue", "Game Boy"), rows)
        table = {game for game, console in rows if console == "Game Boy Advance"} - own_games()  # own clients: see OwnClientsTest
        archipelago = self.archipelago_gba_games()
        missing = sorted(archipelago - table)
        extra = sorted(table - archipelago)
        self.assertFalse(
            missing or extra,
            f"games/ doesn't match the Game Boy "
            f"Advance games in the pinned Archipelago. Missing from games/: {missing or 'none'}. "
            f"In games/ but not in Archipelago: {extra or 'none'}. "
            f"Add or remove those game files, with console \"Game Boy Advance\".",
        )


# bridge-consoles: NES and N64 games are checked the same way as GBA, with exclusions named below.
class BridgeConsolesTableTest(unittest.TestCase):
    """games/ must hold every NES and N64 BizHawk game in the pinned Archipelago, except the ones named here with a reason."""

    CONSOLES = {"NES": "NES", "N64": "Nintendo 64"}  # BizHawk system -> console in a games/ file
    NOT_STARTABLE = {}

    def table_rows(self) -> list[tuple[str, str]]:
        return [(game["game"], game["console"]) for game in play.rom_games().values()]

    def archipelago_games_by_console(self) -> dict[str, set[str]]:
        games: dict[str, set[str]] = {console: set() for console in self.CONSOLES.values()}
        for path in glob.glob(os.path.join(ARCHIPELAGO, "worlds", "*", "*.py")):
            if os.path.basename(os.path.dirname(path)).startswith("_"):  # _bizhawk is the shared client, not a game
                continue
            with open(path, encoding="utf-8") as f:
                text = f.read()
            if not re.search(r"^class \w+\(BizHawkClient\):", text, re.M):
                continue
            system = re.search(r'^\s*system = "(\w+)"\s*$', text, re.M)
            game = re.search(r'^\s*game = "([^"]+)"', text, re.M)
            if system and game and system.group(1) in self.CONSOLES:
                games[self.CONSOLES[system.group(1)]].add(game.group(1))
        return games

    def test_nes_and_n64_games_match_archipelago(self):
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        rows = self.table_rows()
        for console, archipelago in self.archipelago_games_by_console().items():
            expected = archipelago - set(self.NOT_STARTABLE)
            table = {game for game, c in rows if c == console} - own_games()  # own-clients: see OwnClientsTest
            missing = sorted(expected - table)
            extra = sorted(table - expected)
            self.assertFalse(
                missing or extra,
                f"games/ doesn't match the {console} "
                f"games in the pinned Archipelago. Missing from games/: {missing or 'none'}. "
                f"In games/ but not in Archipelago: {extra or 'none'}. "
                f"Add or remove those game files, with console \"{console}\".",
            )

    def test_exclusions_are_still_bridge_games(self):
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        all_games = set().union(*self.archipelago_games_by_console().values())
        stale = sorted(game for game in self.NOT_STARTABLE if game not in all_games)
        self.assertFalse(stale, f"NOT_STARTABLE names games that are no longer NES or N64 BizHawk games in Archipelago: {stale}.")


# bridge-consoles: NES patches build their base through the world's own rom_file setting, in a subprocess so
# Archipelago's settings cache and its atexit autosave stay out of this process.
class NesBaseTest(unittest.TestCase):
    # Patches a .nes patch with a fake handler that writes the base ROM's path on a second line.
    PATCH_SCRIPT = """
import sys
import play
play.use_user_dir()
import worlds.Files as files
class Fake:
    def __init__(self, patch_file):
        pass
    def patch(self, output):
        import worlds.mm2.rom as rom
        path = rom.get_base_rom_path()
        with open(path, "rb") as f:
            data = f.read()
        with open(output, "wb") as f:
            f.write(data + b"\\n" + path.encode())
files.AutoPatchRegister.get_handler = lambda patch_file: Fake
play.read_manifest = lambda patch_file: {"game": "Mega Man 2", "result_file_ending": ".nes", "base_checksums": []}
play.read_rom = lambda manifest, rom, patch_file=None: b"ROMBYTES"
play.patch("x.apmm2", "rom", sys.argv[1])
print(hasattr(Fake, "source_data"))
"""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.user_dir = os.path.join(self.tmp.name, "user")
        self.cwd = os.path.join(self.tmp.name, "cwd")
        os.makedirs(self.user_dir)
        os.makedirs(self.cwd)

    def run_python(self, script: str, *args: str) -> subprocess.CompletedProcess:
        env = {**os.environ, "PALLAGO_AP_USER_DIR": self.user_dir, "SKIP_REQUIREMENTS_UPDATE": "1",
               "PYTHONDONTWRITEBYTECODE": "1", "PYTHONPATH": os.pathsep.join([ARCHIPELAGO, HELPER])}
        run = subprocess.run([sys.executable, "-W", "ignore", "-c", script, *args], cwd=self.cwd, env=env,
                             capture_output=True, text=True, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run

    def test_use_user_dir_makes_the_folders_archipelago_makes_there(self):
        # Archipelago's own user_path makes these when it picks a user folder; a world writing
        # user_path("data", ...) (ffxiv) fails without data.
        self.run_python("import play\nplay.use_user_dir()\nimport Utils\nprint(Utils.user_path())\n")
        for folder in ("Players", "data", "worlds"):
            self.assertTrue(os.path.isdir(os.path.join(self.user_dir, folder)), folder)

    def test_use_rom_file_makes_the_world_read_our_file(self):
        for game, module in [("Mega Man 2", "mm2"), ("Mega Man 3", "mm3")]:
            with self.subTest(game=game):
                path = os.path.join(self.tmp.name, f"{module}.nes")
                run = self.run_python(
                    "import sys, play\n"
                    "play.use_user_dir()\n"
                    "import worlds\n"
                    f"play.use_rom_file({game!r}, sys.argv[1])\n"
                    f"import worlds.{module}.rom as rom\n"
                    "print(rom.get_base_rom_path())\n",
                    path,
                )
                self.assertEqual(run.stdout.strip().splitlines()[-1], path)

    def test_the_temp_base_takes_the_name_of_the_worlds_default_rom_file(self):
        # Zillion's patcher reads only a file with exactly its default name, in the folder of the rom_file setting.
        for game, ending, name in [("Zillion", ".sms", "Zillion (UE) [!].sms"), ("Mega Man 2", ".nes", "Mega Man 2 (USA).nes"),
                                   ("Mega Man 3", ".nes", "Mega Man 3 (USA).nes")]:
            with self.subTest(game=game):
                run = self.run_python("import sys, play\nplay.use_user_dir()\nimport worlds\n"
                                      "print(play.base_file_name(sys.argv[1], sys.argv[2]))\n", game, ending)
                self.assertEqual(run.stdout.strip().splitlines()[-1], name)

    def test_patch_builds_the_base_from_the_world_and_removes_the_temp_copy(self):
        out = os.path.join(self.tmp.name, "out", "game.nes")
        run = self.run_python(self.PATCH_SCRIPT, out)
        self.assertEqual(run.stdout.strip().splitlines()[-1], "False", "the NES branch must not set source_data")
        with open(out, "rb") as f:
            data = f.read()
        self.assertTrue(data.startswith(b"ROMBYTES"))
        base = data.split(b"\n", 1)[1].decode()
        self.assertFalse(os.path.exists(base), "the temp base copy must be removed after patching")

    def test_user_host_yaml_never_keeps_the_temp_path(self):
        # host.yaml without an mm2_options section makes Archipelago autosave at exit, so it would
        # write the override out if patch() didn't remove it.
        host_yaml = os.path.join(self.user_dir, "host.yaml")
        with open(host_yaml, "w", encoding="utf-8") as f:
            f.write("{}\n")
        archipelago_host = os.path.join(ARCHIPELAGO, "host.yaml")
        before = os.stat(archipelago_host).st_mtime_ns if os.path.exists(archipelago_host) else None

        out = os.path.join(self.tmp.name, "out", "game.nes")
        run = self.run_python(self.PATCH_SCRIPT, out)
        with open(out, "rb") as f:
            base = f.read().split(b"\n", 1)[1].decode()

        with open(host_yaml, encoding="utf-8") as f:
            saved = f.read()
        self.assertIn("mm2_options", saved, "autosave should have run, or this test proves nothing")
        self.assertNotIn(base, saved)
        self.assertEqual(os.listdir(self.cwd), [], "nothing should be written to the working directory")
        after = os.stat(archipelago_host).st_mtime_ns if os.path.exists(archipelago_host) else None
        self.assertEqual(after, before, "the Archipelago checkout's host.yaml must not change")
        self.assertEqual(run.stdout.strip().splitlines()[-1], "False")

    def test_user_host_yaml_keeps_its_own_rom_file(self):
        # A player's own rom_file must survive patch(): the override is put back, not popped, so autosave keeps it.
        players_rom = "/some/players/own/Mega Man 2.nes"
        host_yaml = os.path.join(self.user_dir, "host.yaml")
        with open(host_yaml, "w", encoding="utf-8") as f:
            f.write(f"mm2_options:\n  rom_file: {players_rom}\n")

        out = os.path.join(self.tmp.name, "out", "game.nes")
        run = self.run_python(self.PATCH_SCRIPT, out)
        with open(out, "rb") as f:
            base = f.read().split(b"\n", 1)[1].decode()

        with open(host_yaml, encoding="utf-8") as f:
            saved = f.read()
        self.assertIn(players_rom, saved, "patch() must not discard the player's own rom_file")
        self.assertNotIn(base, saved)
        self.assertEqual(run.stdout.strip().splitlines()[-1], "False")


# smz3: SMZ3's base ROM is built by the world's own get_base_rom_bytes() from two ROMs. Synthetic ROMs stand in, with
# the world's MD5 constants and the patch hash pointed at them, in a subprocess so Archipelago's caches stay out.
class BaseTest(NesBaseTest):
    SCRIPT = """
import contextlib, hashlib, io, json, sys
import play
play.use_user_dir()
import settings, worlds
import worlds.smz3.Rom as rom
sm, lttp, other_sm, out1, out2 = sys.argv[1:6]
md5 = lambda path: hashlib.md5(open(path, "rb").read()).hexdigest()
rom.SMJUHASH, rom.LTTPJPN10HASH = md5(sm), md5(lttp)
combined = bytes(rom.combine_smz3_rom(open(sm, "rb").read(), open(lttp, "rb").read()))
rom.SMZ3ProcedurePatch.hash = sys.argv[6] if len(sys.argv) > 6 else hashlib.md5(combined).hexdigest()
def run(*args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        play.main(list(args))
    return json.loads(out.getvalue().splitlines()[-1])
results = [run("base", "SMZ3", sm, lttp, out1)]
rom.SMJUHASH = md5(other_sm)  # a second build in the same process, from another file, must not reuse the first image
results.append(run("base", "SMZ3", other_sm, lttp, out2))
group = settings.get_settings()
print(json.dumps({"results": results, "combined": hashlib.md5(combined).hexdigest(),
                  "sm": vars(group.sm_options).get("rom_file"), "lttp": vars(group.lttp_options).get("rom_file")}))
"""

    def rom(self, name: str, size: int, seed: int) -> str:
        path = os.path.join(self.tmp.name, name)
        with open(path, "wb") as f:
            f.write(bytes((i * seed + i // 251) % 256 for i in range(size)))
        return path

    def build(self, *extra: str) -> tuple[dict, list[str]]:
        sm, lttp = self.rom("sm.sfc", 0x300000, 7), self.rom("lttp.sfc", 0x100000, 13)
        other = self.rom("other.sfc", 0x300000, 11)
        outs = [os.path.join(self.tmp.name, "roms", n) for n in ("one.sfc", "two.sfc")]
        run = self.run_python(self.SCRIPT, sm, lttp, other, *outs, *extra)
        return json.loads(run.stdout.strip().splitlines()[-1]), outs

    def test_builds_with_archipelagos_own_code_and_restores_the_settings(self):
        reply, (one, two) = self.build()
        self.assertEqual(reply["results"][0], {"ok": True})
        with open(one, "rb") as f:
            self.assertEqual(hashlib.md5(f.read()).hexdigest(), reply["combined"])
        self.assertEqual(os.path.getsize(one), 0x600000)
        self.assertEqual(reply["sm"], None, "sm_options.rom_file must be put back")
        self.assertEqual(reply["lttp"], None, "lttp_options.rom_file must be put back")
        self.assertEqual(sorted(os.listdir(os.path.dirname(one))), ["one.sfc"], "no temp file left, no stale second image")
        self.assertIn("error", reply["results"][1], "the second build's image differs, so its MD5 check must fail")

    def test_an_image_with_the_wrong_md5_is_not_written(self):
        reply, (one, _) = self.build("0" * 32)
        self.assertIn("isn't the ROM its patches need", reply["results"][0]["error"])
        self.assertFalse(os.path.exists(one))
        self.assertEqual(reply["sm"], None)

    def test_a_wrong_or_missing_part_is_named(self):
        sm, lttp = self.rom("sm.sfc", 64, 7), self.rom("lttp.sfc", 64, 13)
        out = os.path.join(self.tmp.name, "out.sfc")
        gone = os.path.join(self.tmp.name, "missing.sfc")
        script = "import sys, play\nsys.exit(play.main(sys.argv[1:]))\n"
        env = {**os.environ, "PALLAGO_AP_USER_DIR": self.user_dir, "SKIP_REQUIREMENTS_UPDATE": "1",
               "PYTHONDONTWRITEBYTECODE": "1", "PYTHONPATH": os.pathsep.join([ARCHIPELAGO, HELPER])}
        for parts, error in [
            ((sm, lttp), "That Super Metroid (Japan, USA) ROM isn't the version SMZ3 needs."),
            ((gone, lttp), "Couldn't read your Super Metroid (Japan, USA) ROM: "),
        ]:
            with self.subTest(error=error):
                run = subprocess.run([sys.executable, "-W", "ignore", "-c", script, "base", "SMZ3", *parts, out],
                                     cwd=self.cwd, env=env, capture_output=True, text=True, timeout=300)
                self.assertEqual(run.returncode, 1, run.stderr)
                self.assertTrue(json.loads(run.stdout.strip().splitlines()[-1])["error"].startswith(error))
                self.assertFalse(os.path.exists(out))


# rom-games: the files in games/ are the one list of ROM games; play.py refuses a file it doesn't understand.
class GameFilesTest(unittest.TestCase):
    def write(self, folder: str, game: dict) -> str:
        with open(os.path.join(folder, "game.json"), "w", encoding="utf-8") as f:
            json.dump(game, f)
        return folder

    def test_a_file_with_an_unknown_key_or_format_is_refused(self):
        good = {"format": 1, "game": "G", "console": "C", "core": "mgba", "link": "bridge"}
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(list(play.rom_games.__wrapped__(self.write(d, good))), ["G"])
            for bad, problem in [({**good, "colour": "red"}, "unknown keys ['colour']"),
                                 ({**good, "format": 2}, "unknown format 2"),
                                 ({**good, "link": "own"}, "client and ready_line"),
                                 ({**good, "needs_sni": True}, "needs_sni"),
                                 ({**good, "base": "other"}, "unknown base"),
                                 ({**good, "parts": {"module": "m", "roms": [{"label": "l"}]}}, "parts must be")]:
                with self.subTest(problem=problem), self.assertRaises(ValueError) as caught:
                    play.rom_games.__wrapped__(self.write(d, bad))
                self.assertIn(problem, str(caught.exception))

    def test_every_client_and_patch_handler_names_a_hook_module(self):
        # evermore: a needs_sni game's client is a native program the app starts, not a hook.
        clients = {game["client"] for game in play.rom_games().values() if "client" in game and not game.get("needs_sni")}
        handlers = {game["patch"]["handler"] for game in play.rom_games().values() if "patch" in game}
        for name in clients:
            with self.subTest(client=name):
                self.assertEqual(list(inspect.signature(play.hook(name).start).parameters), ["argv", "rom"])
        for name in handlers:
            with self.subTest(handler=name):
                self.assertEqual(list(inspect.signature(play.hook(name).patch).parameters),
                                 ["game", "patch_file", "rom_bytes", "output"])
        modules = {f[:-3] for f in os.listdir(os.path.join(HELPER, "hooks")) if f.endswith(".py") and f != "__init__.py"}
        self.assertEqual(modules, clients | handlers)

    def test_gauntlets_ready_line_is_the_one_play_py_logs(self):
        checked = []
        for game in play.rom_games().values():
            hook = play.hook(game.get("client"))
            if hasattr(hook, "READY_LINE"):
                checked.append(game["game"])
                self.assertEqual(game["ready_line"], hook.READY_LINE)
        self.assertTrue(checked)

    def test_hook_refuses_a_bad_name_without_importing(self):
        with mock.patch("play.importlib.import_module", side_effect=AssertionError("imported")):
            for name in ["", "Oot", "../x", "os.path", "a-b", "_x", 3, None]:
                with self.subTest(name=name):
                    self.assertIsNone(play.hook(name))
        self.assertIsNone(play.hook("nosuchhook"))

    def test_play_py_names_no_hook_module(self):
        # The games' own code lives in helper/hooks/ and play.py finds it by the name in games/, never by its own text.
        hook_names = [f[:-3] for f in os.listdir(os.path.join(HELPER, "hooks")) if f.endswith(".py") and f != "__init__.py"]

        def is_docstring(stmt) -> bool:
            return isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Constant) and isinstance(stmt.value.value, str)

        with open(os.path.join(HELPER, "play.py"), encoding="utf-8") as f:
            tree = ast.parse(f.read())
        for node in ast.walk(tree):
            if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body \
                    and is_docstring(node.body[0]):
                node.body = node.body[1:]
        code = ast.unparse(tree)  # comments are gone too
        for name in hook_names:
            with self.subTest(name=name):
                self.assertIsNone(re.search(rf"\b{name}\b", code, re.I), name)

    def test_only_a_plain_file_name_names_the_temp_base(self):
        self.assertEqual(play.plain_file_name("Zillion (UE) [!].sms", ".sms"), "Zillion (UE) [!].sms")
        for name in ["", ".", "..", "roms/Zillion.sms", "roms\\Zillion.sms", "/abs/Zillion.sms", None]:
            with self.subTest(name=name):
                self.assertEqual(play.plain_file_name(name, ".sms"), "base.sms")

    def test_parts_and_bases_come_from_the_files(self):
        self.assertEqual(play.parts(), {"SMZ3": ("worlds.smz3.Rom", [
            ("Super Metroid (Japan, USA)", "sm_options", "SMJUHASH"),
            ("A Link to the Past (Japan 1.0)", "lttp_options", "LTTPJPN10HASH"),
        ])})
        self.assertEqual(sorted(n for n, g in play.rom_games().items() if g.get("base") == "rom_file"),
                         ["Mega Man 2", "Mega Man 3", "Zillion"])

    def test_every_lua_host_console_has_a_memory_map_in_the_host(self):
        with mock.patch("sys.path", [hooks.SHIM_DIR, *sys.path]):
            import ra_lua_host
        for console, system in play.LUA_SYSTEMS.items():
            with self.subTest(console=console):
                ra_lua_host.RetroArchConsole(mock.Mock(), system).loop.close()

    def test_the_patch_and_connector_files_pass_the_checks(self):
        self.assertIsNone(play.game_file_problem(play.rom_games()["Ocarina of Time"]))
        self.assertIsNone(play.game_file_problem(play.rom_games()["The Legend of Zelda"]))

    def test_a_bad_patch_or_connector_is_refused(self):
        ocarina = play.rom_games()["Ocarina of Time"]
        bridge = play.rom_games()["Pokemon Emerald"]

        def patched(**changes):
            return {**ocarina, "patch": {**ocarina["patch"], **changes}}

        cases = [
            ({**ocarina, "patch": {**ocarina["patch"], "extra": 1}}, "patch must be"),
            (patched(handler="nope"), "unknown patch handler 'nope'"),
            (patched(patch_file_ending="apz5"), "start with a dot"),
            (patched(result_file_ending="z64"), "start with a dot"),
            (patched(base_checksums=[]), "base_checksums"),
            (patched(base_checksums=["5BD1FE107BF8106B2AB6650ABECD54D6"]), "base_checksums"),
            (patched(base_checksums="5bd1fe107bf8106b2ab6650abecd54d6"), "base_checksums"),
            ({**bridge, "connector": "connector_emerald.lua"}, 'connector goes with link "own"'),
            ({**ocarina, "connector": "connector_oot.txt"}, '".lua"'),
        ]
        host = ocarina["lua_host"]
        pointer = host["ready"]["pointer"]

        def hosted(port=host["port"], **ready):
            return {**ocarina, "lua_host": {"port": port, "ready": {**host["ready"], **ready}}}

        def pointed(**changes):
            return hosted(pointer={**pointer, **changes})

        cases += [
            ({k: v for k, v in ocarina.items() if k != "lua_host"}, "lua_host goes with connector"),
            ({**play.rom_games()["Links Awakening DX"], "lua_host": host}, "lua_host goes with connector"),
            ({**ocarina, "lua_host": {**host, "extra": 1}}, "lua_host must be"),
            ({**ocarina, "lua_host": {"port": 28921}}, "lua_host must be"),
            ({**ocarina, "lua_host": {"port": 28921, "ready": {"pointer": pointer}}}, "lua_host must be"),
            (hosted(colour="red"), "lua_host must be"),
            (hosted(port=80), "port"),
            (hosted(port=65536), "port"),
            (hosted(port="28921"), "port"),
            (hosted(port=True), "port"),
            (hosted(domain=""), "domain"),
            (hosted(domain=3), "domain"),
            (hosted(pointer={"at": 0, "within": [0, 1]}), "lua_host must be"),
            (pointed(at=-1), "pointer"),
            (pointed(at="0x1C8464"), "pointer"),
            (pointed(within=[2155872256, 2147483648]), "pointer"),
            (pointed(within=[2147483648]), "pointer"),
            (pointed(then=0), "pointer"),
            (pointed(then=[-4]), "pointer"),
            ({**ocarina, "console": "Game Boy"}, "no memory map for 'Game Boy'"),
            ({**ocarina, "console": ["Nintendo 64"]}, "no memory map for ['Nintendo 64']"),
        ]
        for game, problem in cases:
            with self.subTest(problem=problem):
                self.assertIn(problem, play.game_file_problem(game))


class OcarinaPatchTest(unittest.TestCase):
    OOT_MD5 = "5bd1fe107bf8106b2ab6650abecd54d6"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def apz5(self, **manifest) -> str:
        path = os.path.join(self.tmp.name, "AP_1_P1_Bridge.apz5")
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("archipelago.json", json.dumps({"game": "Ocarina of Time", "player_name": "Bridge", **manifest}))
            z.writestr("Bridge.zpf", b"zpf")
        return path

    def test_manifest_takes_the_checksum_and_ending_from_the_games_file(self):
        info = play.read_manifest(self.apz5())
        self.assertEqual(info["base_checksums"], [self.OOT_MD5])
        self.assertEqual(info["base_checksum"], self.OOT_MD5)
        self.assertEqual(info["result_file_ending"], ".z64")

    def test_a_checksum_or_ending_the_patch_names_itself_is_ignored(self):
        # A crafted patch must not choose which ROM passes the check before decompression.
        info = play.read_manifest(self.apz5(base_checksum="0" * 32, result_file_ending=".sfc"))
        self.assertEqual(info["base_checksums"], [self.OOT_MD5])
        self.assertEqual(info["result_file_ending"], ".z64")

    def test_a_failed_write_leaves_no_temp_file(self):
        fake = types.ModuleType("n64_decompress")
        fake.decompress = mock.Mock(return_value=bytes(16))
        rom = mock.Mock()

        def write(path):
            with open(path, "wb") as f:
                f.write(b"half")
            raise OSError("disk full")

        rom.write_to_file.side_effect = write
        output = os.path.join(self.tmp.name, "Ocarina.z64")
        with mock.patch.dict(sys.modules, {"n64_decompress": fake}), \
                mock.patch("worlds.oot.Rom.Rom", return_value=rom), mock.patch("worlds.oot.N64Patch.apply_patch_file"):
            with self.assertRaises(OSError):
                hooks.oot.patch("Ocarina of Time", self.apz5(), b"rom", output)
        self.assertEqual(os.listdir(self.tmp.name), ["AP_1_P1_Bridge.apz5"])

    def test_games_file_patch_ending_is_the_one_archipelago_uses(self):
        from worlds.oot.Patches import OoTContainer
        self.assertEqual(play.rom_games()["Ocarina of Time"]["patch"]["patch_file_ending"], OoTContainer.patch_file_ending)

    def test_patch_decompresses_applies_the_zpf_and_replaces_the_output(self):
        fake = types.ModuleType("n64_decompress")
        fake.decompress = mock.Mock(return_value=bytes(0x4000000))
        rom = mock.Mock()

        def write(path):
            with open(path, "wb") as f:
                f.write(b"patched")

        rom.write_to_file.side_effect = write
        sizes = []

        def make_rom(path, force_use=False):
            sizes.append(os.path.getsize(path))
            return rom

        patch_file = self.apz5()
        output = os.path.join(self.tmp.name, "out", "Ocarina.z64")
        with mock.patch.dict(sys.modules, {"n64_decompress": fake}), \
                mock.patch("play.read_rom", return_value=b"rom"), \
                mock.patch("worlds.oot.Rom.Rom", side_effect=make_rom) as Rom, \
                mock.patch("worlds.oot.N64Patch.apply_patch_file") as apply:
            self.assertEqual(play.main(["patch", patch_file, "Ocarina.z64", output]), 0)
        fake.decompress.assert_called_once_with(b"rom")
        self.assertIs(Rom.call_args.kwargs.get("force_use"), True)
        self.assertEqual(sizes, [0x4000000])
        apply.assert_called_once_with(rom, patch_file, sub_file="Bridge.zpf")
        rom.write_to_file.assert_called_once_with(output + ".tmp")
        with open(output, "rb") as f:
            self.assertEqual(f.read(), b"patched")
        self.assertFalse(os.path.exists(output + ".tmp"))

    def test_a_rom_that_will_not_decompress_is_refused(self):
        fake = types.ModuleType("n64_decompress")
        fake.decompress = mock.Mock(side_effect=ValueError("not a N64 ROM"))
        out = io.StringIO()
        with mock.patch.dict(sys.modules, {"n64_decompress": fake}), mock.patch("play.read_rom", return_value=b"x"), \
                contextlib.redirect_stdout(out):
            code = play.main(["patch", self.apz5(), "Ocarina.z64", os.path.join(self.tmp.name, "out.z64")])
        self.assertEqual(code, 1)
        self.assertEqual(json.loads(out.getvalue())["error"], "That ROM isn't the version Ocarina of Time needs.")


class OwnClientTest(unittest.TestCase):
    def test_unknown_game_is_refused(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = play.main(["own", "Pokemon Emerald", "host:38281", "Bridge", "rom.gba"])
        self.assertEqual(code, 1)
        self.assertEqual(json.loads(out.getvalue())["error"], "pallago can't start Pokemon Emerald yet.")

    def test_a_game_whose_client_has_no_hook_is_refused(self):
        out = io.StringIO()
        with mock.patch("play.hook", return_value=None), contextlib.redirect_stdout(out):
            code = play.main(["own", "Ocarina of Time", "host:38281", "Bridge", "rom.z64"])
        self.assertEqual(code, 1)
        self.assertEqual(json.loads(out.getvalue())["error"], "pallago can't start Ocarina of Time yet.")

    def test_gauntlet_address_carries_the_slot_name(self):
        self.assertEqual(hooks.gauntlet.address("Name", "host:38281"), "Name@host:38281")
        self.assertEqual(hooks.gauntlet.address("Name", "wss://archipelago.gg:1234"), "wss://Name@archipelago.gg:1234")

    def test_gauntlet_address_quotes_the_slot_name(self):
        self.assertEqual(hooks.gauntlet.address("Zoë Bob@x", "host:1"), "Zo%C3%AB%20Bob%40x@host:1")

    def test_ladx_args_take_the_password_from_the_environment(self):
        address = "archipelago.gg:38281"
        self.assertEqual(play.own_args("Links Awakening DX", address, "Bridge", {}),
                         ["--nogui", "--connect", address, "--no-magpie"])
        self.assertEqual(play.own_args("Links Awakening DX", address, "Bridge", {"PALLAGO_ROOM_PASSWORD": ""}),
                         ["--nogui", "--connect", address, "--no-magpie"])
        self.assertEqual(play.own_args("Links Awakening DX", address, "Bridge", {"PALLAGO_ROOM_PASSWORD": "hunter2"}),
                         ["--nogui", "--connect", address, "--no-magpie", "--password", "hunter2"])

    def test_gauntlet_args_use_the_slot_in_the_address(self):
        self.assertEqual(play.own_args("Gauntlet Legends", "wss://host:1", "Bridge", {"PALLAGO_ROOM_PASSWORD": "pw"}),
                         ["--nogui", "--connect", "wss://Bridge@host:1", "--password", "pw"])

    def test_mmbn3_args_have_no_magpie_flag(self):
        self.assertEqual(play.own_args("MegaMan Battle Network 3", "host:1", "Bridge", {}),
                         ["--nogui", "--connect", "host:1"])

    def test_zillion_args_are_the_plain_ones(self):
        self.assertEqual(play.own_args("Zillion", "host:1", "Bridge", {"PALLAGO_ROOM_PASSWORD": "pw"}),
                         ["--nogui", "--connect", "host:1", "--password", "pw"])

    def test_sms_waits_until_retroarch_answers(self):
        import socket
        import threading
        retroarch = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        retroarch.bind(("127.0.0.1", 0))
        self.addCleanup(retroarch.close)
        asked = []

        def answer_the_second_question():
            for _ in range(2):
                data, sender = retroarch.recvfrom(64)
                asked.append(data)
            retroarch.sendto(b"1.22.2\n", sender)

        threading.Thread(target=answer_the_second_question, daemon=True).start()
        commands = []

        class Context:
            def command_processor(self, ctx):
                return lambda raw: commands.append((raw, list(asked)))

        class Loop:
            def call_soon_threadsafe(self, callback, *args):
                callback(*args)

        hooks.zillion.send_sms(Context(), Loop(), retroarch.getsockname())
        self.assertEqual(commands, [("/sms", [b"VERSION", b"VERSION"])])

    def test_zillion_start_waits_for_sms_on_every_os(self):
        events = []

        class Context:
            def __init__(self, address, password):
                events.append(("context", address, password))
                self.look_for_retroarch = asyncio.Event()
                self.look_for_retroarch.set()  # what the client does outside Windows
                self.exit_event = asyncio.Event()
                self.server_task = None

            def command_processor(self, ctx):
                def run(raw):
                    events.append((raw, ctx.look_for_retroarch.is_set()))
                    ctx.look_for_retroarch.set()  # the client's /sms command
                return run

            def run_cli(self):
                events.append("cli")

            async def shutdown(self):
                events.append("shutdown")

        async def sync_task(ctx):
            await ctx.look_for_retroarch.wait()
            events.append("looking")
            ctx.exit_event.set()

        async def server_loop(ctx):
            pass

        client = mock.Mock(ZillionContext=Context, zillion_sync_task=sync_task)
        common = mock.Mock(server_loop=server_loop, get_base_parser=self.base_parser)
        modules = {"worlds": mock.Mock(), "worlds.zillion": mock.Mock(client=client), "worlds.zillion.client": client,
                   "CommonClient": common, "Utils": mock.Mock()}
        with mock.patch.dict(sys.modules, modules), mock.patch("hooks.zillion.wait_for_retroarch") as wait:
            hooks.zillion.start(["--nogui", "--connect", "host:1", "--password", "pw"], "game.sms")
        wait.assert_called_once_with(hooks.RETROARCH_COMMANDS)
        self.assertEqual(events, [("context", "host:1", "pw"), "cli", ("/sms", False), "looking", "shutdown"])

    @staticmethod
    def base_parser():
        import argparse
        parser = argparse.ArgumentParser()
        parser.add_argument("--connect")
        parser.add_argument("--password")
        parser.add_argument("--nogui", action="store_true")
        return parser

    def test_marker_relay_prints_the_line_once(self):
        out = io.StringIO()
        log = logging.getLogger("test_play.marker")
        log.setLevel(logging.INFO)
        log.propagate = False
        handler = play.LinkMarker("Links Awakening DX", "Connected to Retroarch", out)
        log.addHandler(handler)
        self.addCleanup(log.removeHandler, handler)
        log.info("Attempting to connect to Retroarch...")
        log.info("Connected to Retroarch 1.22.2 (hello)")
        log.info("Connected to Retroarch again")
        self.assertEqual(out.getvalue(), "Running handler for Links Awakening DX\n")

    def test_marker_relay_ignores_other_lines(self):
        out = io.StringIO()
        handler = play.LinkMarker("MegaMan Battle Network 3", "Successfully Connected to GBA", out)
        log = logging.getLogger("test_play.other")
        log.setLevel(logging.INFO)
        log.propagate = False
        log.addHandler(handler)
        self.addCleanup(log.removeHandler, handler)
        log.info("Connected to GBA")
        log.info("Connecting as Bridge")
        self.assertEqual(out.getvalue(), "")

    def test_gauntlet_line_waits_for_a_playing_reply(self):
        events = []

        class Recorder(logging.Handler):
            def emit(self, record):
                events.append(record.getMessage())

        class Socket:
            replies = iter(["GET_STATUS CONTENTLESS", "GET_STATUS PLAYING nintendo_64,x,crc32=1",
                            "GET_STATUS PLAYING nintendo_64,x,crc32=1"])

            async def status(self):
                reply = next(self.replies)
                events.append(reply)
                return reply

        client_log = logging.getLogger("Client")
        handler = Recorder()
        client_log.addHandler(handler)
        client_log.setLevel(logging.INFO)
        self.addCleanup(client_log.removeHandler, handler)
        hooks.gauntlet.mark_gauntlet_running(Socket)
        for _ in range(3):
            asyncio.run(Socket().status())
        self.assertEqual(events, ["GET_STATUS CONTENTLESS", "GET_STATUS PLAYING nintendo_64,x,crc32=1", hooks.gauntlet.READY_LINE,
                                  "GET_STATUS PLAYING nintendo_64,x,crc32=1"])

    def test_a_connector_starts_the_lua_host_beside_the_client(self):
        import Utils
        host = types.ModuleType("ra_lua_host")
        host.HostError = type("HostError", (Exception,), {})
        host.serve = mock.Mock()
        start = mock.Mock()
        lua_dir = os.path.join(os.path.dirname(os.path.abspath(Utils.__file__)), "data", "lua")
        with mock.patch.dict(sys.modules, {"ra_lua_host": host}), mock.patch("sys.path", list(sys.path)), \
                mock.patch("sys.argv", list(sys.argv)), mock.patch("hooks.oot.start", start), \
                mock.patch("play.threading.Thread") as thread, mock.patch("play.threading.Event") as event, \
                mock.patch.object(logging.getLogger("Client"), "handlers", []):
            event.return_value.wait.side_effect = lambda: start.assert_not_called()
            play.own("Ocarina of Time", "host:38281", "Bridge", "rom.z64")
        kwargs = thread.call_args.kwargs
        self.assertIs(kwargs["target"], play.serve_lua_host)
        ready = {"domain": "RDRAM", "pointer": {"at": 0x1C6E90 + 0x15D4, "within": [0x80000000, 0x80800000], "then": [0]}}
        self.assertEqual(kwargs["args"], (host, "Ocarina of Time", "connector_oot.lua", lua_dir, "rom.z64",
                                          "nintendo_64", 28921, ready, event.return_value))
        thread.return_value.start.assert_called_once()
        # The client starts only once the host listens: its first refused connect would stop it for good.
        event.return_value.wait.assert_called_once_with()
        start.assert_called_once_with(["--nogui", "--connect", "host:38281"], "rom.z64")

    def test_the_lua_host_gets_the_games_port_ready_check_and_system(self):
        host = types.SimpleNamespace(HostError=Exception, serve=mock.Mock())
        listening = object()
        play.serve_lua_host(host, "The Legend of Zelda", "connector_tloz.lua", "lua", "rom.nes", "nes", 52980,
                            {"domain": "RAM"}, listening)
        host.serve.assert_called_once_with("connector_tloz.lua", "lua", "rom.nes", "nes", 52980, {"domain": "RAM"},
                                           listening=listening)

    def test_a_lua_host_error_prints_its_message_and_exits(self):
        class HostError(Exception):
            pass

        host = types.SimpleNamespace(HostError=HostError,
                                     serve=mock.Mock(side_effect=HostError("the game never became ready")))
        out = io.StringIO()
        with mock.patch("play.os._exit") as exit_, contextlib.redirect_stdout(out):
            play.serve_lua_host(host, "Ocarina of Time", "connector_oot.lua", "lua", "rom.z64", "nintendo_64", 28921,
                                {"domain": "RDRAM"}, None)
        self.assertEqual(out.getvalue(), json.dumps({"error": "the game never became ready"}) + "\n")
        exit_.assert_called_once_with(1)

    def test_oot_and_tloz_have_their_own_clients(self):
        self.assertIs(play.hook("oot").start, hooks.oot.start)
        self.assertIs(play.hook("tloz").start, hooks.tloz.start)

    def test_shim_failure_prints_one_line_and_exits(self):
        class Shim:
            @staticmethod
            async def serve(rom):
                raise OSError("port in use")

        out = io.StringIO()
        with mock.patch("hooks.mmbn3.os._exit") as exit_, contextlib.redirect_stdout(out):
            hooks.mmbn3.serve_shim(Shim, "rom.gba")
        self.assertEqual(out.getvalue(),
                         json.dumps({"error": "pallago couldn't start the link to MegaMan Battle Network 3: port in use"}) + "\n")
        exit_.assert_called_once_with(1)


def own_games() -> set[str]:
    """The games whose games/ file says "link": "own": pallago starts Archipelago's own client for them."""
    return {name for name, game in play.rom_games().items() if game["link"] == "own"}


class OwnClientsTest(unittest.TestCase):
    """Every ROM game Archipelago patches must be startable: a games/ file with "link": "own", or left out on purpose."""

    LEFT_OUT: set[str] = set()

    def rom_games(self) -> set[str]:
        """The games catalog.py's `roms` lists: the ones Archipelago patches a ROM for."""
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=ARCHIPELAGO, PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "roms"],
                                 capture_output=True, text=True, env=env, cwd=ARCHIPELAGO, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr[-2000:])
        return {g["game"] for g in json.loads(run.stdout)["games"] if g["patch_file_endings"]}

    def games_with_a_bizhawk_or_sni_client(self) -> set[str]:
        """Games whose world folder has a BizHawk or SNI client; pallago starts those through its own bridges."""
        games = set()
        for world in glob.glob(os.path.join(ARCHIPELAGO, "worlds", "*")):
            if not os.path.isdir(world) or os.path.basename(world).startswith("_"):
                continue
            texts = []
            for path in glob.glob(os.path.join(world, "*.py")):
                with open(path, encoding="utf-8") as f:
                    texts.append(f.read())
            if not any(re.search(r"^class \w+\((BizHawkClient|SNIClient)\)", text, re.M) for text in texts):
                continue
            for text in texts:
                games.update(re.findall(r'^\s*game(?:: str)? = "([^"]+)"', text, re.M))
        return games

    def test_every_game_file_has_a_base_checksum(self):
        """A patch whose manifest lacks the base checksum gets it from its games/ "patch" block or its registered handler
        (play.read_manifest), so every game in games/ must have one there, or pallago could never match the player's ROM
        (Zillion's did not).
        A finished_rom game is exempt: its ROM comes finished from the randomizer's website, so pallago patches nothing."""
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        script = ("import json, sys; sys.path.insert(0, sys.argv[1]); import play, worlds\n"
                  "from worlds.Files import AutoPatchRegister\n"
                  "handlers = AutoPatchRegister.patch_types\n"
                  "print(json.dumps({g: f.get('patch', {}).get('base_checksums') or play.checksums_of(getattr(handlers.get(g), 'hash', None))\n"
                  "                  for g, f in play.rom_games().items()}))")
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=ARCHIPELAGO, PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, "-c", script, HELPER], capture_output=True, text=True, env=env,
                                 cwd=ARCHIPELAGO, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr[-2000:])
        checksums = json.loads(run.stdout.strip().splitlines()[-1])
        self.assertEqual(set(checksums), set(play.rom_games()))
        patched = {g for g, f in play.rom_games().items() if "finished_rom" not in f}
        self.assertFalse([g for g, c in checksums.items() if g in patched and not c], checksums)

    def test_every_rom_game_is_startable_or_left_out(self):
        self.assertTrue(os.path.isdir(ARCHIPELAGO), f"No Archipelago checkout at {ARCHIPELAGO}; run `mise run setup`.")
        expected = own_games() | self.LEFT_OUT
        detected = self.rom_games() - self.games_with_a_bizhawk_or_sni_client()
        missing = sorted(detected - expected)
        stale = sorted(expected - detected)
        self.assertFalse(
            missing or stale,
            f"ROM games Archipelago patches with no BizHawk or SNI client that pallago neither starts (\"link\": \"own\" "
            f"in games/) nor leaves out (LEFT_OUT here): {missing or 'none'}. "
            f"Rows or LEFT_OUT entries that no longer match a ROM game: {stale or 'none'}.",
        )


def ff_rom(name: bytes = b"Bridge", title: bytes = b"FINAL FANTASY") -> bytes:
    """A synthetic Final Fantasy ROM: iNES header, 512 KiB PRG, the title and the player's name where games/ says."""
    prg = bytearray(0x80000)
    prg[0x7FFE3:0x7FFE3 + len(title)] = title
    prg[0x7BCC0:0x7BCC0 + len(name)] = name
    return b"NES\x1a" + bytes([32, 0, 0]) + bytes(9) + bytes(prg)


def mq_rom(name: str = "MQ-SEED-0001") -> bytes:
    """A synthetic Mystic Quest ROM: 1 MiB with its 21-byte name at 0x7FC0."""
    rom = bytearray(0x100000)
    rom[0x7FC0:0x7FC0 + 21] = name.ljust(21).encode()
    return bytes(rom)


FF_SETTINGS = "name: Bridge\ngame: Final Fantasy\nFinal Fantasy: {}\n"


class FinishedRomTest(unittest.TestCase):
    """Games whose ROM is made on a website: the game files' finished_rom key, the ROM check and the website's files."""

    run_main = PlayTest.run_main

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def file(self, name: str, data: bytes | str) -> str:
        path = os.path.join(self.tmp.name, name)
        with open(path, "wb") as f:
            f.write(data.encode("utf-8") if isinstance(data, str) else data)
        return path

    def apmq(self, romname: str | None) -> str:
        path = os.path.join(self.tmp.name, "game.apmq")
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("setup.yaml", f"romname: {romname}\n" if romname else "other: 1\n")
        return path

    def broken(self, game_name: str, edit) -> dict:
        game = copy.deepcopy(play.rom_games()[game_name])
        edit(game["finished_rom"])
        return game

    def test_both_real_game_files_are_accepted(self):
        for name in ("Final Fantasy", "Final Fantasy Mystic Quest"):
            with self.subTest(game=name):
                self.assertIsNone(play.game_file_problem(play.rom_games()[name]))

    def test_bad_finished_rom_is_refused(self):
        cases = [
            ("Final Fantasy", lambda f: f.update(site="http://finalfantasyrandomizer.com/")),
            ("Final Fantasy", lambda f: f.update(made_from="website")),
            ("Final Fantasy", lambda f: f["rom"].update(patch_name=["setup.yaml", "romname"])),
            ("Final Fantasy", lambda f: f["rom"].update(colour="red")),
            ("Final Fantasy", lambda f: f["rom"].update(skip="16")),
            ("Final Fantasy", lambda f: f["rom"].pop("skip")),
            ("Final Fantasy Mystic Quest", lambda f: f["rom"].update(patch_name=["setup.yaml"])),
            ("Final Fantasy Mystic Quest", lambda f: f.update(about=3)),
        ]
        for name, edit in cases:
            with self.subTest(game=name, case=cases.index((name, edit))):
                self.assertIsNotNone(play.game_file_problem(self.broken(name, edit)))

    def apmq_patch(self, romname: str) -> str:
        """A .apmq as Archipelago writes it: its manifest and setup.yaml with the ROM's name."""
        path = os.path.join(self.tmp.name, "AP_1_P1_Bridge.apmq")
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("archipelago.json", json.dumps({"game": "Final Fantasy Mystic Quest", "player_name": "Bridge"}))
            z.writestr("setup.yaml", f"romname: {romname}\n")
        return path

    # finished-rom: the app checks a chosen ROM with `play.py rom <patch> <rom>`; this is that path, end to end.
    def test_rom_command_checks_a_mystic_quest_rom_against_its_patch(self):
        patch = self.apmq_patch("MQ-SEED-0001")
        code, reply = self.run_main("rom", patch, self.file("right.sfc", mq_rom("MQ-SEED-0001")))
        self.assertEqual((code, reply), (0, {"ok": True}))
        code, reply = self.run_main("rom", patch, self.file("other.sfc", mq_rom("MQ-SEED-0002")))
        self.assertEqual((code, reply), (1, {"error": "That ROM was made from a different game's file. "
                                                     "Make it again from this game's file."}))

    def test_patch_value_refuses_an_entry_over_its_limit(self):
        path = os.path.join(self.tmp.name, "big.apmq")
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("setup.yaml", "romname: x\n" + "#" * (play.PATCH_ENTRY_LIMIT + 1))
        self.assertIsNone(play.patch_value(path, "setup.yaml", "romname"))

    def test_site_files_refuses_deeply_nested_yaml(self):
        nested = "a: " + "[" * 5000 + "]" * 5000 + "\n"
        code, reply = self.run_main("site-files", "Final Fantasy", self.file("ff.nes", ff_rom()), self.file("deep.yaml", nested))
        self.assertEqual((code, reply), (1, {"error": "That isn't a settings file from finalfantasyrandomizer.com."}))

    def test_read_rom_refuses_a_rom_over_the_limit(self):
        manifest = {"game": "Pokemon Emerald", "player_name": "Bridge", "base_checksums": [], "result_file_ending": ".gba"}
        big = self.file("big.gba", b"")
        with open(big, "wb") as f:
            f.truncate(play.ANY_ROM_LIMIT + 1)
        zipped = os.path.join(self.tmp.name, "big.zip")
        with zipfile.ZipFile(zipped, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("big.gba", bytes(play.ANY_ROM_LIMIT + 1))
        for rom in (big, zipped):
            with self.subTest(rom=os.path.basename(rom)), self.assertRaises(play.PlayError) as caught:
                play.read_rom(manifest, rom)
            self.assertEqual(str(caught.exception), "That file is too big to be a Pokemon Emerald ROM.")

    def test_check_names_the_rom(self):
        self.assertEqual(play.check_finished("Final Fantasy", ff_rom(), None), "Bridge")

    def test_original_size_rom_is_named_as_the_original(self):
        with self.assertRaises(play.PlayError) as caught:
            play.check_finished("Final Fantasy", bytes(262160), None)
        self.assertEqual(str(caught.exception), "That's your original Final Fantasy ROM. Choose the one the website made.")

    def test_rom_without_its_header_says_so(self):
        with self.assertRaises(play.PlayError) as caught:
            play.check_finished("Final Fantasy", ff_rom()[16:], None)
        self.assertEqual(str(caught.exception), "That Final Fantasy ROM is missing the header at its start, which "
                         "the emulator needs. Choose the file finalfantasyrandomizer.com gave you, unchanged.")

    def test_other_files_and_empty_names_are_not_this_rom(self):
        message = "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com."
        for data in (b"", bytes(100), ff_rom(title=b"XXXXXXXXXXXXX"), ff_rom(name=b"")):
            with self.subTest(size=len(data)), self.assertRaises(play.PlayError) as caught:
                play.check_finished("Final Fantasy", data, None)
            self.assertEqual(str(caught.exception), message)

    def test_mystic_quest_rom_must_match_the_patch_name(self):
        self.assertEqual(play.check_finished("Final Fantasy Mystic Quest", mq_rom(), self.apmq("MQ-SEED-0001")),
                         "MQ-SEED-0001")
        for patch in (self.apmq("MQ-OTHER"), self.apmq(None)):
            with self.subTest(patch=patch), self.assertRaises(play.PlayError) as caught:
                play.check_finished("Final Fantasy Mystic Quest", mq_rom(), patch)
            self.assertEqual(str(caught.exception),
                             "That ROM was made from a different game's file. Make it again from this game's file.")

    def test_info_reads_a_finished_final_fantasy_rom(self):
        code, info = self.run_main("info", self.file("game.nes", ff_rom()))
        self.assertEqual((code, info), (0, {"game": "Final Fantasy", "player_name": "Bridge", "server": "",
                                            "base_checksum": "", "base_checksums": [], "result_file_ending": ".nes"}))

    def test_info_names_the_site_when_a_nes_file_is_not_the_rom(self):
        code, out = self.run_main("info", self.file("game.nes", b"hello"))
        self.assertEqual(code, 1)
        self.assertEqual(out["error"], "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com.")

    def test_read_rom_refuses_a_rom_made_for_another_player(self):
        rom = self.file("game.nes", ff_rom(name=b"Ash"))
        manifest = play.read_manifest(rom)
        self.assertEqual(play.read_rom(manifest, rom), ff_rom(name=b"Ash"))
        with self.assertRaises(play.PlayError) as caught:
            play.read_rom({**manifest, "player_name": "Bridge"}, rom)
        self.assertEqual(str(caught.exception), "That ROM was made for Ash, but you're Bridge in this game.")

    def site(self, *paths: str) -> tuple[int, dict]:
        return self.run_main("site-files", "Final Fantasy", *paths)

    def test_site_files_takes_the_pair_in_either_order(self):
        rom, settings = self.file("Game.NES", ff_rom()), self.file("settings.YML", FF_SETTINGS)
        for paths in ((rom, settings), (settings, rom)):
            with self.subTest(paths=paths):
                self.assertEqual(self.site(*paths), (0, {"name": "Bridge", "rom": rom, "settings": settings}))

    def test_site_files_needs_one_rom_and_one_settings_file(self):
        rom = self.file("game.nes", ff_rom())
        message = "Choose both files the website gave you: the game (.nes) and your settings file (.yaml)."
        for paths in ((rom,), (rom, self.file("other.nes", ff_rom())), (rom, rom + ".txt")):
            with self.subTest(paths=paths):
                code, out = self.site(*paths)
                self.assertEqual((code, out["error"]), (1, message))

    def test_site_files_refuses_a_damaged_or_wrong_settings_file(self):
        rom = self.file("game.nes", ff_rom())
        damaged = self.file("damaged.yaml", "name: [oops\n")
        not_yaml_text = self.file("binary.yaml", b"\xff\xfe\x00")
        not_mapping = self.file("list.yaml", "- Bridge\n")
        for settings in (damaged, not_yaml_text, not_mapping):
            with self.subTest(settings=settings):
                code, out = self.site(rom, settings)
                self.assertEqual((code, out["error"]), (1, "That isn't a settings file from finalfantasyrandomizer.com."))

    def test_site_files_refuses_a_settings_file_over_a_mebibyte(self):
        big = self.file("big.yaml", FF_SETTINGS + "#" * (1024 * 1024))
        code, out = self.site(self.file("game.nes", ff_rom()), big)
        self.assertEqual((code, out["error"]), (1, "That isn't a settings file from finalfantasyrandomizer.com."))

    def test_site_files_refuses_two_players_in_one_file(self):
        two = self.file("two.yaml", FF_SETTINGS + "---\n" + FF_SETTINGS.replace("Bridge", "Ash"))
        code, out = self.site(self.file("game.nes", ff_rom()), two)
        self.assertEqual((code, out["error"]),
                         (1, "That settings file holds more than one player. Choose the one the website gave you."))

    def test_site_files_refuses_another_games_settings(self):
        other = self.file("other.yaml", FF_SETTINGS.replace("game: Final Fantasy", "game: Pokemon Emerald"))
        code, out = self.site(self.file("game.nes", ff_rom()), other)
        self.assertEqual((code, out["error"]),
                         (1, "That settings file is for another game. Choose the one finalfantasyrandomizer.com gave you."))

    def test_site_files_needs_a_name_and_the_game_mapping(self):
        rom = self.file("game.nes", ff_rom())
        for text in ("game: Final Fantasy\nFinal Fantasy: {}\n", "name: Bridge\ngame: Final Fantasy\n"):
            with self.subTest(text=text):
                code, out = self.site(rom, self.file("s.yaml", text))
                self.assertEqual((code, out["error"]), (1, "That isn't a settings file from finalfantasyrandomizer.com."))

    def test_site_files_refuses_a_rom_that_is_not_the_game(self):
        code, out = self.site(self.file("game.nes", bytes(16 + 0x80000)), self.file("s.yaml", FF_SETTINGS))
        self.assertEqual((code, out["error"]), (1, "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com."))

    def test_site_files_refuses_a_rom_over_16_mebibytes(self):
        code, out = self.site(self.file("game.nes", bytes(16 * 1024 * 1024 + 1)), self.file("s.yaml", FF_SETTINGS))
        self.assertEqual((code, out["error"]), (1, "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com."))

    def test_site_files_refuses_a_rom_and_settings_from_different_runs(self):
        code, out = self.site(self.file("game.nes", ff_rom(name=b"Ash")), self.file("s.yaml", FF_SETTINGS))
        self.assertEqual((code, out["error"]),
                         (1, "The ROM and the settings file come from different runs on the website. Choose the two from the same run."))

    def test_site_files_is_for_settings_first_games_only(self):
        code, out = self.run_main("site-files", "Final Fantasy Mystic Quest", "a.sfc", "b.yaml")
        self.assertEqual((code, out["error"]), (1, "pallago doesn't take website files for Final Fantasy Mystic Quest."))


if __name__ == "__main__":
    unittest.main()
