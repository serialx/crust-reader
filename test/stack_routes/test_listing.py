"""Check the disassembly reader without a toolchain or an ELF."""

import io
import unittest
from unittest.mock import MagicMock, patch

import linked
import screen_stack
import test_settings_rows


OWNER = "<xp_ffi::app::settings::section::Editor>::activate"
CHOICE = "<xp_ffi::app::settings::section::Editor>::show::choose"
MOVE = "422df448:\t00028293          \tmv\tt0,t0\n"
LOAD = f"422df448:\t00028293          \taddi\tt0,t0,0 # 422de000 <{CHOICE}>\n"


class Listing(unittest.TestCase):
    def test_choice_is_visible_to_initializer_and_omission_check(self):
        lines = list(linked._listing([MOVE], [LOAD]))
        self.assertEqual(lines, [LOAD])
        image = screen_stack.Image.__new__(screen_stack.Image)
        image.blocks = {OWNER: f"422df400 <{OWNER}>:\n" + lines[0]}
        image.frame = {}
        self.assertEqual(image.initializer(OWNER, CHOICE), [LOAD.strip()])
        with patch.object(image, "one", side_effect=lambda prefix: prefix):
            checks = test_settings_rows.omissions(image)
        (caller, pattern), = [(n, p) for n, p, name in checks if name == "popup choice"]
        self.assertEqual(caller, OWNER)
        self.assertRegex(lines[0].rstrip(), pattern)
        self.assertNotRegex(MOVE, pattern)

    def test_target_without_symbol(self):
        line = "422df448: 00028293 addi t0,t0,0 # 3c355000\n"
        self.assertEqual(list(linked._listing([MOVE], [line])), [line])

    def test_keep_unrelated_instructions_and_text(self):
        for plain, expanded in [
            ("14: 00070713 mv a4,a4\n", "14: 00070713 addi a4,a4,0\n"),
            ("14: 00058513 mv a0,a1\n", "14: 00058513 addi a0,a0,0 # 3c355000\n"),
            (MOVE, LOAD.replace("t0,t0", "t1,t1")),
            (MOVE, LOAD.replace("t0,t0,0", "t0,t0,1")),
            (MOVE, LOAD.replace("# 422de000", "# missing")),
            ("422df448: 17628293 addi t0,t0,374 # 422de176 <name>\n", LOAD),
            ("422de000 <name>:\n", LOAD),
            ("\n", LOAD),
        ]:
            with self.subTest(plain=plain, expanded=expanded):
                self.assertEqual(list(linked._listing([plain], [expanded])), [plain])

    def test_keep_compressed_move(self):
        short = "422df448: 8296 mv t0,t0\n"
        self.assertEqual(list(linked._listing([short], [LOAD])), [short])

    def test_reject_different_encoding_at_same_address(self):
        with self.assertRaisesRegex(linked.ConfigError, "422df448"):
            list(linked._listing([MOVE], [LOAD.replace("00028293", "00128293")]))

    def test_reject_different_address_column(self):
        with self.assertRaisesRegex(linked.ConfigError, "422df448"):
            list(linked._listing([MOVE], ["0" + LOAD]))

    def test_join_by_address_preserves_the_whole_listing(self):
        plain, expanded, expected = [], ["extra header\n"], []
        for i in range(150):
            pc = f"{0x42000000 + 4 * i:x}"
            header = f"{pc} <fn{i}>:\n"
            move = MOVE.replace("422df448", pc)
            load = LOAD.replace("422df448", pc)
            plain.extend([header, move, "\n"])
            expanded.append(load if i % 3 == 0 else load.partition(" #")[0] + "\n")
            expected.extend([header, load if i % 3 == 0 else move, "\n"])
        self.assertEqual(list(linked._listing(iter(plain), iter(expanded))), expected)

    def test_second_objdump_failure_stops_the_reader(self):
        with patch.object(linked.sp, "Popen", side_effect=[process(MOVE), process(LOAD, 1)]) as start:
            reader = linked._Disassembly("rv-", "image", "c3")
            with self.assertRaisesRegex(linked.ConfigError, "no-aliases"):
                list(iter(reader.stdout.readline, ""))
            self.assertEqual(start.call_args.args[0], ["rv-objdump", "-d", "-C", "-M", "no-aliases", "image"])

    def test_xtensa_reads_only_the_plain_listing(self):
        with patch.object(linked.sp, "Popen", return_value=process(MOVE)) as start:
            reader = linked._Disassembly("xt-", "image", "s3")
            self.assertEqual(list(iter(reader.stdout.readline, "")), [MOVE])
            self.assertEqual(reader.wait(), 0)
            start.assert_called_once_with(["xt-objdump", "-d", "-C", "image"], stdout=linked.sp.PIPE, text=True)


def process(text, status=0):
    proc = MagicMock(stdout=io.StringIO(text), returncode=status)
    proc.__enter__.return_value = proc
    proc.wait.return_value = status
    return proc
