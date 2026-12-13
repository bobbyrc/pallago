import contextlib
import hashlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
import zipfile

import play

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
                                "base_checksum": "605b89b67018abcea91e693a4dd25be3", "result_file_ending": ".gba"})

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

    def test_bad_usage(self):
        code, out = self.run_main("frobnicate")
        self.assertEqual(code, 1)
        self.assertIn("usage", out["error"])


if __name__ == "__main__":
    unittest.main()
