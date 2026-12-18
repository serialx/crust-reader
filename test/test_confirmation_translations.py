"""Confirmation headings are translated questions, not concatenated button labels."""
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from gen_i18n import parse_yaml_file


class ConfirmationTranslationsTest(unittest.TestCase):
    def test_spanish_questions_include_both_marks(self):
        values = parse_yaml_file(str(ROOT / "lib/I18n/translations/spanish.yaml"))
        for key in ("STR_DELETE_ITEM_CONFIRM", "STR_SET_SLEEP_COVER_CONFIRM"):
            with self.subTest(key=key):
                self.assertTrue(values[key].startswith("¿"))
                self.assertTrue(values[key].endswith("?"))

    def test_all_locales_have_explicit_confirmation_headings(self):
        for path in (ROOT / "lib/I18n/translations").glob("*.yaml"):
            values = parse_yaml_file(str(path))
            with self.subTest(language=path.stem):
                for key in ("STR_DELETE_ITEM_CONFIRM", "STR_SET_SLEEP_COVER_CONFIRM"):
                    self.assertTrue(values[key])
                    self.assertEqual(values[key], values[key].strip())

    def test_partial_locales_do_not_freeze_english_button_labels(self):
        for language in ("danish", "dutch", "finnish", "romanian"):
            values = parse_yaml_file(str(ROOT / f"lib/I18n/translations/{language}.yaml"))
            with self.subTest(language=language):
                self.assertNotEqual(values["STR_SET_SLEEP_COVER_CONFIRM"], "Set Cover?")
                self.assertNotEqual(values["STR_DELETE_ITEM_CONFIRM"], "Delete?")

    def test_persian_questions_use_native_punctuation(self):
        values = parse_yaml_file(str(ROOT / "lib/I18n/translations/persian.yaml"))
        for key in ("STR_DELETE_ITEM_CONFIRM", "STR_SET_SLEEP_COVER_CONFIRM"):
            with self.subTest(key=key):
                self.assertTrue(values[key].endswith("؟"))
                self.assertNotIn("?", values[key])

    def test_callers_use_complete_question_keys(self):
        files = (ROOT / "rust/crates/xp-ffi/src/app/files/mod.rs").read_text()
        self.assertIn("heading: translate(STR_DELETE_ITEM_CONFIRM)", files)
        library = (ROOT / "rust/crates/xp-ffi/src/app/library_list/session.rs").read_text()
        self.assertRegex(library, r"heading:\s*label\(if delete \{\s*STR_DELETE_ITEM_CONFIRM\s*\} else \{\s*STR_REMOVE_FROM_RECENTS")
        for filename, dialog, key in (
            ("src/activities/util/BmpViewerActivity.cpp", "ConfirmationActivity", "STR_SET_SLEEP_COVER_CONFIRM"),
        ):
            with self.subTest(filename=filename):
                text = (ROOT / filename).read_text()
                normalized = re.sub(r"\(\s+", "(", " ".join(text.split()))
                self.assertIn(
                    f"makeUniqueNoThrow<{dialog}>(renderer, mappedInput, tr({key}),",
                    normalized,
                )
                self.assertNotIn('tr(STR_DELETE) + std::string("? ")', text)
                self.assertNotIn('tr(STR_SET_SLEEP_COVER) + std::string("?")', text)


if __name__ == "__main__":
    unittest.main()
