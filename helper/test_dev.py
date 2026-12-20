import contextlib
import io
import os
import subprocess
import tempfile
import unittest
from pathlib import Path, PurePosixPath
from unittest import mock

import dev


class ReadPins(unittest.TestCase):
    def test_reads_keys_and_skips_comments_and_blank_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "pins.env"
            path.write_text("# a comment\n\nPYTHON_VERSION=3.13.18\nAP_COMMIT=e460ba5\n", encoding="utf-8")
            self.assertEqual(dev.read_pins(path), {"PYTHON_VERSION": "3.13.18", "AP_COMMIT": "e460ba5"})


class FilterRequirements(unittest.TestCase):
    def test_drops_skipped_packages_and_keeps_the_rest_byte_for_byte(self):
        data = (b"kivy>=2\nKivy==1\r\npymem; sys_platform=='win32'\nkivy-foo\n"
                b"kivymd>=1\nwebsockets>=13\r\nnest-asyncio >= 1.5.5\nfactorio-rcon-py==2.1.3\n")
        self.assertEqual(dev.filter_requirements(data), b"kivy-foo\nwebsockets>=13\r\n")

    # Community worlds import these when they load (attr: apgo, hitman_woa, portal2, yayarg; google.protobuf: dk64).
    def test_keeps_the_packages_community_worlds_import(self):
        data = b"protobuf==6.33.5\nattrs>=23\npsutil>=5\n"
        self.assertEqual(dev.filter_requirements(data), data)


def archipelago(tmp: str, files: dict[str, bytes]) -> Path:
    for name, data in files.items():
        (Path(tmp) / name).parent.mkdir(parents=True, exist_ok=True)
        (Path(tmp) / name).write_bytes(data)
    return Path(tmp)


class RuntimeRequirements(unittest.TestCase):
    PINS = {"REQUESTS_VERSION": "2.34.2", "LUPA_VERSION": "2.9", "ATTRS_VERSION": "26.1.0", "PSUTIL_VERSION": "7.2.2"}
    ADDED = b"requests==2.34.2\nlupa==2.9\nattrs==26.1.0\npsutil==7.2.2\n"

    # snes-sni: requests came only through Kivy, which pallago skips; the Super Metroid world imports it.
    def test_adds_the_pinned_requests_after_the_filtered_list(self):
        with tempfile.TemporaryDirectory() as tmp:
            ap = archipelago(tmp, {"requirements.txt": b"kivy>=2\nwebsockets>=13"})
            self.assertEqual(dev.runtime_requirements(ap, self.PINS),
                             b"websockets>=13\n\n" + self.ADDED)

    def test_includes_every_worlds_requirements_and_skips_client_only_packages(self):
        with tempfile.TemporaryDirectory() as tmp:
            ap = archipelago(tmp, {
                "requirements.txt": b"websockets>=13\r\n",
                "worlds/soe/requirements.txt": b"pyevermizer==0.50.1 \\\n  --hash=sha256:aa \\\n",
                "worlds/tww/requirements.txt": b"dolphin-memory-engine>=1.3.0\ncryptography>=45.0.7\n",
                "worlds/jakanddaxter/requirements.txt": b"PyMemoryEditor>=2.0.1\n",
                "worlds/_sc2common/requirements.txt": b"mpyq>=0.2.5\nportpicker>=1.5.2\naiohttp>=3.8.4\n"
                                                      b"loguru>=0.7.0\nprotobuf==6.33.5\n",
                "worlds/zillion/requirements.txt": b"zilliandomizer @ git+https://x/z@" + b"0" * 40 + b"#0.9.1\n",
            })
            self.assertEqual(dev.runtime_requirements(ap, self.PINS), (
                b"websockets>=13\n\n"
                b"protobuf==6.33.5\n\n"  # _sc2common: only protobuf stays
                b"\n\n"  # jakanddaxter: all skipped
                b"pyevermizer==0.50.1 \\\n  --hash=sha256:aa \\\n\n"  # the blank line ends the continuation
                b"cryptography>=45.0.7\n\n"
                b"zilliandomizer @ git+https://x/z@" + b"0" * 40 + b"#0.9.1\n\n" + self.ADDED))

    def test_the_pins_file_names_requests_attrs_and_psutil(self):
        pins = dev.read_pins(dev.HELPER / "pins.env")
        for key in ("REQUESTS_VERSION", "ATTRS_VERSION", "PSUTIL_VERSION"):
            self.assertRegex(pins[key], r"^\d+\.\d+\.\d+$", key)

    def test_the_pins_file_names_lupa_and_its_sdist_checksum(self):
        pins = dev.read_pins(dev.HELPER / "pins.env")
        self.assertRegex(pins["LUPA_VERSION"], r"^\d+\.\d+$")
        self.assertRegex(pins["LUPA_SDIST_SHA256"], r"^[0-9a-f]{64}$")


