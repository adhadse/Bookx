import os
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT = os.path.join(ROOT, "build-aux", "release-names.sh")


def run(d, version="0.3.0-beta.1", arch=None, kinds=None):
    cmd = [SCRIPT, d, version] + ([arch] if arch else [])
    env = dict(os.environ)
    env.pop("RELEASE_KINDS", None)
    if kinds:
        env["RELEASE_KINDS"] = kinds
    return subprocess.run(cmd, capture_output=True, text=True, env=env)


def touch(d, *names):
    for n in names:
        open(os.path.join(d, n), "w").close()


RAW = [
    "bookx-0.3.0-beta.1-linux-x86_64.tar.gz",
    "bookx-0.3.0-beta.1-linux-x86_64.tar.gz.sha256",
    "bookx_0.3.0~beta.1-1_amd64.deb",
    "bookx-0.3.0-beta.1-1.x86_64.rpm",
    "Bookx-0.3.0-beta.1.flatpak",
]
WANT = sorted([
    "bookx-0.3.0-beta.1-linux-x86_64.tar.gz",
    "bookx_0.3.0-beta.1_amd64.deb",
    "bookx-0.3.0-beta.1.x86_64.rpm",
    "bookx-0.3.0-beta.1-x86_64.flatpak",
])


class ReleaseNames(unittest.TestCase):
    def test_every_file_gets_the_same_scheme(self):
        with tempfile.TemporaryDirectory() as d:
            touch(d, *RAW)
            r = run(d)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(sorted(os.listdir(d)), WANT)

    def test_running_twice_changes_nothing(self):
        with tempfile.TemporaryDirectory() as d:
            touch(d, *RAW)
            run(d)
            r = run(d)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(sorted(os.listdir(d)), WANT)

    def test_a_missing_kind_fails_instead_of_a_partial_release(self):
        with tempfile.TemporaryDirectory() as d:
            touch(d, *[n for n in RAW if not n.endswith(".rpm")])
            r = run(d)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn(".rpm", r.stderr)

    def test_two_packages_of_one_kind_fail(self):
        with tempfile.TemporaryDirectory() as d:
            touch(d, *RAW, "other.deb")
            self.assertNotEqual(run(d).returncode, 0)

    def test_arch_is_part_of_the_name(self):
        with tempfile.TemporaryDirectory() as d:
            touch(d, *RAW)
            self.assertEqual(run(d, arch="aarch64").returncode, 0)
            self.assertIn("bookx-0.3.0-beta.1-aarch64.flatpak", os.listdir(d))
            self.assertIn("bookx_0.3.0-beta.1_arm64.deb", os.listdir(d))


DESKTOP_RAW = [
    "Bookx-0.12.0-windows-x64.zip",
    "Bookx-0.12.0-windows-x64.zip.sha256",
    "Bookx-0.12.0-macos-arm64.dmg",
    "Bookx-0.12.0-macos-arm64.zip",
    "Bookx-0.12.0-macos-arm64.zip.sha256",
]
LINUX_RAW = [
    "bookx-0.12.0-linux-x86_64.tar.gz",
    "bookx_0.12.0-1_amd64.deb",
    "bookx-0.12.0-1.x86_64.rpm",
    "Bookx-0.12.0.flatpak",
]
ALL_WANT = sorted([
    "bookx-0.12.0-linux-x86_64.tar.gz",
    "bookx_0.12.0_amd64.deb",
    "bookx-0.12.0.x86_64.rpm",
    "bookx-0.12.0-x86_64.flatpak",
    "bookx-0.12.0-windows-x64.zip",
    "bookx-0.12.0-macos-arm64.dmg",
    "bookx-0.12.0-macos-arm64.zip",
])
ALL = "linux windows macos"


class DesktopNames(unittest.TestCase):
    """One plain test per desktop file name, plus what must fail."""

    def release(self, raw, kinds=ALL):
        d = tempfile.mkdtemp()
        self.addCleanup(lambda: __import__("shutil").rmtree(d, ignore_errors=True))
        touch(d, *raw)
        return d, run(d, "0.12.0", kinds=kinds)

    def test_windows_zip_name(self):
        d, r = self.release(LINUX_RAW + DESKTOP_RAW)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("bookx-0.12.0-windows-x64.zip", os.listdir(d))

    def test_macos_dmg_name(self):
        d, r = self.release(LINUX_RAW + DESKTOP_RAW)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("bookx-0.12.0-macos-arm64.dmg", os.listdir(d))

    def test_macos_zip_name(self):
        d, r = self.release(LINUX_RAW + DESKTOP_RAW)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("bookx-0.12.0-macos-arm64.zip", os.listdir(d))

    def test_the_whole_release_is_exactly_these_files(self):
        d, r = self.release(LINUX_RAW + DESKTOP_RAW)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(sorted(os.listdir(d)), ALL_WANT)

    def test_running_twice_changes_nothing(self):
        d, r = self.release(LINUX_RAW + DESKTOP_RAW)
        self.assertEqual(run(d, "0.12.0", kinds=ALL).returncode, 0)
        self.assertEqual(sorted(os.listdir(d)), ALL_WANT)

    def test_a_missing_windows_zip_stops_the_release(self):
        _, r = self.release(LINUX_RAW + [n for n in DESKTOP_RAW if "windows" not in n])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("windows-x64.zip", r.stderr)

    def test_a_missing_dmg_stops_the_release(self):
        _, r = self.release(LINUX_RAW + [n for n in DESKTOP_RAW if not n.endswith(".dmg")])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("macos-arm64.dmg", r.stderr)

    def test_a_missing_macos_zip_stops_the_release(self):
        _, r = self.release(LINUX_RAW + [n for n in DESKTOP_RAW if n != "Bookx-0.12.0-macos-arm64.zip"])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("macos-arm64.zip", r.stderr)

    def test_linux_only_is_the_default_and_the_emergency_mode(self):
        d, r = self.release(LINUX_RAW, kinds=None)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(len(os.listdir(d)), 4)
        d2, r2 = self.release(LINUX_RAW, kinds="linux")
        self.assertEqual(r2.returncode, 0, r2.stderr)

    def test_desktop_files_in_a_linux_only_release_are_refused(self):
        _, r = self.release(LINUX_RAW + DESKTOP_RAW, kinds="linux")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("unexpected file", r.stderr)

    def test_an_intel_macos_file_is_refused(self):
        _, r = self.release(LINUX_RAW + DESKTOP_RAW + ["Bookx-0.12.0-macos-x86_64.dmg"])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("Intel", r.stderr)

    def test_an_unknown_file_is_refused(self):
        _, r = self.release(LINUX_RAW + DESKTOP_RAW + ["notes.txt"])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("notes.txt", r.stderr)

    def test_an_unknown_kind_is_refused(self):
        _, r = self.release(LINUX_RAW, kinds="linux beos")
        self.assertEqual(r.returncode, 2)


if __name__ == "__main__":
    unittest.main()
