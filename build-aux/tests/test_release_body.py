"""build-aux/release-body.sh: the release page text says what really happened in the build, never more."""
import os
import subprocess
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT = os.path.join(ROOT, "build-aux", "release-body.sh")


def body(**env):
    e = {k: v for k, v in os.environ.items() if k not in ("WINDOWS_SIGNED", "MACOS_NOTARIZED", "LINUX_ONLY")}
    e.update(env)
    r = subprocess.run([SCRIPT], capture_output=True, text=True, env=e)
    assert r.returncode == 0, r.stderr
    return r.stdout


class ReleaseBody(unittest.TestCase):
    def test_unsigned_windows_explains_smartscreen(self):
        t = body(WINDOWS_SIGNED="false", MACOS_NOTARIZED="false")
        self.assertIn("not signed with a Windows code-signing certificate", t)
        self.assertIn("More info", t)
        self.assertIn("Run anyway", t)

    def test_unsigned_macos_explains_open_anyway(self):
        t = body(WINDOWS_SIGNED="false", MACOS_NOTARIZED="false")
        self.assertIn("not notarized", t)
        self.assertIn("Open Anyway", t)
        self.assertIn("xattr -dr com.apple.quarantine", t)

    def test_a_signed_build_does_not_show_the_warnings(self):
        t = body(WINDOWS_SIGNED="true", MACOS_NOTARIZED="true")
        self.assertNotIn("SmartScreen", t)
        self.assertNotIn("Open Anyway", t)
        self.assertIn("signed", t)

    def test_each_system_is_judged_on_its_own(self):
        t = body(WINDOWS_SIGNED="true", MACOS_NOTARIZED="false")
        self.assertNotIn("SmartScreen", t)
        self.assertIn("Open Anyway", t)

    def test_the_default_is_the_honest_unsigned_text(self):
        t = body()
        self.assertIn("SmartScreen", t)
        self.assertIn("Open Anyway", t)

    def test_linux_only_says_there_is_no_desktop_download(self):
        t = body(LINUX_ONLY="true")
        self.assertIn("no Windows and no macOS download", t)
        self.assertNotIn("SmartScreen", t)

    def test_it_never_calls_bookx_beta_software(self):
        self.assertNotIn("beta", body().lower())

    def test_it_names_the_files_of_the_naming_scheme(self):
        t = body()
        for name in ("bookx-<version>-windows-x64.zip", "bookx-<version>-macos-arm64.dmg"):
            self.assertIn(name, t)


if __name__ == "__main__":
    unittest.main()
