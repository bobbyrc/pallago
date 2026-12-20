"""Emerald comparison (the gate for the Automatic tier) and the helper process. Run via helper/test.sh."""
import json
import os
import random
import subprocess
import sys
import tempfile
import threading
import time
import unittest

import yaml

sys.argv = ["x"]
import Generate  # noqa: E402
import Main  # noqa: E402
from BaseClasses import CollectionState  # noqa: E402

from availability_helper import Session  # noqa: E402

GAME = "Pokemon Emerald"
EXTRA = ("free_fly_location_id", "hm_requirements", "world_version")
HELPER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "availability_helper.py")
AP_DIR = os.getcwd()


def read_stdout(proc, timeout=120):
    """Return (first line, whole stdout, seconds until the first line). Never readline() then communicate():
    readline() buffers ahead and communicate() reads the raw fd, silently dropping the buffered lines."""
    t = time.perf_counter()
    killer = threading.Timer(timeout, proc.kill)  # a hung helper fails the test instead of hanging the suite
    killer.start()
    try:
        first = proc.stdout.readline()
        first_reply = time.perf_counter() - t
        out = first + proc.stdout.read()
        proc.wait()
    finally:
        killer.cancel()
    return first, out, first_reply


def generate(options: dict, seed: int):
    d = tempfile.mkdtemp()
    with open(d + "/p.yaml", "w") as f:
        yaml.dump({"name": "P", "game": GAME, GAME: options}, f)
    sys.argv = ["x", "--player_files_path", d, "--skip_output", "--seed", str(seed)]
    args, seed = Generate.main()
    return Main.main(args, seed)


def reachable(mw, item_names):
    state = CollectionState(mw)
    for n in item_names:
        state.collect(mw.worlds[1].create_item(n), True)
    events = [loc for loc in mw.get_locations(1) if loc.address is None]
    state.sweep_for_advancements(locations=events)
    return {loc.name for loc in mw.get_reachable_locations(state, 1) if loc.address is not None}


def slot_data_of(truth):
    # Through JSON, as the server delivers it: sets become lists.
    return json.loads(json.dumps(truth.worlds[1].fill_slot_data(), default=list))


class EmeraldComparison(unittest.TestCase):
    def test_rebuilt_availability_matches_generation(self):
        rng = random.Random(3)
        default_sd = generate({}, 1).worlds[1].fill_slot_data()
        scalar_keys = [k for k, v in default_sd.items() if k not in EXTRA and not isinstance(v, (list, set, dict))]
        t0, compared = time.perf_counter(), []
        randomised = []
        for seed in range(100, 121):
            if seed > 100 and len(randomised) == 3:
                break
            opts = {} if seed == 100 else {**{k: "random" for k in scalar_keys}, "hm_requirements": "random"}
            try:
                truth = generate(opts, seed)
            except Exception as exc:  # random options can be an invalid combination; the spike skipped these too
                print(f"\nseed {seed}: truth generation failed ({type(exc).__name__}), skipped", file=sys.stderr)
                continue
            compared.append(seed)
            if seed > 100:
                randomised.append(seed)
            locs = [l for l in truth.get_locations(1) if l.address is not None]
            ids = [l.address for l in locs]
            s = Session(GAME, 1, "P", 0, slot_data_of(truth), ids)
            rebuilt = {l.address for l in s.core.multiworld.get_locations(s.core.player_id) if l.address is not None}
            self.assertEqual(rebuilt, set(ids), f"seed {seed}: location set differs")
            by_name = {l.name: l.address for l in locs}
            w = truth.worlds[1]
            pool = sorted({i.name for i in truth.itempool if i.advancement} |
                          {l.item.name for l in locs if l.item and l.item.advancement and l.item.code})
            for _ in range(20):
                names = rng.sample(pool, rng.randint(0, len(pool)))
                got = set(s.available([[w.item_name_to_id[n], -1, 1, 1] for n in names]))
                want = {by_name[n] for n in reachable(truth, names)}
                self.assertEqual(got, want, f"seed {seed}, {len(names)} items, diff sample {sorted(got ^ want)[:10]}")
        self.assertIn(100, compared)
        self.assertEqual(len(randomised), 3, f"compared {compared}")
        print(f"\ncompared seeds {compared}; comparison runtime: {time.perf_counter() - t0:.1f}s", file=sys.stderr)


class ReadStdoutTests(unittest.TestCase):
    def test_keeps_every_line_when_the_child_prints_them_at_once(self):
        for _ in range(20):
            proc = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdout.write('a\\nb\\n')"],
                                    stdout=subprocess.PIPE, text=True)
            first, out, _ = read_stdout(proc)
            self.assertEqual((first, out), ("a\n", "a\nb\n"))

    def test_kills_a_hung_child_at_the_timeout(self):
        proc = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"], stdout=subprocess.PIPE, text=True)
        _, out, _ = read_stdout(proc, timeout=0.5)
        self.assertEqual(out, "")
        self.assertNotEqual(proc.returncode, 0)


