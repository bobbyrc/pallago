import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from fuse import fuse, FuseError

C_SRC = "int f(void) { return 0; }\n"
MACOS_TOOLS = shutil.which("lipo") is not None and shutil.which("cc") is not None


def build_dylib(path: Path, arch: str) -> None:
    src = path.parent / f"{path.name}.c"
    src.write_text(C_SRC)
    subprocess.check_call(["cc", "-arch", arch, "-dynamiclib", str(src), "-o", str(path)])


def archs(path: Path) -> set[bytes]:
    return set(subprocess.check_output(["lipo", "-archs", str(path)]).split())


class FuseTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        self.arm = self.root / "arm64"
        self.x86 = self.root / "x86_64"
        self.out = self.root / "out"
        self.arm.mkdir()
        self.x86.mkdir()

    def tearDown(self):
        self._tmp.cleanup()

    @unittest.skipUnless(MACOS_TOOLS, "needs macOS lipo and cc")
    def test_thin_pair_becomes_universal(self):
        build_dylib(self.arm / "lib.dylib", "arm64")
        build_dylib(self.x86 / "lib.dylib", "x86_64")
        fuse(self.arm, self.x86, self.out)
        self.assertEqual(archs(self.out / "lib.dylib"), {b"x86_64", b"arm64"})

    @unittest.skipUnless(MACOS_TOOLS, "needs macOS lipo and cc")
    def test_already_universal_is_copied(self):
        parts = self.root / "parts"
        parts.mkdir()
        build_dylib(parts / "a.dylib", "arm64")
        build_dylib(parts / "b.dylib", "x86_64")
        subprocess.check_call(["lipo", "-create", str(parts / "a.dylib"), str(parts / "b.dylib"), "-output", str(self.arm / "fat.dylib")])
        shutil.copy2(self.arm / "fat.dylib", self.x86 / "fat.dylib")
        fuse(self.arm, self.x86, self.out)
        self.assertEqual((self.out / "fat.dylib").read_bytes(), (self.arm / "fat.dylib").read_bytes())

    def test_identical_text_copied_and_symlink_kept(self):
        for side in (self.arm, self.x86):
            (side / "same.txt").write_text("hello\n")
            os.symlink("same.txt", side / "link")
        fuse(self.arm, self.x86, self.out)
        self.assertEqual((self.out / "same.txt").read_text(), "hello\n")
        self.assertEqual(os.readlink(self.out / "link"), "same.txt")

    def test_executable_mode_is_kept(self):
        for side in (self.arm, self.x86):
            (side / "run.sh").write_text("#!/bin/sh\n")
            os.chmod(side / "run.sh", 0o755)
        fuse(self.arm, self.x86, self.out)
        self.assertTrue(os.access(self.out / "run.sh", os.X_OK))

    def test_one_sided_file_raises(self):
        (self.arm / "only.txt").write_text("x")
        with self.assertRaisesRegex(FuseError, "only.txt"):
            fuse(self.arm, self.x86, self.out)

    def test_differing_text_raises(self):
        (self.arm / "conf.txt").write_text("a")
        (self.x86 / "conf.txt").write_text("b")
        with self.assertRaisesRegex(FuseError, "conf.txt"):
            fuse(self.arm, self.x86, self.out)

    def test_allowlisted_difference_takes_arm64(self):
        rel = "lib/python3.13/_sysconfigdata__darwin_darwin.py"
        for side, body in ((self.arm, "arm"), (self.x86, "x86")):
            (side / rel).parent.mkdir(parents=True, exist_ok=True)
            (side / rel).write_text(body)
        changed = fuse(self.arm, self.x86, self.out)
        self.assertEqual(changed, [rel])
        self.assertEqual((self.out / rel).read_text(), "arm")

    def test_nonempty_out_raises(self):
        for side in (self.arm, self.x86):
            (side / "a.txt").write_text("same\n")
        self.out.mkdir()
        (self.out / "junk").write_text("x")
        with self.assertRaises(FuseError):
            fuse(self.arm, self.x86, self.out)


if __name__ == "__main__":
    unittest.main()
