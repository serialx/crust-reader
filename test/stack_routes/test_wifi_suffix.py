"""The read-only flag proof accepts exactly two reviewed long-name open shapes."""

import unittest
from unittest.mock import patch

import linked
import wifi_suffix as wifi


# Excerpts from the R1 check and release builds: O_CREAT, the null
# callback branch, and the end of FatFile::open. Keep the other flags fixed.
CHECK = f"""42025a28: 200bf713 andi a4,s7,512
42025bba: cb8d beqz a5,42025bec <{wifi.LFN}+0x268>
42025c20: b371 j 420259ac <{wifi.LFN}+0x28>"""

DATED = f"""4205f1e8: 200bf713 andi a4,s7,512
4205f37a: c7a5 beqz a5,4205f3e2 <{wifi.LFN}+0x29e>
4205f3e0: b371 j 4205f16c <{wifi.LFN}+0x28>
4205f3e2: 02100713 li a4,33
4205f3e6: 05c00793 li a5,92
4205f3ea: 00ea0823 sb a4,16(s4)
4205f3ee: 00fa08a3 sb a5,17(s4)
4205f3f2: 00ea0c23 sb a4,24(s4)
4205f3f6: 00fa0ca3 sb a5,25(s4)
4205f3fa: 00ea0923 sb a4,18(s4)
4205f3fe: 00fa09a3 sb a5,19(s4)
4205f402: b76d j 4205f3ac <{wifi.LFN}+0x268>"""


def proof(body):
    others = "".join(f"42000000 <{name}>:\n42000000: 8082 ret\n\n" for name in wifi.FLAGS[:-1])
    return wifi.flag_proof(others + f"42000000 <{wifi.LFN}>:\n{body}\n\n")


class DefaultDate(unittest.TestCase):
    def check(self, body, release):
        # Use the two excerpt digests in place of the full bodies.
        entry = "xp_native_sd_file_open"
        calls = {entry: [wifi.OPEN, wifi.SIZE]}
        prefixes = {"routes": {"wifi": {"frames": [{"name": entry}]}}}
        members = {name: [1] for name in (*calls[entry], "pathToFileName", "perimanGetTypeName")}
        record = dict(read_only=proof(CHECK), definitions=members)
        with patch.object(wifi, "DATED_LFN", proof(DATED)[wifi.LFN]), \
                patch.object(wifi, "inventory", return_value=(calls, dict(read_only=proof(body)))):
            wifi.check(None, prefixes, record, gh_release=release)

    def test_check_build_only_for_default(self):
        self.check(CHECK, False)
        with self.assertRaisesRegex(linked.ConfigError, "Requalify Wi-Fi suffix: changed read_only"):
            self.check(CHECK, True)

    def test_same_proof_through_2107(self):
        for high in (92, 94, 254):
            with self.subTest(high=high):
                body = DATED.replace("a5,92", f"a5,{high}")
                self.assertEqual(proof(DATED), proof(body))
                self.check(body, False)
                self.check(body, True)

    def test_only_the_year_can_change(self):
        for old, new in (("a5,92", "a5,90"), ("a5,92", "a5,93"), ("a5,92", "a5,256"),
                         ("a4,33", "a4,34"), ("a4,s7,512", "a4,s7,256"), ("+0x29e", "+0x268"),
                         ("sb a5,19(s4)", "sb a4,19(s4)"), ("+0x268", "+0x26a")):
            for release in (False, True):
                with self.subTest(new=new, release=release), self.assertRaisesRegex(
                        linked.ConfigError, "Requalify Wi-Fi suffix: changed read_only"):
                    self.check(DATED.replace(old, new), release)


if __name__ == "__main__":
    unittest.main()
