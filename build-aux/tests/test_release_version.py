"""build-aux/release-version.sh and release-check.sh: tags with and without a pre-release suffix, and the version
ordering of the packages (a plain 0.12.0 must install over 0.11.0~beta.1 for dpkg and rpm)."""
import os
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT = os.path.join(ROOT, "build-aux", "release-version.sh")


def rv(*args):
    return subprocess.run([SCRIPT, *args], capture_output=True, text=True)


def debian_compare(a, b):
    """The ordering of Debian Policy 5.6.12 (upstream version only, no epoch or revision): -1, 0 or 1."""

    def order(c):
        if c == "~":
            return -1
        if c.isalpha():
            return ord(c)
        return ord(c) + 256

    def parts(v):
        out = []
        while v:
            m = re.match(r"\D*", v)
            out.append(m.group())
            v = v[m.end():]
            m = re.match(r"\d*", v)
            out.append(int(m.group() or 0))
            v = v[m.end():]
        return out

    pa, pb = parts(a), parts(b)
    for i in range(max(len(pa), len(pb))):
        x = pa[i] if i < len(pa) else ("" if i % 2 == 0 else 0)
        y = pb[i] if i < len(pb) else ("" if i % 2 == 0 else 0)
        if i % 2 == 0:
            xs = [order(c) for c in x] + [0]
            ys = [order(c) for c in y] + [0]
            for p, q in zip(xs + [0] * len(ys), ys + [0] * len(xs)):
                if p != q:
                    return -1 if p < q else 1
        elif x != y:
            return -1 if x < y else 1
    return 0


class FromRef(unittest.TestCase):
    def test_plain_and_old_tags(self):
        self.assertEqual(rv("from-ref", "refs/tags/v0.12.0", "v0.12.0").stdout.strip(), "0.12.0")
        self.assertEqual(rv("from-ref", "refs/tags/v0.11.0-beta.1", "v0.11.0-beta.1").stdout.strip(), "0.11.0-beta.1")
        self.assertEqual(rv("from-ref", "refs/tags/v1.0.0-rc.2", "v1.0.0-rc.2").stdout.strip(), "1.0.0-rc.2")

    def test_anything_else_is_empty(self):
        self.assertEqual(rv("from-ref", "refs/heads/main", "main").stdout.strip(), "")
        self.assertEqual(rv("from-ref", "refs/tags/nightly", "nightly").stdout.strip(), "")


class ForRun(unittest.TestCase):
    """The version a run names its files by: the tag's on a tag push, Cargo.toml's for a dry run."""

    def test_a_tag_push_uses_the_tag(self):
        self.assertEqual(rv("for-run", "refs/tags/v0.12.1", "v0.12.1", "0.12.0").stdout, "0.12.1\n")

    def test_a_branch_run_uses_cargo_toml(self):
        self.assertEqual(rv("for-run", "refs/heads/rel-desktop", "rel-desktop", "0.12.0").stdout, "0.12.0\n")

    def test_a_tag_of_the_past_keeps_its_suffix(self):
        self.assertEqual(rv("for-run", "refs/tags/v0.11.0-beta.1", "v0.11.0-beta.1", "0.11.0").stdout, "0.11.0-beta.1\n")

    def test_it_needs_all_three_arguments(self):
        self.assertNotEqual(rv("for-run", "refs/heads/x", "x").returncode, 0)


class TagMatches(unittest.TestCase):
    def ok(self, tag, version):
        return rv("tag-matches", tag, version).returncode == 0

    def test_plain(self):
        self.assertTrue(self.ok("v0.12.0", "0.12.0"))
        self.assertFalse(self.ok("v0.12.1", "0.12.0"))
        self.assertFalse(self.ok("0.12.0", "0.12.0"), "the tag needs its v")

    def test_old_suffixes_stay_valid(self):
        self.assertTrue(self.ok("v0.11.0-beta.1", "0.11.0-beta.1"))
        self.assertTrue(self.ok("v0.11.0-beta.2", "0.11.0"))
        self.assertTrue(self.ok("v0.11.0-rc.1", "0.11.0"))
        self.assertTrue(self.ok("v0.11.0-alpha.1", "0.11.0"))
        self.assertFalse(self.ok("v0.11.0-beta.1", "0.12.0"))
        self.assertFalse(self.ok("v0.12.0-dev", "0.12.0"))


