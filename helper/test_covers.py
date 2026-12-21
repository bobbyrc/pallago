"""covers.py against canned IGDB replies. Nothing here reaches the network or needs credentials."""
import io
import json
import re
import tempfile
import unittest
from pathlib import Path

import covers

SECRET = "not-a-real-secret-value"
ENV = {"IGDB_CLIENT_ID": "fake-id-0000", "IGDB_CLIENT_SECRET": SECRET}


def game(gid, name, image="img" , kind=0):
    return {"id": gid, "name": name, "game_type": kind, "cover": {"id": gid, "image_id": image}} if image else \
        {"id": gid, "name": name, "game_type": kind}


class Clock:
    """A fake clock: sleeping moves it, so a test never waits."""
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class FakeIgdb:
    """Answers the token request and /v4/games from `catalog` (search title -> results) and `by_id`."""
    def __init__(self, clock, catalog=None, by_id=None):
        self.clock, self.catalog, self.by_id = clock, catalog or {}, by_id or {}
        self.query_times, self.queries, self.token_bodies, self.headers = [], [], [], []
        self.throttle_first = 0
        self.throttle_status = 429

    def __call__(self, url, headers, data):
        if url == covers.TOKEN_URL:
            self.token_bodies.append(data.decode())
            return 200, json.dumps({"access_token": "tok", "expires_in": 5000000, "token_type": "bearer"}).encode()
        assert url == covers.GAMES_URL, url
        self.query_times.append(self.clock())
        self.headers.append(headers)
        if self.throttle_first:
            self.throttle_first -= 1
            return self.throttle_status, b""
        text = data.decode()
        self.queries.append(text)
        search = re.search(r'search ("(?:[^"\\]|\\.)*");', text)
        if search:
            result = self.catalog.get(json.loads(search.group(1)), [])
        else:
            ids = [int(i) for i in re.search(r"where id = \(([\d,]+)\)", text).group(1).split(",")]
            result = [self.by_id[i] for i in ids if i in self.by_id]
        return 200, json.dumps(result).encode()


def build(catalog, titles, overrides=None, by_id=None):
    clock = Clock()
    igdb = FakeIgdb(clock, catalog, by_id)
    client = covers.Igdb("id", "secret", igdb, clock=clock, sleep=clock.sleep)
    mapping, stats = covers.build(client, titles, overrides or {})
    return mapping, stats, igdb


class Matching(unittest.TestCase):
    def test_an_exact_title_matches_ignoring_case_punctuation_and_accents(self):
        catalog = {
            "Pokemon Emerald": [game(1, "Pokémon Emerald", "aaa1")],
            "Sonic Adventure 2: Battle": [game(2, "sonic adventure 2 - battle", "bbb2")],
            "Zelda": [game(3, "Zelda II", "ccc3")],
        }
        mapping, stats, _ = build(catalog, ["Pokemon Emerald", "Sonic Adventure 2: Battle", "Zelda"])
        self.assertEqual(mapping, {"Pokemon Emerald": "aaa1", "Sonic Adventure 2: Battle": "bbb2"})
        self.assertEqual((stats.looked_up, stats.matched, stats.ambiguous, stats.none), (3, 2, 0, 1))

    def test_a_trailing_qualifier_is_dropped_from_our_title(self):
        catalog = {"Metroid Prime": [game(1, "Metroid Prime", "mp1")]}
        mapping, _, igdb = build(catalog, ["Metroid Prime (DuckStation)"])
        self.assertEqual(mapping, {"Metroid Prime (DuckStation)": "mp1"})
        self.assertIn('search "Metroid Prime";', igdb.queries[0])

    def test_two_games_with_the_same_title_are_skipped(self):
        catalog = {"Tetris": [game(1, "Tetris", "t1"), game(2, "Tetris", "t2")]}
        mapping, stats, _ = build(catalog, ["Tetris"])
        self.assertEqual(mapping, {})
        self.assertEqual((stats.ambiguous, stats.none), (1, 0))

    def test_the_main_game_wins_over_editions_bundles_and_dlc(self):
        catalog = {"Doom": [
            game(1, "Doom", "bundle", kind=3), game(2, "Doom", "main", kind=0),
            game(3, "Doom", "dlc", kind=1), game(4, "Doom", "remake", kind=8)]}
        mapping, _, _ = build(catalog, ["Doom"])
        self.assertEqual(mapping, {"Doom": "main"})

    def test_without_a_main_game_one_remake_is_taken_but_dlc_alone_is_not(self):
        catalog = {
            "Alpha": [game(1, "Alpha", "rem", kind=8), game(2, "Alpha", "dlc", kind=1)],
            "Beta": [game(3, "Beta", "dlc", kind=1), game(4, "Beta", "bun", kind=3)],
        }
        mapping, stats, _ = build(catalog, ["Alpha", "Beta"])
        self.assertEqual(mapping, {"Alpha": "rem"})
        self.assertEqual(stats.none, 1)

    def test_a_match_without_a_cover_or_with_an_odd_image_id_is_no_match(self):
        catalog = {"Bare": [game(1, "Bare", None)], "Odd": [game(2, "Odd", "../x")]}
        mapping, stats, _ = build(catalog, ["Bare", "Odd"])
        self.assertEqual((mapping, stats.none), ({}, 2))

    def test_titles_are_the_names_the_app_looks_up(self):
        # The app names a listed world by its game name, or by its id when that is empty (community.rs).
        self.assertEqual(covers.collect_titles(
            {"games": [{"game": "A"}, {"game": ""}]},
            {"meta": {"x": {"game": "B"}, "y": {"game": "  "}, "z": {}, "w": {"game": "A"},
                      "m": {"game": "Manual_Foo_Bar"}}}), ["A", "B", "Manual_Foo_Bar", "y", "z"])

    def test_an_override_names_a_title_the_list_does_not(self):
        # An installed world is named by Archipelago, which can differ from the list; its override still lands.
        titles = covers.collect_titles({"games": []}, {"meta": {"talos": {}}}, {"The Talos Principle": 5, "Gone": None})
        self.assertEqual(titles, ["The Talos Principle", "talos"])

    def test_a_manual_world_is_searched_and_matched_by_its_title(self):
        self.assertEqual(covers.search_title("Manual_PowerwashSimulator_hallojasper"), "Powerwash Simulator")
        self.assertEqual(covers.search_title("Manual_Goldeneye007_VincentsSin"), "Goldeneye 007")
        self.assertEqual(covers.search_title("Manual_Super_Mario_Bros_author"), "Super Mario Bros")
        self.assertEqual(covers.search_title("Hades (Steam)"), "Hades")
        catalog = {"Powerwash Simulator": [game(1, "PowerWash Simulator", "pw1")],
                   "Tearsofthe Kingdom": [game(2, "The Legend of Zelda: Tears of the Kingdom", "totk")]}
        mapping, _, _ = build(catalog, ["Manual_PowerwashSimulator_hallojasper", "Manual_TearsoftheKingdom_JD"])
        self.assertEqual(mapping, {"Manual_PowerwashSimulator_hallojasper": "pw1"})


