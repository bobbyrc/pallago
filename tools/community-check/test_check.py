"""The host stage's picking and verification, against the fixture community.rs's own tests use. No network, no
Podman: run with `python3 -m unittest` in this folder."""
import hashlib
import io
import json
import tempfile
import unittest
import zipfile
from pathlib import Path

import check

INDEX = (check.REPO / "desktop/crates/pallago-core/src/community-index.json").read_bytes()


def world_zip(package: str, manifest: str | None = None, extra: tuple[str, ...] = ()) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr(f"{package}/__init__.py", "# a world\n")
        if manifest is not None:
            z.writestr(f"{package}/archipelago.json", manifest)
        for name in extra:
            z.writestr(name, "")
    return buf.getvalue()


def release(data: bytes, version: str = "1.0.0") -> dict:
    return {"id": "tiny", "game": "Tiny", "version": version, "after_dark": False, "unready": False,
            "url": f"https://github.com/o/tiny/releases/download/v{version}/tiny.apworld", "size": len(data),
            "sha256": hashlib.sha256(data).hexdigest(), "repo": "o/tiny", "older": []}


class FakeGet:
    def __init__(self, answers: dict[str, bytes]):
        self.answers, self.asked = answers, []

    def __call__(self, url, limit):
        self.asked.append(url)
        return (200, self.answers[url]) if url in self.answers else (404, b"")


class Picking(unittest.TestCase):
    def test_versions_order_by_their_numbers(self):
        self.assertGreater(check.version_key("1.2.10"), check.version_key("1.2.9"))
        self.assertEqual(check.version_key("v1.0"), check.version_key("1"))
        self.assertEqual(check.version_key("0.3.1b0"), [0, 3, 1])
        self.assertEqual(check.version_key("0.0.0+main"), [])
        self.assertTrue(check.compatible(check.version_key("0.6.9"), "0.6.6", "0.6.99"))
        self.assertFalse(check.compatible(check.version_key("0.6.9"), None, "0.6.4"))
        self.assertFalse(check.compatible(check.version_key("0.6.9"), "0.7.0", None))

    def test_picks_what_community_rs_picks(self):
        listed = check.releases(INDEX, "0.6.9")
        ids = {r["id"]: r for r in listed}
        sburb = ids["sburbelago"]
        self.assertEqual((sburb["version"], sburb["game"], sburb["repo"], sburb["size"]),
                         ("2.1.0", "SBURBelago", "SephDB/SBURBelago", 4015))
        older = [r["version"] for r in sburb["older"]]
        self.assertEqual(len(older), check.OLDER_TRIED)
        keys = [check.version_key(v) for v in [sburb["version"], *older]]
        self.assertEqual(keys, sorted(keys, reverse=True))
        self.assertEqual(ids["timerifters"]["version"], "1.0.13")
        self.assertEqual((ids["ss2"]["version"], ids["ss2"]["repo"]), ("0.3.1b0", "Partatio/SS2-Apworld"))
        self.assertTrue(ids["mgs"]["after_dark"])
        self.assertTrue(ids["arzette"]["unready"])
        self.assertNotIn("superhot_mcd", ids)  # prereleases only
        self.assertNotIn("options_select", ids)  # only up to Archipelago 0.6.4
        games = [r["game"] for r in listed]
        self.assertEqual(games, sorted(games, key=str.lower))
        old = {r["id"]: r["version"] for r in check.releases(INDEX, "0.6.4")}
        self.assertNotIn("sburbelago", old)
        self.assertEqual(old["options_select"], "0.1.0")

    def test_entries_without_a_hash_or_in_another_shape_are_skipped(self):
        def entry(id, hash, created=None):
            return {"world": f"https://github.com/o/{id}/releases/download/v1/{id}.apworld", "size": 10,
                    "hash_sha256": hash, "metadata": {"id": id, "world_version": "1.0.0", "created_at": created}}
        index = {"meta": {}, "worlds": [entry("good", "AB" * 32), entry("unhashed", None, "2026-01-01"),
                                        {"world": 5, "metadata": "odd"}]}
        listed = check.releases(json.dumps(index).encode(), "0.6.9")
        self.assertEqual([r["id"] for r in listed], ["good"])
        self.assertEqual(listed[0]["sha256"], "ab" * 32)
        with self.assertRaises(ValueError):
            check.releases(b"{ not json", "0.6.9")

    def test_only_github_release_urls_and_hosts(self):
        self.assertEqual(check.release_repo("https://github.com/o/r/releases/download/v1/x.apworld"), "o/r")
        for bad in ["http://github.com/o/r/releases/download/v1/x.apworld",
                    "https://codeberg.org/o/r/releases/download/v1/x.apworld",
                    "https://github.com.evil.example/o/r/releases/download/v1/x.apworld",
                    "https://github.com/o/r/archive/main.zip",
                    "https://github.com/o/r/releases/download/../x.apworld"]:
            self.assertIsNone(check.release_repo(bad), bad)
        self.assertTrue(check.redirect_allowed("https://release-assets.githubusercontent.com/a?b=c"))
        self.assertFalse(check.redirect_allowed("http://release-assets.githubusercontent.com/a"))
        self.assertFalse(check.redirect_allowed("https://raw.githubusercontent.com/a"))


