"""Check release source references and notice inventory coverage."""

from configparser import ConfigParser
import importlib.util
import json
from pathlib import Path
import re
import tempfile
import tomllib
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location(
    "release_license", Path(__file__).resolve().parents[1] / "scripts/build_release_license.py"
)
release_license = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_license)
ROOT = release_license.PROJECT_DIR

# Each of these libraries contains CrossPoint code covered by the root LICENSE.
FIRST_PARTY_LIBS = set("""
    AsciiText BlePageTurner Branding DeviceSecret FsHelpers GfxRenderer
    GifSupport GifToBmpConverter hal HttpHeader I18n ImageOps InflateReader
    JpegToBmpConverter KOReaderSync LibraryIndex Logging Memory
    PngDiagnostics PngToBmpConverter Serialization SerialInput TrustedTime Txt Utf8
    XmlParserUtils Xtc ZipFile
""".split())

# CrossPoint crates use the root LICENSE. Ported code has independent notices
# (RUST_PORT_NOTICES and licenses/borrowed-code.txt).
FIRST_PARTY_CRATES = {
    "crust-app", "crust-platform", "crust-settings", "crust-sys",
    "xp-core", "xp-display", "xp-ffi", "xp-gif", "xp-layout", "xp-shape", "xp-ui",
}


def lib_deps(config, section):
    """Read lib_deps via PlatformIO's section references and extends."""
    pending = ["env", section] if section.startswith("env:") else [section]
    while pending:
        section = pending.pop()
        raw = config.get(section, "lib_deps", fallback=None)
        if raw is None:
            parents = config.get(section, "extends", fallback="")
            pending.extend(parent for parent in re.split(r"[,\s]+", parents) if parent)
            continue
        for item in raw.splitlines():
            item = item.strip()
            reference = re.fullmatch(r"\$\{([^}]+)\.lib_deps\}", item)
            if reference:
                yield from lib_deps(config, reference[1])
            elif item:
                yield item
        return


