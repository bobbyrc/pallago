import os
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
                b"kivymd>=1\nwebsockets>=13\r\n")
        self.assertEqual(dev.filter_requirements(data), b"kivy-foo\nwebsockets>=13\r\n")


# snes-sni: requests came only through Kivy, which pallago skips; the Super Metroid world imports it.
class RuntimeRequirements(unittest.TestCase):
    def test_adds_the_pinned_requests_after_the_filtered_list(self):
        pins = {"REQUESTS_VERSION": "2.34.2"}
        self.assertEqual(dev.runtime_requirements(b"kivy>=2\nwebsockets>=13", pins),
                         b"websockets>=13\nrequests==2.34.2\n")
        self.assertEqual(dev.runtime_requirements(b"websockets>=13\r\n", pins),
                         b"websockets>=13\r\nrequests==2.34.2\n")

    def test_the_pins_file_names_requests(self):
        self.assertRegex(dev.read_pins(dev.HELPER / "pins.env")["REQUESTS_VERSION"], r"^\d+\.\d+\.\d+$")


class VenvPython(unittest.TestCase):
    def test_windows_layout(self):
        # PurePosixPath: a real Path would be built as WindowsPath while os.name is patched, and fail on macOS.
        with mock.patch.object(dev.os, "name", "nt"):
            self.assertEqual(dev.venv_python(PurePosixPath("d")).parts[-3:], ("venv", "Scripts", "python.exe"))

    def test_current_os_layout(self):
        expected = ("venv", "Scripts", "python.exe") if os.name == "nt" else ("venv", "bin", "python")
        self.assertEqual(dev.venv_python(Path("d")).parts[-len(expected):], expected)


if __name__ == "__main__":
    unittest.main()