class PackageVersion(unittest.TestCase):
    def test_hyphen_becomes_tilde_only_for_suffixed_versions(self):
        self.assertEqual(rv("package-version", "0.12.0").stdout.strip(), "0.12.0")
        self.assertEqual(rv("package-version", "0.11.0-beta.1").stdout.strip(), "0.11.0~beta.1")

    def test_debian_ordering_of_the_package_versions(self):
        old = rv("package-version", "0.11.0-beta.1").stdout.strip()
        new = rv("package-version", "0.12.0").stdout.strip()
        self.assertEqual(debian_compare(new, old), 1, "0.12.0 is newer than 0.11.0~beta.1")
        self.assertEqual(debian_compare("0.11.0", old), 1, "the final release beats its betas")
        self.assertEqual(debian_compare(old, "0.11.0"), -1)
        self.assertEqual(debian_compare("0.12.0", "0.12.0"), 0)

    @unittest.skipUnless(shutil.which("dpkg"), "dpkg not installed")
    def test_dpkg_agrees(self):
        old = rv("package-version", "0.11.0-beta.1").stdout.strip()
        new = rv("package-version", "0.12.0").stdout.strip()
        for a, op, b in ((new, "gt", old), ("0.11.0", "gt", old), (old, "lt", "0.11.0")):
            self.assertEqual(subprocess.run(["dpkg", "--compare-versions", a, op, b]).returncode, 0, (a, op, b))

    @unittest.skipUnless(shutil.which("rpmdev-vercmp"), "rpmdev-vercmp not installed")
    def test_rpm_ordering(self):
        old = rv("package-version", "0.11.0-beta.1").stdout.strip()
        new = rv("package-version", "0.12.0").stdout.strip()
        for a, b, want in ((new, old, 11), ("0.11.0", old, 11), (old, "0.11.0", 12), (new, new, 0)):
            # rpmdev-vercmp exits 0 when equal, 11 when the first is newer, 12 when the second is
            got = subprocess.run(["rpmdev-vercmp", a, b], capture_output=True).returncode
            self.assertEqual(got, want, (a, b))


class ReleaseCheckTag(unittest.TestCase):
    """release-check.sh TAG against a throwaway copy of the tree whose version is rewritten (nothing is committed)."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="relcheck-")
        files = subprocess.run(
            ["git", "-C", ROOT, "ls-files", "-z"], capture_output=True, check=True
        ).stdout.decode().split("\0")
        keep = [f for f in files if f and (f == "Cargo.toml" or f == "CHANGELOG.md" or f.startswith(("data/", "packaging/aur/"))
                                           or re.fullmatch(r"crates/[^/]+/Cargo\.toml", f)
                                           or f in ("build-aux/release-check.sh", "build-aux/release-version.sh"))]
        for f in keep + ["build-aux/release-check.sh", "build-aux/release-version.sh"]:
            dst = os.path.join(cls.tmp, f)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copy(os.path.join(ROOT, f), dst)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def tag_line(self, version, tag):
        """The `tag ... matches` / mismatch line release-check.sh prints for TAG when the tree is at VERSION."""
        work = tempfile.mkdtemp(prefix="relcheck-run-")
        try:
            shutil.copytree(self.tmp, work, dirs_exist_ok=True)
            cur = re.search(r'^version = "(.*)"', open(os.path.join(work, "Cargo.toml")).read(), re.M).group(1)
            for dirpath, _, names in os.walk(work):
                for n in names:
                    p = os.path.join(dirpath, n)
                    if n in ("Cargo.toml", "PKGBUILD") or p.endswith("metainfo.xml") or n == "CHANGELOG.md":
                        t = open(p).read()
                        t = t.replace(f'version = "{cur}"', f'version = "{version}"', 1) if n == "Cargo.toml" else t
                        t = t.replace(f"_pkgver={cur}", f"_pkgver={version}") if n == "PKGBUILD" else t
                        t = t.replace(f'<release version="{cur}"', f'<release version="{version}"', 1) if p.endswith("metainfo.xml") else t
                        t = t.replace(f"## [{cur}]", f"## [{version}]", 1) if n == "CHANGELOG.md" else t
                        open(p, "w").write(t)
            r = subprocess.run(["bash", "build-aux/release-check.sh", tag], cwd=work, capture_output=True, text=True)
            out = r.stdout + r.stderr
            return [l for l in out.splitlines() if "tag " in l and ("matches" in l or "does not match" in l)]
        finally:
            shutil.rmtree(work, ignore_errors=True)

    def test_plain_tag_matches_plain_version(self):
        self.assertEqual([l.strip() for l in self.tag_line("0.12.0", "v0.12.0")], ["ok    tag v0.12.0 matches"])

    def test_old_beta_tag_matches_old_version(self):
        self.assertEqual([l.strip() for l in self.tag_line("0.11.0-beta.1", "v0.11.0-beta.1")], ["ok    tag v0.11.0-beta.1 matches"])

    def test_wrong_tag_is_refused(self):
        self.assertIn("does not match", self.tag_line("0.12.0", "v0.12.1")[0])
        self.assertIn("does not match", self.tag_line("0.12.0", "v0.11.0-beta.1")[0])


if __name__ == "__main__":
    unittest.main()
