import io
import json
import os
import subprocess
import sys
import tempfile
import unittest

import catalog

HELPER = os.path.dirname(os.path.abspath(__file__))


def options_by_key(game: str) -> dict:
    return {o["key"]: o for g in catalog.game_options(game)["groups"] for o in g["options"]}


class Descriptions(unittest.TestCase):
    def test_a_docstring_is_cleaned_and_joined_and_none_gives_empty(self):
        class Documented:
            __doc__ = """
            First line
            wraps here.

            Second paragraph.
            """

        class Undocumented:
            pass

        self.assertEqual(catalog.describe_world(Documented), "First line wraps here. Second paragraph.")
        self.assertEqual(catalog.describe_world(Undocumented), "")

    def test_games_and_roms_carry_the_worlds_description(self):
        text = catalog.list_games()["descriptions"]["Stardew Valley"]
        self.assertTrue(text.startswith("Stardew Valley is an open-ended country-life RPG."), text)
        self.assertNotIn("\n", text)


class ListGames(unittest.TestCase):
    def test_reports_each_games_world_version(self):
        reply = catalog.list_games()
        self.assertEqual(set(reply["world_versions"]), set(reply["games"]))
        self.assertEqual(reply["world_versions"]["Stardew Valley"], "7.4.25")

    def test_lists_installed_games_sorted_without_hidden_ones(self):
        reply = catalog.list_games()
        games = reply["games"]
        self.assertIn("Pokemon Emerald", games)
        self.assertIn("A Link to the Past", games)
        self.assertNotIn("Archipelago", games)  # the hidden generic world
        self.assertEqual(games, sorted(games, key=str.casefold))
        self.assertRegex(reply["version"], r"^\d+\.\d+\.\d+$")


def write_world(folder: str, package: str, init: str, game: str) -> None:
    import zipfile
    manifest = {"game": game, "world_version": "1.0.0", "version": 7, "compatible_version": 7}
    with zipfile.ZipFile(os.path.join(folder, package + ".apworld"), "w") as z:
        z.writestr(f"{package}/__init__.py", init)
        z.writestr(f"{package}/archipelago.json", json.dumps(manifest))


TINY_WORLD = """
from worlds.AutoWorld import World


class TinyWorld(World):
    \"\"\"A world for Pallago's tests.\"\"\"
    game = "Pallago Tiny"
    item_name_to_id = {"Tiny Item": 9_000_001}
    location_name_to_id = {"Tiny Spot": 9_000_001}
"""


class InstalledWorlds(unittest.TestCase):
    def test_installed_world_is_listed_and_a_broken_one_shows_its_error(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(f"{d}/worlds")
            write_world(f"{d}/worlds", "pallago_tiny", TINY_WORLD, "Pallago Tiny")
            write_world(f"{d}/worlds", "pallago_broken", "raise RuntimeError('tiny world is broken')", "Pallago Broken")
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd(), PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "games"],
                                 capture_output=True, text=True, env=env, timeout=300)
            self.assertEqual(run.returncode, 0, run.stderr[-2000:])
            reply = json.loads(run.stdout)
            self.assertIn("Pallago Tiny", reply["games"])
            self.assertNotIn("Pallago Broken", reply["games"])
            self.assertIn("Pokemon Emerald", reply["games"])  # the broken world hides no other game
            installed = {w["file"]: w for w in reply["installed"]}
            self.assertEqual(installed["pallago_tiny.apworld"], {"file": "pallago_tiny.apworld",
                                                                 "game": "Pallago Tiny", "error": None})
            broken = installed["pallago_broken.apworld"]
            self.assertEqual(broken["game"], "Pallago Broken")
            self.assertIn("tiny world is broken", broken["error"])

    def test_hyphenated_and_built_in_package_names(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(f"{d}/worlds")
            # Archipelago imports a world by its file's name, hyphen and all.
            write_world(f"{d}/worlds", "pallago-dash", TINY_WORLD, "Pallago Tiny")
            # A copy of a built-in world, its manifest naming no game: the built-in one wins.
            write_world(f"{d}/worlds", "pokemon_emerald", "", "")
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd(), PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "games"],
                                 capture_output=True, text=True, env=env, timeout=300)
            self.assertEqual(run.returncode, 0, run.stderr[-2000:])
            reply = json.loads(run.stdout)
            installed = {w["file"]: w for w in reply["installed"]}
            self.assertEqual(installed["pallago-dash.apworld"], {"file": "pallago-dash.apworld",
                                                                 "game": "Pallago Tiny", "error": None})
            self.assertEqual(installed["pokemon_emerald.apworld"], {
                "file": "pokemon_emerald.apworld", "game": "Pokemon Emerald",
                "error": "Archipelago already includes Pokemon Emerald, so this copy isn't used."})
            self.assertIn("pokemon_emerald", reply["builtin"])
            self.assertNotIn("pallago-dash", reply["builtin"])
            self.assertTrue(os.path.isdir(f"{d}/data"))