class Overrides(unittest.TestCase):
    def test_an_override_id_wins_over_the_search(self):
        catalog = {"Doom": [game(2, "Doom", "wrong")]}
        mapping, stats, igdb = build(catalog, ["Doom"], {"Doom": 77}, by_id={77: game(77, "Doom (1993)", "right")})
        self.assertEqual(mapping, {"Doom": "right"})
        self.assertEqual(stats.overridden, 1)
        self.assertFalse(any('search "Doom"' in q for q in igdb.queries), "an overridden game is not searched")

    def test_a_null_override_means_never_and_is_not_looked_up(self):
        catalog = {"SMZ3": [game(1, "SMZ3", "smz")]}
        mapping, stats, igdb = build(catalog, ["SMZ3"], {"SMZ3": None})
        self.assertEqual(mapping, {})
        self.assertEqual(igdb.queries, [])
        self.assertEqual(stats.overridden, 1)

    def test_the_bundled_overrides_file_is_game_ids_or_never(self):
        overrides = covers.load_overrides(covers.OVERRIDES)
        self.assertIsNone(overrides["SMZ3"])
        for name, game_id in overrides.items():
            self.assertTrue(game_id is None or (isinstance(game_id, int) and game_id > 0), name)


class Requests(unittest.TestCase):
    def test_requests_never_exceed_four_per_second(self):
        titles = [f"Game {i}" for i in range(125)]   # one request each
        catalog = {t: [game(i, t, f"id{i}")] for i, t in enumerate(titles)}
        mapping, _, igdb = build(catalog, titles)
        self.assertEqual(len(mapping), 125)
        times = igdb.query_times
        self.assertEqual(len(times), 125)
        for a, b in zip(times, times[4:]):
            self.assertGreaterEqual(b - a, 1.0, "five requests inside one second")

    def test_a_429_waits_and_retries(self):
        clock = Clock()
        igdb = FakeIgdb(clock, {"A": [game(1, "A", "aa")]})
        igdb.throttle_first = 2
        client = covers.Igdb("id", "secret", igdb, clock=clock, sleep=clock.sleep)
        mapping, _ = covers.build(client, ["A"], {})
        self.assertEqual(mapping, {"A": "aa"})

    def test_a_passing_server_error_waits_and_retries(self):
        clock = Clock()
        igdb = FakeIgdb(clock, {"A": [game(1, "A", "aa")]})
        igdb.throttle_first, igdb.throttle_status = 2, 504
        client = covers.Igdb("id", "secret", igdb, clock=clock, sleep=clock.sleep)
        mapping, _ = covers.build(client, ["A"], {})
        self.assertEqual(mapping, {"A": "aa"})

    def test_a_title_with_quotes_stays_inside_its_string(self):
        title = 'He said "hi" \\ there'
        _, _, igdb = build({title: [game(1, title, "q1")]}, [title])
        self.assertIn("search " + json.dumps(title) + ";", igdb.queries[0])

    def test_credentials_go_in_the_body_and_headers_not_a_url(self):
        _, _, igdb = build({"A": [game(1, "A", "aa")]}, ["A"])
        self.assertEqual(igdb.headers[0]["Client-ID"], "id")
        self.assertEqual(igdb.headers[0]["Authorization"], "Bearer tok")


