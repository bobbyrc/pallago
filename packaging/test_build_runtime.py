import hashlib
import io
import re
import tarfile
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

import build_runtime

PINS = build_runtime.dev.read_pins(build_runtime.ROOT / "helper" / "pins.env")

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


def tar_bytes(*members) -> bytes:
    """members: (name, bytes) for a file, (name, None, target) for a symlink."""
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tar:
        for name, data, *link in members:
            info = tarfile.TarInfo(name)
            if link:
                info.type, info.linkname = tarfile.SYMTYPE, link[0]
                tar.addfile(info)
            else:
                info.size, info.mode = len(data), 0o755
                tar.addfile(info, io.BytesIO(data))
    return buf.getvalue()


MAC_ARM = {"platform": "aarch64-apple-darwin"}


class PythonArchive(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(__import__("shutil").rmtree, self.tmp)
        self.good = tar_bytes(("python/bin/python3.13", b"#!fake"), ("python/bin/python3", None, "python3.13"))
        self.pins = {**PINS, build_runtime.sha_key(MAC_ARM): hashlib.sha256(self.good).hexdigest()}
        self.fetched = []

    def fetch(self, data):
        def fetch(url, dest):
            self.fetched.append(url)
            dest.write_bytes(data)
        return fetch

    def install(self, data, dest=None):
        dest = dest or self.tmp / "stage"
        build_runtime.install_python(self.pins, MAC_ARM, dest, self.tmp / "downloads", self.fetch(data))
        return dest

    def test_the_url_is_the_pinned_release_on_github(self):
        self.install(self.good)
        self.assertEqual(self.fetched, [
            f"https://github.com/astral-sh/python-build-standalone/releases/download/{PINS['PYTHON_BUILD']}/"
            f"cpython-{PINS['PYTHON_VERSION']}%2B{PINS['PYTHON_BUILD']}-aarch64-apple-darwin-install_only_stripped.tar.gz"])

    def test_a_matching_archive_unpacks_keeping_inside_symlinks(self):
        stage = self.install(self.good)
        self.assertEqual((stage / "python" / "bin" / "python3.13").read_bytes(), b"#!fake")
        self.assertEqual((stage / "python" / "bin" / "python3").readlink(), Path("python3.13"))

    def test_a_verified_archive_is_kept_and_not_downloaded_again(self):
        self.install(self.good)
        self.install(self.good, self.tmp / "again")
        self.assertEqual(len(self.fetched), 1)

    def test_a_checksum_mismatch_refuses_before_unpacking(self):
        bad = tar_bytes(("python/evil", b"x"))
        with self.assertRaises(SystemExit) as e:
            self.install(bad)
        msg = str(e.exception.code)
        for part in ("aarch64-apple-darwin", self.pins[build_runtime.sha_key(MAC_ARM)], hashlib.sha256(bad).hexdigest()):
            self.assertIn(part, msg)
        self.assertFalse((self.tmp / "stage").exists())
        self.assertEqual(list((self.tmp / "downloads").iterdir()), [])

    def test_entries_outside_the_destination_are_refused(self):
        for member in (("../escape", b"x"), ("/abs", b"x"), ("python/up", None, "../../out"),
                       ("python/abs", None, "/etc/passwd")):
            data = tar_bytes(member)
            self.pins[build_runtime.sha_key(MAC_ARM)] = hashlib.sha256(data).hexdigest()
            for old in (self.tmp / "downloads").glob("*"):
                old.unlink()
            with self.assertRaises(tarfile.FilterError, msg=member[0]):
                self.install(data, self.tmp / "s" / member[0].replace("/", "_"))
        self.assertFalse((self.tmp / "escape").exists())
        self.assertFalse(Path("/abs").exists())

    def test_only_github_release_hosts_are_followed(self):
        build_runtime.check_download_url("https://release-assets.githubusercontent.com/x")
        for url in ("http://github.com/x", "https://example.com/x", "https://github.com.evil.io/x"):
            with self.assertRaises(SystemExit, msg=url):
                build_runtime.check_download_url(url)
        build_runtime.check_download_url("https://files.pythonhosted.org/x", build_runtime.PYPI_HOSTS)
        with self.assertRaises(SystemExit):
            build_runtime.check_download_url("https://github.com/x", build_runtime.PYPI_HOSTS)


class FakeResponse:
    def __init__(self):
        self.chunks = [b"data", b""]

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def read(self, size=-1):
        return self.chunks.pop(0)


class Download(unittest.TestCase):
    URL = "https://github.com/x/archive.tar.gz"

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(__import__("shutil").rmtree, self.tmp)
        self.dest = self.tmp / "archive.part"

    def run_download(self, *results):
        opener = mock.Mock()
        opener.open.side_effect = list(results)
        sleeps = []
        with mock.patch.object(build_runtime.urllib.request, "build_opener", return_value=opener) as build:
            build_runtime.download(self.URL, self.dest, sleep=sleeps.append)
        return opener, build, sleeps

    def test_network_errors_are_retried_with_a_growing_pause(self):
        opener, _, sleeps = self.run_download(urllib.error.URLError("handshake timed out"),
                                              TimeoutError("timed out"), FakeResponse())
        self.assertEqual(self.dest.read_bytes(), b"data")
        self.assertEqual(opener.open.call_count, 3)
        self.assertEqual(sleeps, [2, 4])

    def test_gives_up_after_the_last_try_and_raises_the_error(self):
        opener = mock.Mock()
        opener.open.side_effect = TimeoutError("timed out")
        sleeps = []
        with mock.patch.object(build_runtime.urllib.request, "build_opener", return_value=opener), \
                self.assertRaises(TimeoutError):
            build_runtime.download(self.URL, self.dest, sleep=sleeps.append)
        self.assertEqual(opener.open.call_count, build_runtime.DOWNLOAD_TRIES)
        self.assertEqual(sleeps, [2, 4, 6])

    def test_an_http_error_is_not_retried(self):
        opener = mock.Mock()
        opener.open.side_effect = [urllib.error.HTTPError(self.URL, 404, "Not Found", {}, None), FakeResponse()]
        sleeps = []
        with mock.patch.object(build_runtime.urllib.request, "build_opener", return_value=opener), \
                self.assertRaises(urllib.error.HTTPError):
            build_runtime.download(self.URL, self.dest, sleep=sleeps.append)
        self.assertEqual(opener.open.call_count, 1)
        self.assertEqual(sleeps, [])

    def test_a_refused_host_stops_before_any_request(self):
        with mock.patch.object(build_runtime.urllib.request, "build_opener") as build, \
                self.assertRaises(SystemExit):
            build_runtime.download("https://example.com/x.tar.gz", self.dest, sleep=lambda s: None)
        build.assert_not_called()


class Lupa(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(__import__("shutil").rmtree, self.tmp)
        self.sdist = tar_bytes(("lupa-2.9/setup.py", b"print(1)"))
        self.pins = {**PINS, "LUPA_SDIST_SHA256": hashlib.sha256(self.sdist).hexdigest()}

    def test_a_checksum_mismatch_refuses_before_building(self):
        def fetch(url, dest, hosts):
            self.assertEqual(url, "https://files.pythonhosted.org/packages/source/l/lupa/lupa-2.9.tar.gz")
            dest.write_bytes(b"tampered")
        with mock.patch.object(build_runtime, "run") as run, self.assertRaises(SystemExit) as e:
            build_runtime.build_lupa_wheel(self.pins, self.tmp / "wheels", fetch)
        self.assertIn(self.pins["LUPA_SDIST_SHA256"], str(e.exception.code))
        run.assert_not_called()

    def test_a_wheel_left_from_an_older_lupa_is_cleared_first(self):
        out = self.tmp / "wheels"
        out.mkdir()
        (out / "lupa-2.8-cp313-cp313-macosx_11_0_x86_64.whl").write_bytes(b"old")
        fresh = "lupa-2.9-cp313-cp313-macosx_11_0_x86_64.whl"

        def fetch(url, dest, hosts):
            dest.write_bytes(self.sdist)

        def build(*args, **kwargs):
            (out / fresh).write_bytes(b"new")
        with mock.patch.object(build_runtime, "run", side_effect=build):
            self.assertEqual(build_runtime.build_lupa_wheel(self.pins, out, fetch).name, fresh)
        self.assertEqual([p.name for p in out.iterdir()], [fresh])

    def test_drop_lupa_build_sources_removes_the_c_and_pyx_files_and_keeps_the_so_files(self):
        lupa = self.tmp / "lupa"
        names = ["luajit20.c", "luajit20.pyx", "lua54.c", "lua54.pyx", "lua54.cpython-313-darwin.so",
                 "lua54.py", "lock.pxi", "__init__.py", "_lupa.cpython-313-darwin.so"]
        for name in names:
            (lupa / name).parent.mkdir(parents=True, exist_ok=True)
            (lupa / name).write_bytes(b"x")
        info = self.tmp / "lupa-2.9.dist-info"
        info.mkdir()
        (info / "uv_cache.json").write_text("{}")
        build_runtime.drop_lupa_build_sources(self.tmp)
        self.assertEqual(sorted(p.name for p in lupa.iterdir()),
                         ["__init__.py", "_lupa.cpython-313-darwin.so", "lock.pxi", "lua54.cpython-313-darwin.so",
                          "lua54.py"])
        self.assertFalse((info / "uv_cache.json").exists())

    def test_drop_lupa_build_sources_refuses_a_site_without_lupa(self):
        with self.assertRaises(SystemExit):
            build_runtime.drop_lupa_build_sources(self.tmp)

    def test_build_python_passes_the_local_wheel_to_uv_install(self):
        def install_python(pins, t, stage, downloads):
            (stage / "python").mkdir(parents=True)
        cmds = []
        with mock.patch.object(build_runtime, "B", self.tmp), \
                mock.patch.object(build_runtime, "install_python", install_python), \
                mock.patch.object(build_runtime, "run", lambda *cmd, **kw: cmds.append(cmd)):
            build_runtime.build_python(PINS, {"platform": "x86_64-apple-darwin", "stage": "s", "site": "sp",
                                              "strip": []}, self.tmp / "r.txt", [], ["--find-links", self.tmp])
        self.assertEqual(len(cmds), 1)
        self.assertEqual(cmds[0][cmds[0].index("--find-links") + 1], self.tmp)


class BuildRequirements(unittest.TestCase):
    def test_every_build_requirement_is_pinned_with_hashes(self):
        text = (build_runtime.ROOT / "packaging" / "build-constraints.txt").read_text(encoding="utf-8")
        entries = re.split(r"\n(?=\S)", "\n".join(l for l in text.splitlines() if not l.startswith("#")).strip())
        names = set()
        for entry in entries:
            self.assertRegex(entry, r"^[a-z0-9_.-]+==\S+ \\\n( +--hash=sha256:[0-9a-f]{64}( \\)?\n?)+$", entry)
            names.add(entry.split("==")[0])
        self.assertLessEqual({"cython", "setuptools", "wheel", "setuptools-scm"}, names)

    def test_every_uv_build_uses_the_hashed_build_requirements(self):
        source = Path(build_runtime.__file__).read_text(encoding="utf-8")
        calls = re.findall(r'run\("uv", "build", [^\n]*', source)
        self.assertEqual(len(calls), 2)
        for call in calls:
            self.assertIn("*PINNED_BUILD", call)
        self.assertEqual(build_runtime.PINNED_BUILD[2], "--require-hashes")


class Msys2Toolchain(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(__import__("shutil").rmtree, self.tmp)
        self.data = {"mingw/ucrt64/mingw-w64-ucrt-x86_64-gcc-1-1-any.pkg.tar.zst": b"gcc",
                     "msys/x86_64/make-1-1-x86_64.pkg.tar.zst": b"make"}
        listing = self.tmp / "msys2-packages.txt"
        listing.write_text("# comment\n\n" + "".join(f"{hashlib.sha256(d).hexdigest()}  {p}\n"
                                                  for p, d in self.data.items()), encoding="utf-8")
        self.fetched, self.built = [], []
        self.patches = [mock.patch.object(build_runtime, "MSYS2_PACKAGES", listing),
                        mock.patch.object(build_runtime, "B", self.tmp),
                        mock.patch.object(build_runtime.sys, "platform", "win32"),
                        mock.patch.object(build_runtime, "msys_path", lambda p: f"/x/{p.name}"),
                        mock.patch.object(build_runtime, "build", lambda cmd, cwd: self.built.append(cmd))]
        for p in self.patches:
            p.start()
            self.addCleanup(p.stop)

    def fetch(self, tamper=b""):
        def fetch(url, dest, hosts):
            self.assertEqual(hosts, {"repo.msys2.org"})
            self.fetched.append(url)
            dest.write_bytes(self.data[url.removeprefix("https://repo.msys2.org/")] + tamper)
        return fetch

    def test_installs_the_checked_files_with_pacman_u_and_never_syncs(self):
        build_runtime.install_msys2_toolchain(self.fetch())
        self.assertEqual(self.fetched, [f"https://repo.msys2.org/{p}" for p in self.data])
        self.assertEqual(self.built, [["pacman", "-U", "--noconfirm", "--needed",
                                       "/x/mingw-w64-ucrt-x86_64-gcc-1-1-any.pkg.tar.zst",
                                       "/x/make-1-1-x86_64.pkg.tar.zst"]])

    def test_a_checksum_mismatch_stops_before_pacman(self):
        with self.assertRaises(SystemExit) as e:
            build_runtime.install_msys2_toolchain(self.fetch(b"tampered"))
        self.assertIn("mingw-w64-ucrt-x86_64-gcc", str(e.exception.code))
        self.assertEqual(self.built, [])

    def test_a_missing_file_stops_before_pacman(self):
        def gone(url, dest, hosts):
            raise urllib.error.HTTPError(url, 404, "Not Found", {}, None)
        with self.assertRaises(urllib.error.HTTPError):
            build_runtime.install_msys2_toolchain(gone)
        self.assertEqual(self.built, [])

    def test_the_real_list_pins_every_file_on_repo_msys2_org(self):
        text = (build_runtime.ROOT / "packaging" / "msys2-packages.txt").read_text(encoding="utf-8")  # setUp patches
        lines = [l for l in text.splitlines() if l.strip() and not l.startswith("#")]
        names = set()
        for line in lines:
            self.assertRegex(line, r"^[0-9a-f]{64}  (mingw/ucrt64/mingw-w64-ucrt-x86_64-|msys/x86_64/)\S+\.pkg\.tar\.zst$")
            names.add(re.sub(r"-[^-]+-[^-]+-(any|x86_64)\.pkg\.tar\.zst$", "", line.split("/")[-1]))
        self.assertLessEqual({"mingw-w64-ucrt-x86_64-gcc", "mingw-w64-ucrt-x86_64-zlib", "make", "perl"}, names)


class SetupCall(unittest.TestCase):
    def test_the_runtime_build_leaves_the_dev_client_to_its_own_soeclient_build(self):
        class Stop(Exception):
            pass
        with mock.patch.object(build_runtime.dev, "check_uv"), \
                mock.patch.object(build_runtime, "run", side_effect=Stop) as run, self.assertRaises(Stop):
            build_runtime.main()
        self.assertEqual(run.call_args.args[1:], (build_runtime.ROOT / "helper" / "dev.py", "setup", "--no-native-client"))


class Pins(unittest.TestCase):
    def test_every_shipped_target_has_a_checksum(self):
        for os_name in ("darwin", "win32", "linux"):
            with mock.patch.object(build_runtime.sys, "platform", os_name), \
                    mock.patch.object(build_runtime.platform, "machine", return_value="x86_64"):
                for t in build_runtime.targets():
                    self.assertRegex(PINS.get(build_runtime.sha_key(t), ""), r"^[0-9a-f]{64}$", t["platform"])

    def test_every_setup_uv_step_the_linux_container_and_mise_use_the_pinned_uv(self):
        found = 0
        for wf in sorted((build_runtime.ROOT / ".github" / "workflows").glob("*.yml")):
            lines = wf.read_text(encoding="utf-8").splitlines()
            for i, line in enumerate(lines):
                if "astral-sh/setup-uv@" not in line:
                    continue
                found += 1
                indent, version = len(line) - len(line.lstrip(" -")), None
                for nxt in lines[i + 1:]:
                    if nxt.strip() and (len(nxt) - len(nxt.lstrip()) < indent or nxt.lstrip().startswith("- ")):
                        break
                    if m := re.match(r'\s*version:\s*"?([^"\s]+)"?\s*$', nxt):
                        version = m[1]
                self.assertEqual(version, PINS["UV_VERSION"], f"{wf.name}:{i + 1}")
        self.assertGreater(found, 0)
        containerfile = (build_runtime.ROOT / "packaging" / "linux" / "Containerfile").read_text(encoding="utf-8")
        self.assertIn(f"ghcr.io/astral-sh/uv:{PINS['UV_VERSION']} ", containerfile)
        mise = (build_runtime.ROOT / "mise.toml").read_text(encoding="utf-8")
        self.assertIn(f'\nuv = "{PINS['UV_VERSION']}"\n', mise)

    def test_a_different_uv_is_refused_with_how_to_install_the_pinned_one(self):
        with mock.patch.object(build_runtime.dev.subprocess, "run",
                               return_value=mock.Mock(stdout="uv 0.0.1 (abc 2020-01-01)\n")):
            with self.assertRaises(SystemExit) as e:
                build_runtime.dev.check_uv(PINS)
        self.assertIn(f"https://astral.sh/uv/{PINS['UV_VERSION']}/install", str(e.exception.code))
        with mock.patch.object(build_runtime.dev.subprocess, "run",
                               return_value=mock.Mock(stdout=f"uv {PINS['UV_VERSION']}\n")):
            build_runtime.dev.check_uv(PINS)


# evermore: the Secret of Evermore client's sources, pinned and patched.
FAKE_PATCH = """pallago's test patch

diff --git a/src/main.cpp b/src/main.cpp
--- a/src/main.cpp
+++ b/src/main.cpp
@@ -1 +1,2 @@
 int main() {}
+// pallago: one
diff --git a/subprojects/wswrap/include/wswrap_websocketpp.hpp b/subprojects/wswrap/include/wswrap_websocketpp.hpp
--- a/subprojects/wswrap/include/wswrap_websocketpp.hpp
+++ b/subprojects/wswrap/include/wswrap_websocketpp.hpp
@@ -1 +1,2 @@
 // wswrap
+// pallago: two
"""


class SoeclientSources(unittest.TestCase):
    def setUp(self):
        # The work folder sits inside another git repository, as build/ does inside pallago's.
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(__import__("shutil").rmtree, self.tmp)
        build_runtime.run("git", "init", "--quiet", cwd=self.tmp)
        self.archives = {"ap-soeclient": tar_bytes(("ap-soeclient-x/src/main.cpp", b"int main() {}\n")),
                         "apclientpp": tar_bytes(("apclientpp-x/apclient.hpp", b"// apclientpp\n")),
                         "wswrap": tar_bytes(("wswrap-x/include/wswrap_websocketpp.hpp", b"// wswrap\n"))}
        self.pins = dict(PINS)
        for key, repo, _ in build_runtime.SOECLIENT_SOURCES:
            self.pins[f"{key}_SHA256"] = hashlib.sha256(self.archives[repo.split("/")[1]]).hexdigest()
        self.fetched = []

    def fetch(self, url, dest):
        self.fetched.append(url)
        dest.write_bytes(self.archives[url.split("/")[4]])

    def sources(self, patch: str) -> Path:
        patch_file = self.tmp / "soeclient.patch"
        patch_file.write_bytes(patch.encode())  # LF, as .gitattributes keeps the real one
        with mock.patch.object(build_runtime, "SOECLIENT_PATCH", patch_file):
            return build_runtime.soeclient_sources(self.pins, self.tmp / "work", self.tmp / "downloads", self.fetch)

    def test_each_pinned_archive_lands_in_its_folder_and_the_patch_applies(self):
        src = self.sources(FAKE_PATCH)
        self.assertEqual((src / "src" / "main.cpp").read_text(), "int main() {}\n// pallago: one\n")
        self.assertEqual((src / "subprojects" / "wswrap" / "include" / "wswrap_websocketpp.hpp").read_text(),
                         "// wswrap\n// pallago: two\n")
        self.assertTrue((src / "subprojects" / "apclientpp" / "apclient.hpp").exists())
        self.assertEqual(self.fetched, [f"https://github.com/{repo}/archive/{self.pins[key + '_COMMIT']}.tar.gz"
                                        for key, repo, _ in build_runtime.SOECLIENT_SOURCES])

    def test_a_patch_that_does_not_apply_stops_the_build(self):
        with self.assertRaises(SystemExit) as e:
            self.sources(FAKE_PATCH.replace(" int main() {}", " int main() { return 1; }"))
        self.assertIn("soeclient.patch does not apply", str(e.exception.code))

    def test_the_real_patch_marks_every_hunk(self):
        hunks = re.split(r"\n@@ |\ndiff --git ", build_runtime.SOECLIENT_PATCH.read_text(encoding="utf-8"))
        hunks = [h for h in hunks[1:] if not h.startswith("a/")]  # drop the header and the per-file lines
        self.assertEqual(len(hunks), 10)
        for hunk in hunks:
            self.assertIn("// pallago:", hunk, "every hunk says why")

    def test_the_password_comes_only_as_pallagos_command(self):
        """play_supervisor.rs sends the password as this command; the client must never say it to the room."""
        patch = build_runtime.SOECLIENT_PATCH.read_text(encoding="utf-8")
        self.assertIn('+    if (command.rfind("/pallago-password ", 0) == 0) {', patch)
        self.assertIn("rfc2818_verification(host)", patch, "the TLS host check stays")

    def test_every_source_and_openssl_is_pinned_by_commit_and_checksum(self):
        for key, _, _ in build_runtime.SOECLIENT_SOURCES:
            self.assertRegex(PINS.get(f"{key}_COMMIT", ""), r"^[0-9a-f]{40}$", key)
            self.assertRegex(PINS.get(f"{key}_SHA256", ""), r"^[0-9a-f]{64}$", key)
        self.assertRegex(PINS.get("OPENSSL_VERSION", ""), r"^3\.\d+\.\d+$")
        self.assertRegex(PINS.get("OPENSSL_SHA256", ""), r"^[0-9a-f]{64}$")


class CopyHelper(unittest.TestCase):
    def test_the_helper_scripts_and_the_game_hooks_are_copied_without_tests_or_bytecode(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, rt = Path(tmp) / "repo", Path(tmp) / "rt"
            for rel in ("helper/play.py", "helper/test_play.py", "helper/hooks/__init__.py", "helper/hooks/oot.py",
                        "helper/hooks/test_oot.py", "helper/hooks/__pycache__/oot.cpython-313.pyc"):
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text("")
            rt.mkdir()
            build_runtime.copy_helper(root, rt)
            got = sorted(str(p.relative_to(rt)).replace("\\", "/") for p in rt.rglob("*") if p.is_file())
            self.assertEqual(got, ["helper/hooks/__init__.py", "helper/hooks/oot.py", "helper/play.py"])


if __name__ == "__main__":
    unittest.main()