class WorldRequirements(unittest.TestCase):
    """dev.runtime_requirements installs each world's own requirements.txt; without them a world fails to import."""

    def test_every_pinned_world_loads(self):
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd(), PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "games"],
                                 capture_output=True, text=True, env=env, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr[-2000:])
        self.assertNotIn("Could not load world", run.stderr)
        games = json.loads(run.stdout)["games"]
        for game in ("Secret of Evermore", "The Wind Waker", "Zillion"):
            self.assertIn(game, games)

    def test_a_link_to_the_past_lazy_imports_resolve(self):
        # worlds/alttp/Rom.py imports these inside try/except: maseya-z3pr for palette shuffle, xxtea for race
        # roms. A missing one only shows when a ROM is patched, which needs the user's ROM, so check the imports.
        run = subprocess.run([sys.executable, "-c",
                              "from maseya.z3pr.palette_randomizer import build_offset_collections; import xxtea"],
                             capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, 0, run.stderr)


class Roms(unittest.TestCase):
    def test_lists_every_world_but_the_hidden_ones_with_no_rom_fields_for_non_rom_games(self):
        reply = catalog.list_roms()
        games = {g["game"]: g for g in reply["games"]}
        self.assertEqual(set(games), set(catalog.list_games()["games"]))
        for hidden in ("Archipelago", "Universal Tracker"):
            self.assertNotIn(hidden, games)
        self.assertEqual(games["Stardew Valley"], {
            "game": "Stardew Valley", "hashes": [], "patch_file_endings": [], "rom_file_ending": "",
            "description": games["Stardew Valley"]["description"]})

    def test_lists_each_patch_game_with_its_base_rom(self):
        reply = catalog.list_roms()
        self.assertRegex(reply["version"], r"^\d+\.\d+\.\d+$")
        games = {g["game"]: g for g in reply["games"]}
        self.assertEqual(games["Pokemon Emerald"], {
            "game": "Pokemon Emerald", "hashes": ["605b89b67018abcea91e693a4dd25be3"],
            "patch_file_endings": [".apemerald"], "rom_file_ending": ".gba",
            "description": games["Pokemon Emerald"]["description"]})
        self.assertIn("Hoenn", games["Pokemon Emerald"]["description"])
        self.assertEqual(games["A Link to the Past"]["hashes"], ["03a63945398191337e896e5771f77173"])
        self.assertEqual(games["A Link to the Past"]["rom_file_ending"], ".sfc")
        self.assertEqual(games["Super Metroid"]["hashes"], ["21f3e98df4780ee1c667b84e57d88675"])
        self.assertEqual(games["Super Metroid"]["rom_file_ending"], ".sfc")
        # Red and Blue share one game name; both versions' ROMs count.
        red_blue = games["Pokemon Red and Blue"]
        self.assertEqual(red_blue["hashes"], ["3d45c1ee9abd5738df46d2bdda8b57dc", "50927e843568814f7ed45ec4f944bd8b"])
        self.assertEqual(red_blue["patch_file_endings"], [".apblue", ".apred"])
        self.assertEqual(red_blue["rom_file_ending"], ".gb")
        names = [g["game"] for g in reply["games"]]
        self.assertEqual(names, sorted(names, key=str.casefold))

    def test_ocarina_is_patched_by_pallago_from_its_games_file(self):
        # Archipelago registers no patch handler for .apz5, so the games/ file supplies the ROM fields.
        games = {g["game"]: g for g in catalog.list_roms()["games"]}
        self.assertEqual(games["Ocarina of Time"]["hashes"], ["5bd1fe107bf8106b2ab6650abecd54d6"])
        self.assertEqual(games["Ocarina of Time"]["rom_file_ending"], ".z64")
        self.assertEqual(games["Ocarina of Time"]["patch_file_endings"], [".apz5"])

    def test_smz3_lists_the_two_roms_its_base_is_built_from(self):
        games = {g["game"]: g for g in catalog.list_roms()["games"]}
        self.assertEqual(games["SMZ3"]["parts"], [
            {"label": "Super Metroid (Japan, USA)", "hashes": games["Super Metroid"]["hashes"], "rom_file_ending": ".sfc"},
            {"label": "A Link to the Past (Japan 1.0)", "hashes": games["A Link to the Past"]["hashes"],
             "rom_file_ending": ".sfc"},
        ])
        self.assertEqual(games["SMZ3"]["hashes"], ["3a177ba9879e3dd04fb623a219d175b2"], "the combined image's MD5")
        self.assertEqual([g for g in games if "parts" in games[g]], ["SMZ3"], "single-ROM games report what they did")


