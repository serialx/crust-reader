"""The HTTP diagnostic callback and its two bindings must retire together."""
from unittest import TestCase, main

from linked import ConfigError
from network_diagnostic import CATALOG, COMMON, OLD, rebind


class HttpDiagnostic(TestCase):
    def test_leftovers(self):
        for offender in (CATALOG, COMMON):
            with self.subTest(caller=offender):
                rows = {n: {"targets": [OLD] if n == offender else []} for n in (CATALOG, COMMON)}
                with self.assertRaisesRegex(ConfigError, "still bound"):
                    rebind({}, {}, {}, {}, rows)
        rows = {n: {"targets": []} for n in (CATALOG, COMMON)}
        with self.assertRaisesRegex(ConfigError, "still linked"):
            rebind({}, {OLD: {}}, {}, {}, rows)


if __name__ == "__main__":
    main()