class HelperProcess(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        truth = generate({}, 100)
        cls.w = truth.worlds[1]
        cls.sd = slot_data_of(truth)
        cls.locs = [l.address for l in truth.get_locations(1) if l.address is not None]

    def run_helper(self, lines, env=None, cwd=None):
        env = {**os.environ, "SKIP_REQUIREMENTS_UPDATE": "1", "PYTHONPATH": AP_DIR, **(env or {})}
        t = time.perf_counter()
        err = tempfile.TemporaryFile(mode="w+")  # a file, not a pipe: noisy stderr must never block the helper
        proc = subprocess.Popen([sys.executable, HELPER], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=err, text=True, cwd=cwd or AP_DIR, env=env)
        proc.stdin.write("".join(lines))
        proc.stdin.close()
        _, stdout, self.first_reply = read_stdout(proc)
        err.seek(0)
        stderr = err.read()
        err.close()
        self.elapsed = time.perf_counter() - t
        p = subprocess.CompletedProcess(proc.args, proc.returncode, stdout, stderr)
        return p, [json.loads(l) for l in p.stdout.splitlines()]

    def start(self, game, slot_name="P"):
        return json.dumps({"cmd": "start", "game": game, "slot": 1, "slot_data": self.sd, "slot_name": slot_name,
                           "team": 0, "locations": self.locs}) + "\n"

    def items(self, ids):
        return json.dumps({"cmd": "items", "items": [[i, -1, 1, 1] for i in ids]}) + "\n"

    def test_start_then_items_replies_available_and_stdout_stays_clean(self):
        cut, badge = self.w.item_name_to_id["HM01 Cut"], self.w.item_name_to_id["Stone Badge"]
        p, out = self.run_helper([self.start(GAME), self.items([]), "not json\n", self.items([cut, badge])])
        self.assertEqual(p.returncode, 0, p.stderr[-2000:])
        self.assertEqual(len(out), 2)
        self.assertTrue(all(o["event"] == "available" for o in out), out)
        first, second = set(out[0]["locations"]), set(out[1]["locations"])
        self.assertTrue(first <= second <= set(self.locs))
        self.assertGreater(len(first), 0)
        print(f"\nhelper process total time (start+2 items): {self.elapsed:.1f}s, first reply {self.first_reply:.1f}s", file=sys.stderr)

    def test_user_dir_receives_archipelago_writes(self):
        user_dir, started = tempfile.mkdtemp(), time.time()
        p, out = self.run_helper([self.start(GAME), self.items([])],
                                 env={"PALLAGO_AP_USER_DIR": user_dir}, cwd=user_dir)
        self.assertEqual(p.returncode, 0, p.stderr[-2000:])
        self.assertEqual([o["event"] for o in out], ["available"])
        self.assertTrue(os.path.exists(os.path.join(user_dir, "host.yaml")))
        self.assertTrue(os.path.isdir(os.path.join(user_dir, "Players")))
        self.assertTrue(os.path.isdir(os.path.join(user_dir, "data")))
        touched = []
        for root, dirs, files in os.walk(AP_DIR):
            dirs[:] = [d for d in dirs if d != "__pycache__"]
            touched += [os.path.join(root, f) for f in files if os.path.getmtime(os.path.join(root, f)) >= started]
        self.assertEqual(touched, [])

    def test_items_without_items_field_is_ignored(self):
        p, out = self.run_helper([self.start(GAME), '{"cmd":"items"}\n', self.items([])])
        self.assertEqual(p.returncode, 0, p.stderr[-2000:])
        self.assertEqual([o["event"] for o in out], ["available"])

    def assert_unavailable(self, game, reason):
        p, out = self.run_helper([self.start(game)])
        self.assertEqual(p.returncode, 0)
        self.assertEqual(len(out), 1)
        self.assertEqual((out[0]["event"], out[0]["reason"]), ("unavailable", reason))

    def test_start_missing_field_replies_failed(self):
        msg = json.loads(self.start(GAME))
        del msg["locations"]
        p, out = self.run_helper([json.dumps(msg) + "\n"])
        self.assertEqual(p.returncode, 0)
        self.assertEqual(len(out), 1)
        self.assertEqual((out[0]["event"], out[0]["reason"]), ("unavailable", "failed"))
        self.assertIn("locations", out[0]["detail"])

    def test_game_without_adapter(self):
        self.assert_unavailable("Hollow Knight", "no_adapter")

    def test_game_that_opts_out(self):
        self.assert_unavailable("Sonic Adventure 2 Battle", "opted_out")

    def test_unknown_game(self):
        self.assert_unavailable("No Such Game", "unknown_game")

    def test_items_before_start_gets_no_reply_and_eof_exits(self):
        p, out = self.run_helper([self.items([])])
        self.assertEqual((p.returncode, p.stdout), (0, ""))


if __name__ == "__main__":
    unittest.main()