class NativeClient(unittest.TestCase):
    PINS = {k: f"v-{k}" for k in dev.SOECLIENT_PINS}

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name) / "soeclient"
        self.patch = Path(tmp.name) / "soeclient.patch"
        self.patch.write_bytes(b"patch one")
        for name, value in (("SOECLIENT_DIR", self.dir), ("SOECLIENT_PATCH", self.patch)):
            p = mock.patch.object(dev, name, value)
            p.start()
            self.addCleanup(p.stop)
        env = mock.patch.dict(os.environ)
        env.start()
        self.addCleanup(env.stop)
        os.environ.pop("CI", None)
        self.exe = self.dir / ("soeclient.exe" if os.name == "nt" else "soeclient")
        self.calls = []

    def fake_run(self, fail=False):
        def run(cmd, check):
            self.calls.append(cmd)
            if fail:
                raise subprocess.CalledProcessError(1, cmd)
            self.dir.mkdir(parents=True, exist_ok=True)
            self.exe.write_text("")
        return run

    def build(self, pins=None, skip=False, fail=False):
        err = io.StringIO()
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(err):
            dev.build_native_client(pins or self.PINS, skip, run=self.fake_run(fail))
        return out.getvalue(), err.getvalue()

    def test_builds_when_missing_then_skips_while_the_stamp_matches(self):
        self.build()
        self.assertEqual(len(self.calls), 1)
        self.assertTrue(self.calls[0][1].endswith("build_runtime.py") and self.calls[0][2] == "--soeclient-only")
        self.assertIn("up to date", self.build()[0])
        self.assertEqual(len(self.calls), 1)

    def test_rebuilds_when_a_pin_or_the_patch_changes_or_the_executable_is_gone(self):
        self.build()
        self.build({**self.PINS, "OPENSSL_VERSION": "new"})
        self.assertEqual(len(self.calls), 2)
        self.patch.write_bytes(b"patch two")
        self.build({**self.PINS, "OPENSSL_VERSION": "new"})
        self.assertEqual(len(self.calls), 3)
        self.exe.unlink()
        self.build({**self.PINS, "OPENSSL_VERSION": "new"})
        self.assertEqual(len(self.calls), 4)

    def test_a_failed_build_warns_leaves_no_stamp_and_does_not_raise(self):
        _, err = self.build(fail=True)
        self.assertIn("mise run setup", err)
        self.assertIn("Only Secret of Evermore", err)
        self.assertFalse((self.dir / ".built").exists())

    def test_the_flag_and_ci_skip_it_with_a_line_saying_why(self):
        out, _ = self.build(skip=True)
        self.assertIn("--no-native-client", out)
        os.environ["CI"] = "true"
        out, _ = self.build()
        self.assertIn("CI is set", out)
        self.assertEqual(self.calls, [])

    def test_an_empty_ci_does_not_skip(self):
        os.environ["CI"] = ""
        self.build()
        self.assertEqual(len(self.calls), 1)


class VenvPython(unittest.TestCase):
    def test_windows_layout(self):
        # PurePosixPath: a real Path would be built as WindowsPath while os.name is patched, and fail on macOS.
        with mock.patch.object(dev.os, "name", "nt"):
            self.assertEqual(dev.venv_python(PurePosixPath("d")).parts[-3:], ("venv", "Scripts", "python.exe"))

    def test_current_os_layout(self):
        expected = ("venv", "Scripts", "python.exe") if os.name == "nt" else ("venv", "bin", "python")
        self.assertEqual(dev.venv_python(Path("d")).parts[-len(expected):], expected)


class Git(unittest.TestCase):
    """dev.py's network git commands: three CI runs failed on one GitHub connection timeout."""

    def fake(self, *results):
        calls, sleeps = [], []
        replies = iter(results)

        def run(cmd, **kwargs):
            calls.append(cmd)
            code, err = next(replies)
            return subprocess.CompletedProcess(cmd, code, stderr=err)

        return calls, sleeps, run

    TIMEOUT = (128, "fatal: unable to access 'https://github.com/x/y.git/': Connection timed out\n")

    def test_a_network_failure_is_retried_with_a_growing_pause(self):
        calls, sleeps, run = self.fake(self.TIMEOUT, self.TIMEOUT, (0, ""))
        with contextlib.redirect_stderr(io.StringIO()):
            dev.git(["clone", "u", "d"], sleep=sleeps.append, run=run)
        self.assertEqual(len(calls), 3)
        self.assertEqual(sleeps, [5, 10])
        self.assertEqual(calls[0], ["git", *dev.GIT_NETWORK, "clone", "u", "d"])

    def test_it_gives_up_after_the_last_try(self):
        calls, sleeps, run = self.fake(*[self.TIMEOUT] * dev.GIT_TRIES)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(subprocess.CalledProcessError):
            dev.git(["clone", "u", "d"], sleep=sleeps.append, run=run)
        self.assertEqual(len(calls), dev.GIT_TRIES)
        self.assertEqual(sleeps, [5, 10, 15])

    def test_any_other_failure_is_not_retried(self):
        calls, sleeps, run = self.fake((128, "fatal: reference is not a tree: abc\n"))
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(subprocess.CalledProcessError):
            dev.git(["checkout", "abc"], sleep=sleeps.append, run=run)
        self.assertEqual((len(calls), sleeps), (1, []))

    def test_a_stalled_transfer_fails_instead_of_hanging(self):
        self.assertIn("http.lowSpeedLimit=1000", dev.GIT_NETWORK)
        self.assertIn("http.lowSpeedTime=60", dev.GIT_NETWORK)


if __name__ == "__main__":
    unittest.main()