class Debug(unittest.TestCase):
    def test_debug_prints_results_and_the_verdict_but_no_credentials(self):
        clock = Clock()
        igdb = FakeIgdb(clock, {"Doom": [game(2, "Doom", "main"), game(3, "Doom", "dlc", kind=1)]})
        client = covers.Igdb("id", SECRET, igdb, clock=clock, sleep=clock.sleep)
        out = io.StringIO()
        covers.debug_search(client, "Doom", out)
        text = out.getvalue()
        self.assertIn("'Doom' id=2 game_type=0 cover='main'", text)
        self.assertIn("2 results; verdict: ('match', 'main')", text)
        self.assertNotIn(SECRET, text)
        self.assertNotIn("tok", text)

    def test_debug_shows_the_year_and_platforms_that_tell_same_named_games_apart(self):
        clock = Clock()
        doom = {**game(2, "Doom", "main"), "first_release_date": 755222400, "platforms": [{"abbreviation": "PC"}]}
        igdb = FakeIgdb(clock, {"Doom": [doom]})
        out = io.StringIO()
        covers.debug_search(covers.Igdb("id", SECRET, igdb, clock=clock, sleep=clock.sleep), "Doom", out)
        self.assertIn("cover='main' 1993 PC", out.getvalue())


    def test_ids_describes_each_game_by_id_so_an_override_can_be_checked(self):
        clock = Clock()
        igdb = FakeIgdb(clock, by_id={7: {**game(7, "Seven", "s7"), "first_release_date": 755222400}})
        out = io.StringIO()
        covers.describe_ids(covers.Igdb("id", SECRET, igdb, clock=clock, sleep=clock.sleep), [7, 8], out)
        self.assertEqual(out.getvalue(), "'Seven' id=7 game_type=0 cover='s7' 1993 \n8: no such game\n")


class Missing(unittest.TestCase):
    def test_missing_lists_titles_with_neither_a_cover_nor_an_override(self):
        titles = ["Covered", "Never", "Pinned", "Bare B", "Bare A"]
        self.assertEqual(covers.missing(titles, {"Covered": "x"}, {"Never": None, "Pinned": 5}), ["Bare A", "Bare B"])


class Running(unittest.TestCase):
    def run_it(self, env, catalog=None, titles=("A", "B")):
        clock = Clock()
        out = Path(tempfile.mkdtemp()) / "covers.json"
        log = io.StringIO()
        code = covers.run(env, list(titles), {}, out, FakeIgdb(clock, catalog), clock, clock.sleep, log)
        return code, out, log.getvalue()

    def test_a_missing_key_is_named_and_nothing_is_written(self):
        code, out, log = self.run_it({"IGDB_CLIENT_ID": "x"})
        self.assertEqual(code, 1)
        self.assertIn("IGDB_CLIENT_SECRET", log)
        self.assertFalse(out.exists())
        code, _, log = self.run_it({})
        self.assertIn("IGDB_CLIENT_ID", log)
        self.assertIn("IGDB_CLIENT_SECRET", log)

    def test_output_is_sorted_one_entry_per_line_and_the_same_every_run(self):
        catalog = {"B": [game(2, "B", "bb")], "A": [game(1, "A", "aa")]}
        code, out, log = self.run_it(ENV, catalog)
        self.assertEqual(code, 0)
        text = out.read_text(encoding="utf-8")
        self.assertEqual(text, '{\n  "A": "aa",\n  "B": "bb"\n}\n')
        code2, out2, _ = self.run_it(ENV, catalog, titles=("B", "A"))
        self.assertEqual(out2.read_text(encoding="utf-8"), text)
        self.assertNotIn(SECRET, log + text)
        for word in ("looked up", "matched", "ambiguous", "no match", "no IGDB results"):
            self.assertIn(word, log)

    def test_an_empty_result_is_an_empty_object(self):
        _, out, _ = self.run_it(ENV, {})
        self.assertEqual(out.read_text(encoding="utf-8"), "{}\n")


if __name__ == "__main__":
    unittest.main()
