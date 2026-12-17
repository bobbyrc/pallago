import unittest
from pathlib import Path

import build_runtime

COMMIT = "96d9a20f8278cee64bb4db859fbd874e0f332d36"


class WheelGitRequirements(unittest.TestCase):
    def test_a_pinned_git_requirement_becomes_the_built_wheel_and_the_rest_stay(self):
        built = []

        def build(url, commit):
            built.append((url, commit))
            return Path("/w/zilliandomizer-0.9.1-py3-none-any.whl").absolute()

        data = (b"websockets>=13\r\n"
                b"zilliandomizer @ git+https://github.com/beauxq/zilliandomizer@" + COMMIT.encode() + b"#0.9.1\n"
                b"typing-extensions>=4.7, <5\n")
        wheel = Path("/w/zilliandomizer-0.9.1-py3-none-any.whl").absolute().as_uri()
        self.assertEqual(build_runtime.wheel_git_requirements(data, build),
                         b"websockets>=13\r\nzilliandomizer @ " + wheel.encode() + b"\ntyping-extensions>=4.7, <5\n")
        self.assertEqual(built, [("https://github.com/beauxq/zilliandomizer", COMMIT)])

    def test_a_git_requirement_without_a_full_commit_stops_the_build(self):
        for line in (b"z @ git+https://x/z@main\n", b"z @ git+https://x/z\n", b"z @ git+https://x/z@96d9a20\n"):
            with self.assertRaises(SystemExit, msg=line):
                build_runtime.wheel_git_requirements(line, lambda url, commit: Path("/never"))


class RealRequirements(unittest.TestCase):
    """The pinned Archipelago's per-game requirements, as dev.runtime_requirements reads them."""

    def setUp(self):
        ap = build_runtime.DEV / "Archipelago"
        if not (ap / "requirements.txt").exists():
            self.skipTest("needs helper/.dev (mise run setup)")
        self.data = build_runtime.dev.runtime_requirements(ap, build_runtime.dev.read_pins(
            build_runtime.ROOT / "helper" / "pins.env")).lower()

    def test_per_game_packages_are_in_and_client_only_ones_are_out(self):
        for name in (b"pyevermizer==", b"cryptography>=", b"zilliandomizer @ git+", b"maseya-z3pr==", b"xxtea=="):
            self.assertIn(name, self.data)
        for name in (b"pymem", b"pymemoryeditor", b"dolphin-memory-engine", b"mpyq", b"kivy"):
            self.assertNotIn(b"\n" + name, b"\n" + self.data)

    def test_its_only_git_requirement_is_zilliandomizer(self):
        built = []
        build_runtime.wheel_git_requirements(self.data, lambda url, commit: built.append(url) or Path("/w.whl").absolute())
        self.assertEqual(built, ["https://github.com/beauxq/zilliandomizer"])


if __name__ == "__main__":
    unittest.main()