class Options(unittest.TestCase):
    def test_emerald_schema(self):
        opts = options_by_key("Pokemon Emerald")
        goal = opts["goal"]
        self.assertEqual(goal["type"], "choice")
        self.assertEqual(goal["name"], "Goal")
        self.assertEqual(goal["default"], "champion")
        self.assertIn({"value": "champion", "label": "Champion"}, goal["choices"])
        self.assertTrue(goal["description"])
        self.assertEqual(opts["death_link"]["type"], "toggle")
        self.assertIs(opts["death_link"]["default"], False)
        e4 = opts["elite_four_count"]
        self.assertEqual((e4["type"], e4["min"], e4["max"], e4["default"]), ("range", 0, 8, 8))
        self.assertEqual(opts["easter_egg"]["type"], "text")

    def test_emerald_sets_and_dicts(self):
        opts = options_by_key("Pokemon Emerald")
        roadblocks = opts["remove_roadblocks"]
        self.assertEqual((roadblocks["type"], roadblocks["default"]), ("set", []))
        self.assertIn("Lilycove City Wailmer", roadblocks["keys"])
        fly = opts["free_fly_blacklist"]
        self.assertEqual(fly["default"], sorted(fly["default"]))  # sorted, so the screen can compare it
        self.assertIn("Littleroot Town", fly["default"])
        start = opts["start_inventory"]
        self.assertEqual((start["type"], start["default"], start["max"]), ("dict", {}, 10000))
        self.assertIn("Potion", start["keys"])
        self.assertNotIn("Badge", start["keys"])  # a count needs a single item, not a group
        self.assertIn("Badge", opts["local_items"]["keys"])  # a set takes the game's item groups too
        self.assertIn("Badges", opts["exclude_locations"]["keys"])

    def test_list_with_known_keys(self):
        traps = options_by_key("Timespinner")["traps"]
        self.assertEqual(traps["type"], "list")
        self.assertEqual(traps["default"], sorted(traps["keys"]))

    def test_free_form_dicts_are_left_out(self):
        self.assertNotIn("plando_items", options_by_key("Pokemon Emerald"))
        self.assertNotIn("item_links", options_by_key("A Link to the Past"))

    def test_alttp_random_default_is_offered_as_a_choice(self):
        opts = options_by_key("A Link to the Past")
        self.assertEqual(opts["goal"]["default"], "ganon")
        medallion = opts["misery_mire_medallion"]
        self.assertEqual(medallion["default"], "random")
        self.assertEqual(medallion["choices"][0], {"value": "random", "label": "Random"})
        self.assertEqual(opts["boss_shuffle"]["type"], "text")  # TextChoice: suggestions plus free text
        self.assertTrue(opts["boss_shuffle"]["choices"])

    def test_groups_carry_the_games_collapsed_flag(self):
        groups = catalog.game_options("A Link to the Past")["groups"]
        self.assertEqual(groups[0]["name"], "Game Options")
        self.assertFalse(groups[0]["collapsed"])
        items = next(g for g in groups if g["name"] == "Item & Location Options")
        self.assertTrue(items["collapsed"])
        self.assertEqual({o["key"]: o["type"] for o in items["options"]}["start_inventory"], "dict")

    def test_unknown_game(self):
        self.assertIn("error", catalog.game_options("Not A Game"))


class Names(unittest.TestCase):
    def test_rules(self):
        self.assertIsNone(catalog.name_problem("Bridge"))
        self.assertIsNone(catalog.name_problem("x" * 16))
        for bad in ["", "   ", " Bridge", "x" * 17, "Archipelago", "Ash{number}", "50%"]:
            self.assertIsNotNone(catalog.name_problem(bad), bad)