class InventoryTest(unittest.TestCase):
    def test_every_release_environment_has_notices_for_lib_deps(self):
        config = ConfigParser(interpolation=None, inline_comment_prefixes=(";", "#"))
        config.read(ROOT / "platformio.ini", encoding="utf-8")
        environments = {
            section for section in config.sections()
            if re.fullmatch(r"env:(?:[\w-]+-)?gh_release(?:_rc)?", section)
        }
        for workflow in ("release.yml", "release_candidate.yml"):
            source = (ROOT / ".github/workflows" / workflow).read_text(encoding="utf-8")
            sections = {
                f"env:{name}" for name in re.findall(
                    r"^\s*(?:- )?(?:PIO_ENV|pio_env):\s+(\S+)", source, re.MULTILINE,
                )
            }
            self.assertTrue(sections, workflow)
            environments.update(sections)
        for environment in sorted(environments):
            with self.subTest(environment=environment):
                package_names = set()
                for dependency in lib_deps(config, environment):
                    _, separator, sdk_path = dependency.partition("=symlink://freeink-sdk/")
                    if separator:
                        # The pinned FreeInk SDK notice sections cover its libraries.
                        self.assertTrue((ROOT / "freeink-sdk" / sdk_path / "library.json").is_file(), dependency)
                        continue
                    package = re.split(r"\s*@|#", dependency, maxsplit=1)[0].rsplit("/", 1)[-1]
                    package_names.add(package.removesuffix(".git"))
                self.assertEqual(package_names, set(release_license.LIBRARY_NOTICES))
        for filename in release_license.SDK_NOTICES:
            if (ROOT / "freeink-sdk" / filename).is_file():
                continue
            if filename == "libs/assets/Icons/lucide/LICENSE":
                self.fail(
                    "Missing the SDK's Lucide submodule (freeink-sdk/libs/assets/Icons/lucide/LICENSE). "
                    "Use a local Lucide checkout containing the pinned commit. From the repository root run "
                    "GIT_ALLOW_PROTOCOL=file git -C freeink-sdk "
                    "-c submodule.libs/assets/Icons/lucide.url=/absolute/path/to/lucide "
                    "submodule update --init --no-fetch -- libs/assets/Icons/lucide",
                )
            self.fail(f"Missing freeink-sdk/{filename}. Check the pinned SDK checkout.")

    def test_every_local_library_has_a_reviewed_classification(self):
        libraries = {path.name for path in (ROOT / "lib").iterdir() if path.is_dir() and not path.name.startswith(".")}
        vendored = release_license.VENDORED_LIB_NOTICES
        self.assertFalse(FIRST_PARTY_LIBS & vendored.keys())
        self.assertEqual(libraries, FIRST_PARTY_LIBS | vendored.keys())
        for paths in vendored.values():
            for path in paths:
                self.assertTrue((ROOT / path).is_file(), path)

    def test_locked_firmware_crates_have_notices(self):
        # Follow the locked xp-ffi graph, a conservative union over release
        # targets and features. Include the version so an upgrade needs review.
        lock = tomllib.loads((ROOT / "rust/Cargo.lock").read_text(encoding="utf-8"))
        packages = {(item["name"], item["version"]): item for item in lock["package"]}
        self.assertEqual(len(packages), len(lock["package"]), "Duplicate package name and version")
        pending = ["xp-ffi"]
        visited = set()
        third_party = set()
        while pending:
            dependency = pending.pop()
            name_version = tuple(dependency.split()[:2])
            matches = [key for key in packages if key[:len(name_version)] == name_version]
            self.assertEqual(len(matches), 1, f"Cannot resolve locked dependency {dependency}")
            key = matches[0]
            if key in visited:
                continue
            visited.add(key)
            package = packages[key]
            if "source" in package or key[0] not in FIRST_PARTY_CRATES:
                third_party.add(key)
            pending.extend(package.get("dependencies", []))

        self.assertEqual(third_party, release_license.RUST_CRATE_NOTICES.keys())
        for (name, version), (directory, filenames) in release_license.RUST_CRATE_NOTICES.items():
            root = ROOT / directory
            if (root / "Cargo.toml").is_file():
                manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["package"]
                self.assertEqual((manifest["name"], manifest["version"]), (name, version))
            else:
                self.assertEqual(root.name, f"{name}-{version}")
            for filename in filenames:
                self.assertTrue((root / filename).is_file(), root / filename)


class SourceReferenceTest(unittest.TestCase):
    def test_registry_source_uses_installed_version(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            (path / ".piopm").write_text(json.dumps({
                "name": "Arduino-wolfSSL", "version": "5.7.2",
                "spec": {"owner": "wolfssl", "uri": None},
            }))
            self.assertEqual(
                release_license.source_reference(path),
                "https://dl.registry.platformio.org/download/wolfssl/library/"
                "Arduino-wolfSSL/5.7.2/Arduino-wolfSSL-5.7.2.tar.gz",
            )

    def test_framework_source_preserves_exact_archive_url(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            source_url = "https://example.org/core-3.3.11.tar.xz"
            (path / ".piopm").write_text(json.dumps({"spec": {"uri": source_url}}))
            self.assertEqual(release_license.source_reference(path), source_url)

    def test_missing_metadata_does_not_silently_omit_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaisesRegex(ValueError, "Missing source package metadata"):
                release_license.source_reference(Path(temporary))

    def test_sdk_mismatch_does_not_label_unrelated_sources_as_corresponding(self):
        with patch.object(release_license, "git", side_effect=["reader-sha", "pinned-sdk", "other-sdk"]):
            with self.assertRaisesRegex(ValueError, "SDK checkout differs"):
                release_license.build_license("default", "owner/reader", Path("packages"))

    def test_sdk_source_uses_the_url_recorded_in_the_firmware_revision(self):
        with patch.object(release_license, "git", return_value="https://github.com/example/sdk.git") as git:
            self.assertEqual(
                release_license.sdk_source_reference("pinned-sdk"),
                "https://github.com/example/sdk/tree/pinned-sdk",
            )
            git.assert_called_once_with("config", "--blob", "HEAD:.gitmodules", "--get", "submodule.freeink-sdk.url")


if __name__ == "__main__":
    unittest.main()
