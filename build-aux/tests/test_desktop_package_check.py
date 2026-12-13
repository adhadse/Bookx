"""build-aux/desktop-package-check.sh: what a Windows or macOS package must and must not contain."""
import os
import subprocess
import tempfile
import unittest
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT = os.path.join(ROOT, "build-aux", "desktop-package-check.sh")

WINDOWS = [
    "Bookx/bin/bookx.exe",
    "Bookx/bin/bookx-cli.exe",
    "Bookx/share/glib-2.0/schemas/gschemas.compiled",
    "Bookx/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache",
    "Bookx/Register-FileTypes.cmd",
    "Bookx/Unregister-FileTypes.cmd",
    "Bookx/LICENSE",
    "Bookx/NOTICE.md",
]
MACOS = [
    "Bookx.app/Contents/Info.plist",
    "Bookx.app/Contents/MacOS/bookx",
    "Bookx.app/Contents/MacOS/bookx-bin",
    "Bookx.app/Contents/MacOS/bookx-cli",
    "Bookx.app/Contents/Resources/Bookx.icns",
    "Bookx.app/Contents/Resources/share/glib-2.0/schemas/gschemas.compiled",
    "Bookx.app/Contents/Resources/lib/gdk-pixbuf-2.0/loaders.cache",
    "Bookx.app/Contents/_CodeSignature/CodeResources",
]


def check(kind, names):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "p.zip")
        with zipfile.ZipFile(path, "w") as z:
            for n in names:
                z.writestr(n, "x")
        return subprocess.run([SCRIPT, kind, path], capture_output=True, text=True)


class DesktopPackageCheck(unittest.TestCase):
    def test_a_complete_windows_zip_passes(self):
        r = check("windows", WINDOWS)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_a_complete_macos_zip_passes(self):
        r = check("macos", MACOS)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_a_missing_windows_file_is_named(self):
        r = check("windows", WINDOWS[1:])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("Bookx/bin/bookx.exe", r.stderr)

    def test_a_missing_macos_signature_is_named(self):
        r = check("macos", MACOS[:-1])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("_CodeSignature", r.stderr)

    def test_the_koreader_engine_never_ships(self):
        r = check("windows", WINDOWS + ["Bookx/lib/koreader/luajit.exe"])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("must not ship", r.stderr)

    def test_debug_symbols_never_ship(self):
        r = check("windows", WINDOWS + ["Bookx/bin/bookx.pdb"])
        self.assertNotEqual(r.returncode, 0)

    def test_a_signature_file_from_the_build_machine_never_ships(self):
        r = check("macos", MACOS + ["Bookx.app/x.sigstore.json"])
        self.assertNotEqual(r.returncode, 0)

    def test_a_path_that_climbs_out_is_refused(self):
        r = check("windows", WINDOWS + ["Bookx/../evil.dll"])
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("unsafe", r.stderr)

    def test_an_absolute_path_is_refused(self):
        r = check("macos", MACOS + ["/etc/passwd"])
        self.assertNotEqual(r.returncode, 0)

    def test_a_backslash_name_is_refused(self):
        r = check("windows", WINDOWS + ["Bookx\\bin\\x.dll"])
        self.assertNotEqual(r.returncode, 0)

    def test_a_file_that_is_not_a_zip_fails(self):
        with tempfile.NamedTemporaryFile(suffix=".zip") as f:
            f.write(b"not a zip")
            f.flush()
            r = subprocess.run([SCRIPT, "windows", f.name], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)

    def test_a_long_listing_still_passes(self):
        # grep -q under pipefail used to fail with "Broken pipe" on a real package (thousands of entries)
        r = check("windows", WINDOWS + [f"Bookx/share/icons/Adwaita/{i}.png" for i in range(20000)])
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_an_unknown_kind_is_a_usage_error(self):
        r = check("beos", WINDOWS)
        self.assertEqual(r.returncode, 2)


if __name__ == "__main__":
    unittest.main()
