"""Keep CI's audited image in step with the release workflow."""
from pathlib import Path
import re
import unittest


WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"
CI = (WORKFLOWS / "ci.yml").read_text()
RELEASE = (WORKFLOWS / "release.yml").read_text()


def jobs(workflow):
    parts = re.split(r"^  ([\w-]+):\s*$", workflow.split("\njobs:\n")[1], flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))


def steps(job):
    return [step.rstrip() for step in re.split(r"^      - ", job.split("    steps:\n")[1], flags=re.M)[1:]]


def title(step):
    return step.splitlines()[0].removeprefix("name: ")


class ReleaseImageTest(unittest.TestCase):
    def check_build(self, ci):
        pipeline = jobs(ci)
        self.assertIn("release-image", list(pipeline), "release-image: missing job")
        job = pipeline["release-image"]
        self.assertNotRegex(job, r"(?m)^    if:", "release-image: job condition")
        self.assertRegex(pipeline["test-status"], r"(?m)^    needs:\n(?:      - .*\n)*      - release-image$",
                         "test-status: needs release-image")

        actual = steps(job)
        for step in actual:
            self.assertNotIn("actions/cache", step, f"release-image: {title(step)}")
        self.assertTrue(actual[0].startswith("uses: actions/checkout@"), "release-image: checkout")
        release = steps(jobs(RELEASE)["build-release"])
        expected = [step for step in release[1:]
                    if title(step) != "Validate release version" and "actions/cache@" not in step]
        for index, step in enumerate(expected, start=1):
            message = f"release-image: {title(step)}"
            self.assertLess(index, len(actual), message)
            expanded = step.replace("${{ matrix.pio_env }}", "gh_release").replace("${{ matrix.mcu }}", "esp32c3")
            self.assertEqual(actual[index], expanded, message)
            if title(step) == "Build release firmware":
                break
        else:
            self.fail("build-release: missing Build release firmware")

    def check_release(self, release):
        allowed = {"Stage firmware asset": "release-${{ matrix.device }}",
                   "Stage license asset": "release-license"}
        pipeline = jobs(release)
        for name, job in pipeline.items():
            for step in steps(job):
                if "actions/upload-artifact@" not in step:
                    continue
                artifact = re.search(r"(?m)^          name: (.+)$", step)
                message = f"{name}: {title(step)}"
                self.assertIsNotNone(artifact, message)
                value = artifact[1].strip("'\"")
                if value.startswith("release-"):
                    self.assertEqual((name, value), ("build-release", allowed.pop(title(step), None)), message)
        self.assertFalse(allowed, f"build-release: missing staging steps {allowed}")
        last = steps(pipeline["build-release"])[-1]
        self.assertEqual(title(last), "Keep ELF and map of the staged firmware", "build-release: ELF and map")
        self.assertIn("actions/upload-artifact@", last, "build-release: ELF and map")

    def check_failures(self, ci):
        pipeline = jobs(ci)
        for name, profile in (("build", "default"), ("release-image", "gh_release")):
            artifact = f"audit-failure-{profile}"
            message = f"{name}: {artifact}"
            sequence = steps(pipeline[name])
            uploads = [i for i, step in enumerate(sequence) if f"          name: {artifact}\n" in step]
            self.assertEqual(len(uploads), 1, message)
            index = uploads[0]
            self.assertTrue(any("        id: audit\n" in step for step in sequence[:index]), message)
            self.assertIn("uses: actions/upload-artifact@", sequence[index], message)
            self.assertIn("        if: ${{ failure() && steps.audit.outcome == 'failure' }}\n", sequence[index], message)

    def test_workflows(self):
        self.check_build(CI)
        self.check_release(RELEASE)
        self.check_failures(CI)

    def test_changed_build(self):
        with self.assertRaisesRegex(AssertionError, "release-image: Build release firmware"):
            self.check_build(CI.replace('pio run -e "gh_release" -j1', 'pio run -e "gh_release" -j2'))

    def test_cache(self):
        step = "      - name: Build release firmware"
        with self.assertRaisesRegex(AssertionError, "release-image: Cache packages"):
            self.check_build(CI.replace(step, "      - name: Cache packages\n        uses: actions/cache@v4\n" + step))

    def test_publishable_elf(self):
        with self.assertRaisesRegex(AssertionError, "build-release: Keep ELF and map"):
            self.check_release(RELEASE.replace("name: elf-map-", "name: release-elf-"))

    def test_missing_audit_id(self):
        before, between, after = CI.split("        id: audit\n")
        with self.assertRaisesRegex(AssertionError, "build: audit-failure-default"):
            self.check_failures(before + between + "        id: audit\n" + after)
        with self.assertRaisesRegex(AssertionError, "release-image: audit-failure-gh_release"):
            self.check_failures(before + "        id: audit\n" + between + after)


if __name__ == "__main__":
    unittest.main()
