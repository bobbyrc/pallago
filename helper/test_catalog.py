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


class ListGames(unittest.TestCase):
    def test_lists_installed_games_sorted_without_hidden_ones(self):
        reply = catalog.list_games()
        games = reply["games"]
        self.assertIn("Pokemon Emerald", games)
        self.assertIn("A Link to the Past", games)
        self.assertNotIn("Archipelago", games)  # the hidden generic world
        self.assertEqual(games, sorted(games, key=str.casefold))
        self.assertRegex(reply["version"], r"^\d+\.\d+\.\d+$")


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
        # Item & Location Options starts collapsed, but holds only lists and sets, which have no simple control.
        self.assertNotIn("Item & Location Options", [g["name"] for g in groups])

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

    def test_cli_writes_a_file_the_generator_accepts(self):
        request = {"game": "Pokemon Emerald", "name": "Bridge",
                   "options": {"goal": "norman", "death_link": True, "elite_four_count": 4, "easter_egg": "HI"}}
        env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
        env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=os.getcwd())
        run = subprocess.run([sys.executable, os.path.join(HELPER, "catalog.py"), "write"], input=json.dumps(request),
                             capture_output=True, text=True, env=env, timeout=120)
        self.assertEqual(run.returncode, 0, run.stderr)
        lines = run.stdout.splitlines()
        self.assertEqual(len(lines), 1, run.stdout)  # nothing Archipelago printed leaked onto stdout
        text = json.loads(lines[0])["yaml"]
        self.assertIn("goal: norman", text)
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


if __name__ == "__main__":
    unittest.main()