class Write(unittest.TestCase):
    def test_rejects_bad_name_and_bad_value(self):
        self.assertIn("at most 16", catalog.write({"game": "Pokemon Emerald", "name": "x" * 17})["error"])
        reply = catalog.write({"game": "Pokemon Emerald", "name": "Bridge", "options": {"goal": "nonsense"}})
        self.assertIn("goal", reply["error"])

    def test_description_credits_pallago_in_lowercase(self):
        reply = catalog.write({"game": "Pokemon Emerald", "name": "Bridge", "options": {}})
        description = next(line for line in reply["yaml"].splitlines() if line.startswith("description:"))
        self.assertTrue(description.endswith("made with pallago"), description)

    def test_rejects_unknown_set_keys_and_items(self):
        reply = catalog.write({"game": "Pokemon Emerald", "name": "Bridge", "options": {"remove_roadblocks": ["Nope"]}})
        self.assertIn("Nope", reply["error"])
        reply = catalog.write({"game": "A Link to the Past", "name": "Bridge",
                               "options": {"start_inventory": {"Not An Item": 1}}})
        self.assertIn("Not An Item", reply["error"])

    def test_writes_lists_sets_and_dicts_the_generator_accepts(self):
        for game, options in [
            ("A Link to the Past", {"start_inventory": {"Pegasus Boots": 1, "Rupees (300)": 2},
                                    "local_items": ["Bottles", "Hookshot"], "exclude_locations": ["Desert Palace"]}),
            ("Timespinner", {"traps": ["Bee Trap", "Poison Trap"], "start_inventory": {"Ether": 3}}),
        ]:
            with self.subTest(game):
                reply = catalog.write({"game": game, "name": "Bridge", "options": options})
                self.assertNotIn("error", reply)
                for key in options:
                    self.assertIn(f"  {key}:", reply["yaml"])

    def test_cli_writes_a_file_the_generator_accepts(self):
        request = {"game": "Pokemon Emerald", "name": "Bridge",
                   "options": {"goal": "norman", "death_link": True, "elite_four_count": 4, "easter_egg": "HI",
                               "remove_roadblocks": ["Lilycove City Wailmer"], "free_fly_blacklist": [],
                               "start_inventory": {"Potion": 3}, "exclude_locations": ["Badges"]}}
        env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
        env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd())
        run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "write"], input=json.dumps(request),
                             capture_output=True, text=True, env=env, timeout=120)
        self.assertEqual(run.returncode, 0, run.stderr)
        lines = run.stdout.splitlines()
        self.assertEqual(len(lines), 1, run.stdout)  # nothing Archipelago printed leaked onto stdout
        text = json.loads(lines[0])["yaml"]
        self.assertIn("goal: norman", text)
        self.assertIn("  remove_roadblocks:\n  - Lilycove City Wailmer\n", text)
        self.assertIn("  start_inventory:\n    Potion: 3\n", text)
        with tempfile.TemporaryDirectory() as d:
            os.mkdir(f"{d}/players")
            with open(f"{d}/players/Bridge.yaml", "w") as f:
                f.write(text)
            # Archipelago's user folder (logs) points into the temp dir, as the app's does, so nothing lands in .dev.
            boot = ("import runpy, sys, Utils; Utils.user_path.cached_path = Utils.home_path.cached_path = sys.argv[1];"
                    " sys.argv = ['Generate.py'] + sys.argv[2:]; runpy.run_path('Generate.py', run_name='__main__')")
            gen = subprocess.run([sys.executable, "-c", boot, d, "--player_files_path", f"{d}/players",
                                  "--outputpath", f"{d}/out"], capture_output=True, text=True, env=env, timeout=600)
            self.assertEqual(gen.returncode, 0, gen.stderr[-2000:])
            self.assertTrue(any(n.endswith(".zip") for n in os.listdir(f"{d}/out")), os.listdir(f"{d}/out"))

    def test_cli_replies_in_utf8_without_crlf(self):
        request = {"game": "Pokemon Emerald", "name": "Zoë", "options": {}}
        env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
        env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd())
        run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "write"],
                             input=json.dumps(request, ensure_ascii=False).encode("utf-8"),
                             capture_output=True, env=env, timeout=120)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertTrue(run.stdout.endswith(b"\n"))
        self.assertNotIn(b"\r\n", run.stdout)
        self.assertIn("Zoë", json.loads(run.stdout)["yaml"])

    def test_cli_usage_error(self):
        with self.assertRaises(SystemExit):
            catalog.run(["bogus"], io.StringIO())


# library-frontend:
class LibraryArt(unittest.TestCase):
    def test_library_art_lists_exactly_the_catalog_roms(self):
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
            env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd(), PALLAGO_AP_USER_DIR=d)
            run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "roms"],
                                 capture_output=True, text=True, env=env, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr[-2000:])
        reply = json.loads(run.stdout)
        art = os.path.join(HELPER, "..", "desktop", "crates", "pallago-core", "data", "library-art.json")
        with open(art, encoding="utf-8") as f:
            names = json.load(f)
        self.assertEqual(sorted(g["game"] for g in reply["games"] if g["patch_file_endings"]), sorted(names),
                         "library-art.json must list exactly the catalog's ROM games: "
                         "add a new game with its libretro-thumbnails name, or null for no art")


class LibraryInfo(unittest.TestCase):
    def test_every_override_names_a_game_the_library_lists(self):
        core = os.path.join(HELPER, "..", "desktop", "crates", "pallago-core", "data", "library-info.json")
        with open(core, encoding="utf-8") as f:
            overrides = json.load(f)
        listed = set(catalog.list_games()["games"])
        self.assertEqual(sorted(set(overrides) - listed), [], "library-info.json names a game Archipelago doesn't list")
        for game, o in overrides.items():
            self.assertLessEqual(set(o), {"title", "description"}, game)
            self.assertLessEqual(len(o.get("description", "")), 300, game)


if __name__ == "__main__":
    unittest.main()