class Verifying(unittest.TestCase):
    def test_downloads_only_what_the_list_promised(self):
        data = world_zip("tiny")
        good = release(data)
        get = FakeGet({good["url"]: data})
        self.assertEqual(check.download(get, good)["bytes"], data)
        for wrong in ({**good, "sha256": "0" * 64}, {**good, "size": good["size"] + 1}):
            with self.assertRaises(check.Mismatch):
                check.download(get, wrong)
        with self.assertRaisesRegex(check.Refused, "HTTP 404"):
            check.download(get, {**good, "url": good["url"] + "x"})
        with self.assertRaisesRegex(check.Refused, "GitHub"):
            check.download(get, {**good, "url": "https://codeberg.org/o/r/releases/download/v1/t.apworld"})
        with self.assertRaisesRegex(check.Refused, "too big"):
            check.download(get, {**good, "url": good["url"] + "y", "size": check.MAX_WORLD_SIZE + 1})
        self.assertEqual(len(get.asked), 4)  # the non-GitHub and too-big ones were never fetched

    def test_a_changed_newest_file_falls_back_to_the_newest_older_one_that_matches(self):
        files = [world_zip("tiny", json.dumps({"world_version": v})) for v in ("3.0.0", "2.0.0", "1.0.0")]
        newest = release(files[0], "3.0.0")
        newest["older"] = [release(files[1], "2.0.0"), release(files[2], "1.0.0")]
        changed = b"changed after it was listed"
        get = FakeGet({newest["url"]: changed, newest["older"][0]["url"]: b"changed too",
                       newest["older"][1]["url"]: files[2]})
        got = check.download(get, newest)
        self.assertEqual((got["bytes"], got["version"]), (files[2], "1.0.0"))
        self.assertEqual(got["changed"], {"sha256": hashlib.sha256(changed).hexdigest(), "size": len(changed)})
        get.answers[newest["older"][1]["url"]] = b"all changed"
        with self.assertRaises(check.Mismatch):
            check.download(get, newest)
        del get.answers[newest["older"][0]["url"]]  # a failed older download stops the search, as in pallago
        with self.assertRaisesRegex(check.Refused, "HTTP 404"):
            check.download(get, newest)

    def test_inspect_reads_the_package_and_manifest_like_community_rs(self):
        with tempfile.TemporaryDirectory() as d:
            def inspect(data):
                path = Path(d) / "w.apworld"
                path.write_bytes(data)
                return check.inspect(path)
            self.assertEqual(inspect(world_zip("tiny", '{"game": " Tiny ", "world_version": "1.2"}')),
                             {"package": "tiny", "game": "Tiny", "version": "1.2"})
            self.assertEqual(inspect(world_zip("tiny", "not json", ("__MACOSX/x",)))["game"], None)
            for bad in (b"not a zip", world_zip("tiny", extra=("other/x.py",)), world_zip("my-world"),
                        world_zip("_tiny")):
                with self.assertRaises(ValueError):
                    inspect(bad)

    def test_scan_imports_tells_load_time_imports_from_the_rest(self):
        files = {
            "w/world.py": "import psutil\nfrom google.protobuf import message\nclass W:\n    import yarl\n",
            "w/options.py": "try:\n    import nest_asyncio\nexcept ImportError:\n    pass\n",
            "w/client.py": "import aiohttp\nimport portpicker\n",
            "w/rules.py": "import attr\n",  # nothing imports it at load
            "w/__init__.py": "from .world import W\nfrom . import options\nimport loguru\nimport vendored.lib\n"
                             "def launch():\n    from .client import main\n",
            "w/vendored/__init__.py": "",
            "w/vendored/lib.py": "import multidict\n",  # on sys.path, imported by its plain name
            "w/broken.py": "def (:\n",
        }
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "w.apworld"
            with zipfile.ZipFile(path, "w") as z:
                for name, text in files.items():
                    z.writestr(name, text)
            self.assertEqual(check.scan_imports(path, "w"), {
                "load": ["google.protobuf", "loguru", "multidict", "psutil", "yarl"], "guarded": ["nest_asyncio"],
                "elsewhere": ["aiohttp", "attr", "portpicker"]})

    def test_host_stage_records_a_mismatch_and_the_package(self):
        data = world_zip("tiny")
        with tempfile.TemporaryDirectory() as d:
            rec = check.host_stage(release(data), Path(d) / "a", FakeGet({release(data)["url"]: data}))
            self.assertEqual(rec["stages"], {"download": {"status": "ok"}, "install": {"status": "ok"}})
            self.assertTrue((Path(d) / "a/in/tiny.apworld").is_file())
            rec = check.host_stage({**release(data), "sha256": "0" * 64}, Path(d) / "b",
                                   FakeGet({release(data)["url"]: data}))
            self.assertEqual(rec["stages"]["download"]["status"], "failed")
            self.assertEqual(rec["mismatch"]["size"], len(data))


class Classifying(unittest.TestCase):
    def test_the_first_failed_stage_decides_the_class(self):
        def world(**stages):
            return {"package": "w", "stages": {k: dict(zip(("status", "error"), v)) for k, v in stages.items()}}
        ok = ("ok", "")
        self.assertIsNone(check.classify(world(load=ok, tracker=("unavailable: no_adapter", "no_adapter: W"))))
        self.assertEqual(check.classify(world(load=("failed", "No module named 'dolphin_memory_engine'"))),
                         ("load", "c", "needs a package pallago leaves out of its runtime"))
        self.assertEqual(check.classify(world(load=("failed", "ImportError: cannot import name 'RegionType' from "
                                                               "'BaseClasses' (/x)")))[1], "b")
        self.assertEqual(check.classify(world(load=ok, generate=("failed", "Couldn't create the game: No more spots "
                                                                           "to place 3 items.")))[1], "a")
        self.assertEqual(check.classify(world(load=("failed", "Archipelago didn't load this file.")), {"w"})[1], "c")
        self.assertEqual(check.classify(world(generate=("timed out", "")))[2], "timed out")
        self.assertEqual(check.classify(world(load=("failed", "something new")))[1], "?")


if __name__ == "__main__":
    unittest.main()
