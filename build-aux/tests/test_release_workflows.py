"""The release workflows keep their safety properties (docs/releasing.md, docs/security.md section 8): a dry run cannot publish,
only `publish` can write, sign or attest, secrets live in guarded steps, third-party actions are pinned."""
import os
import re
import unittest

try:
    import yaml
except ImportError:  # the CI image of the Python tests has it; a bare machine skips
    yaml = None

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
WF = os.path.join(ROOT, ".github", "workflows")


def load(name):
    with open(os.path.join(WF, name)) as f:
        return yaml.safe_load(f)


def text(name):
    with open(os.path.join(WF, name)) as f:
        return f.read()


@unittest.skipIf(yaml is None, "PyYAML not installed")
class ReleaseWorkflow(unittest.TestCase):
    def setUp(self):
        self.jobs = load("release.yml")["jobs"]

    def test_publish_is_skipped_in_a_dry_run_and_outside_a_tag(self):
        cond = self.jobs["publish"]["if"]
        self.assertIn("!inputs.dry_run", cond)
        self.assertIn("refs/tags/v", cond)

    def test_dry_run_and_linux_only_are_manual_inputs_that_default_to_off(self):
        # PyYAML reads the key `on` as True
        inputs = load("release.yml")[True]["workflow_dispatch"]["inputs"]
        for name in ("dry_run", "linux_only", "skip_gates", "gates_only"):
            self.assertIs(inputs[name]["default"], False, name)
            self.assertEqual(inputs[name]["type"], "boolean", name)
        self.assertIn("EMERGENCY", inputs["linux_only"]["description"])

    def test_only_publish_writes_signs_or_attests(self):
        for name, job in self.jobs.items():
            perms = job.get("permissions", {})
            if name == "publish":
                self.assertEqual(perms["contents"], "write")
                self.assertEqual(perms["id-token"], "write")
                self.assertEqual(perms["attestations"], "write")
            elif name == "wiki":
                self.assertEqual(perms["pages"], "write")
            else:
                self.assertNotIn(perms.get("contents"), ("write",), name)
                self.assertNotIn("id-token", perms, name)
                self.assertNotIn("attestations", perms, name)

    def test_the_top_level_permissions_are_read_only(self):
        self.assertEqual(load("release.yml")["permissions"], {"contents": "read"})

    def test_publish_waits_for_assemble_and_assemble_for_every_build(self):
        self.assertEqual(self.jobs["publish"]["needs"], "assemble")
        needs = set(self.jobs["assemble"]["needs"])
        self.assertTrue({"tarball", "distros", "flatpak", "desktop", "version"} <= needs)

    def test_assemble_needs_success_not_just_completion(self):
        cond = " ".join(self.jobs["assemble"]["if"].split())
        for job in ("tarball", "distros", "flatpak"):
            self.assertIn(f"needs.{job}.result == 'success'", cond)
        self.assertIn("inputs.linux_only || needs.desktop.result == 'success'", cond)

    def test_the_desktop_jobs_run_only_when_wanted_and_sign_only_for_a_real_tag(self):
        d = self.jobs["desktop"]
        self.assertEqual(d["uses"], "./.github/workflows/package-desktop.yml")
        self.assertIn("!inputs.linux_only", d["if"])
        sign = d["with"]["sign"]
        self.assertIn("refs/tags/v", sign)
        self.assertIn("!inputs.dry_run", sign)
        self.assertEqual(d["permissions"], {"contents": "read"})

    def test_the_release_downloads_only_named_artifacts(self):
        steps = self.jobs["assemble"]["steps"]
        for s in steps:
            if "download-artifact" in s.get("uses", ""):
                self.assertIn("name", s["with"], "never download every artifact: the smoke test pictures are artifacts too")

    def test_the_release_names_all_three_families(self):
        env = self.jobs["assemble"]["env"]
        self.assertIn("linux windows macos", env["RELEASE_KINDS"])

    def test_signing_and_attestation_are_only_in_publish(self):
        for name, job in self.jobs.items():
            blob = str(job.get("steps", []))
            if name != "publish":
                self.assertNotIn("cosign sign-blob", blob, name)
                self.assertNotIn("attest-build-provenance", blob, name)
                self.assertNotIn("action-gh-release", blob, name)

    def test_the_workflow_never_creates_a_tag(self):
        t = text("release.yml") + text("package-desktop.yml")
        self.assertNotRegex(t, r"git (push|tag)\b")


@unittest.skipIf(yaml is None, "PyYAML not installed")
class DesktopWorkflow(unittest.TestCase):
    def setUp(self):
        self.wf = load("package-desktop.yml")
        self.text = text("package-desktop.yml")

    def test_it_is_reusable_and_needs_no_write_permission(self):
        self.assertIn("workflow_call", self.wf[True])
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        self.assertNotIn("id-token", self.text.split("jobs:")[1])

    def test_signing_defaults_to_off(self):
        self.assertIs(self.wf[True]["workflow_call"]["inputs"]["sign"]["default"], False)

    def test_every_signing_step_is_guarded_by_the_sign_input_and_the_secret_flag(self):
        for job in self.wf["jobs"].values():
            for step in job["steps"]:
                name = step.get("name", "")
                blob = str(step)
                uses_secret = "secrets." in blob
                if uses_secret:
                    self.assertIn("inputs.sign", step.get("if", ""), name)
                    self.assertRegex(step["if"], r"HAS_(PFX|AZURE|APPLE)", name)

    def test_the_has_flags_are_comparisons_never_the_secret_value(self):
        for job in self.wf["jobs"].values():
            for k, v in job.get("env", {}).items():
                if k.startswith("HAS_"):
                    self.assertIn("!= ''", str(v), k)

    def test_the_certificate_file_is_removed_even_when_signing_fails(self):
        self.assertIn("finally", self.text)
        self.assertIn("security delete-keychain", self.text)

    def test_the_expected_secret_names_are_the_documented_ones(self):
        names = set(self.wf[True]["workflow_call"]["secrets"])
        self.assertTrue({"WINDOWS_CERT_PFX_BASE64", "WINDOWS_CERT_PASSWORD", "APPLE_CERT_P12_BASE64",
                         "APPLE_CERT_PASSWORD", "APPLE_ID", "APPLE_TEAM_ID", "APPLE_APP_PASSWORD"} <= names)

    def test_the_packages_are_smoke_tested_before_they_are_uploaded(self):
        for jobname in ("windows", "macos"):
            steps = self.wf["jobs"][jobname]["steps"]
            smoke = [i for i, s in enumerate(steps) if "ports-smoke.sh" in str(s)]
            upload = [i for i, s in enumerate(steps) if "desktop-release" in str(s)]
            self.assertTrue(smoke and upload, jobname)
            self.assertLess(smoke[0], upload[0], jobname)
            self.assertNotIn("continue-on-error", steps[smoke[0]], "a failed smoke test must stop the release")

    def test_a_red_port_test_is_a_red_job_and_a_release_runs_the_tests(self):
        for jobname in ("windows", "macos"):
            steps = self.wf["jobs"][jobname]["steps"]
            ported = [s for s in steps if "ports-steps.sh test" in str(s) or "ports-steps.sh extra" in str(s)]
            self.assertEqual(len(ported), 2, jobname)
            for st in ported:
                self.assertNotIn("continue-on-error", st, f"{jobname}: {st['name']} must fail the job")
        self.assertIs(load("release.yml")["jobs"]["desktop"]["with"]["with_tests"], True)

    def test_intel_is_never_part_of_a_release_call(self):
        self.assertNotIn("intel", str(load("release.yml")["jobs"]["desktop"]))


class Pinning(unittest.TestCase):
    def test_every_third_party_action_is_pinned_by_commit_sha(self):
        for name in ("release.yml", "package-desktop.yml", "ports.yml"):
            for n, line in enumerate(text(name).splitlines(), 1):
                m = re.match(r"\s*(?:-\s+)?uses:\s+(\S+)", line)
                if m and not m.group(1).startswith("./"):
                    self.assertRegex(m.group(1), r"@[0-9a-f]{40}$", f"{name}:{n} {line.strip()}")

    def test_no_release_workflow_uses_pull_request_target(self):
        # dependabot-sources.yml uses it on purpose and is reviewed on its own (docs/security.md)
        for name in ("release.yml", "package-desktop.yml", "ports.yml", "wiki-deploy.yml", "ci.yml"):
            with open(os.path.join(WF, name)) as f:
                self.assertNotIn("pull_request_target", f.read(), name)


if __name__ == "__main__":
    unittest.main()
