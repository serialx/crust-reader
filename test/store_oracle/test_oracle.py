"""Independent assertions and four negative controls on actual oracle records."""
from io import BytesIO
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import build
from corpus import case, generated, NATIVE, PLAIN, seeds, settings, upgrades
from run import compare, Difference, ORACLE, OUT, verify


def records(*lines):
    data = ('\n'.join(lines) + '\n').encode()
    return subprocess.check_output([ORACLE], input=data).splitlines(keepends=True)


def files(row):
    return {item.split(b' ')[1].decode(): bytes.fromhex(item.split(b' ')[2].decode())
            for item in row.rstrip(b'\n').split(b'\t') if item.startswith(b'file ')}


def document(row):
    return json.loads(next(iter(files(row).values())))


class Oracle(unittest.TestCase):
    def test_reject_wrong_pin_and_unreached_refusal(self):
        with patch.object(build, 'TLS', '0' * 40), self.assertRaisesRegex(SystemExit, 'Wrong dependency'):
            build.build(OUT)
        for line in ('keys unknown - - save', 'keys ko 0 - load', 'keys ko - - load@rust900'):
            bad = subprocess.run([ORACLE], input=line.encode(), capture_output=True)
            self.assertNotEqual(bad.returncode, 0)

    def test_counting(self):
        with patch('corpus.subprocess.check_output', return_value='0 0 0\n'), self.assertRaises(ValueError):
            with patch('corpus.inputs', return_value=()):
                list(generated(ORACLE))

    def test_settings_profiles_and_plugin_probe(self):
        for board in ('keys', 'touch'):
            _, saved = records(case('settings', settings(board), board=board))
            self.assertEqual(set(document(saved)), set(settings(board)))
        row, = records(case('settings', {}, 'load', board='plugin'))
        self.assertEqual(document(row)['pluginsEnabled'], 1)
        self.assertEqual(files(row)['/plugins/fixture/plugin.js'], b'')

    def test_known_upgrades_and_failed_resave(self):
        for name, old in upgrades().items():
            with self.subTest(name=name):
                first, saved, second = records(case(name, old, 'load save load'))
                self.assertIn(b'io write/', first)
                self.assertEqual(files(first), files(saved))
                self.assertNotIn(b'io write/', second)
                self.assertNotIn(b'"password":', next(iter(files(first).values())))
                failed, = records(case(name, old, 'load@rename2'))
                self.assertTrue(failed.startswith(b'1\t'))
                self.assertEqual(document(failed), old)
                self.assertIn(b'Failed to resave'.hex().encode(), failed)
        self.assertEqual(document(records(case('ko', upgrades()['ko'], 'load'))[0])['serverUrl'],
                         'https://sync.koreader.rocks:443')

    def test_card_faults_and_lock(self):
        for name, seed in seeds().items():
            with self.subTest(name=name):
                for fault in ('short', 'full', 'rename1', 'rename2', 'sync', 'close'):
                    row, = records(case(name, seed, f'save@{fault}'))
                    self.assertTrue(row.startswith(b'0\t'))
                    self.assertEqual(len(files(row)), 1)
                    self.assertEqual(document(row), seed)
                failed, load = records(case(name, seed, 'save@rollback load'))
                self.assertTrue(next(iter(files(failed))).endswith('.bak'))
                self.assertTrue(load.startswith(b'0\t'))
                if name in NATIVE:
                    read, write = records(case(name, seed, 'load@lock save@lock'))
                    self.assertEqual(read.count(b'io locked '), 1)
                    self.assertEqual(write.count(b'io locked '), 3)

    def test_hidden_and_integrity(self):
        for name in ('wifi', 'ko', 'opds', 'tokens', 'lcp', 'device'):
            seed = seeds()[name]
            plain = dict(lcp=b'b' * 64, device=b'c' * 64).get(name, PLAIN)
            row, saved = records(case(name, seed))
            self.assertIn(b'field ' + plain.hex().encode(), row.rstrip(b'\n').split(b'\t'))
            self.assertNotIn(plain, next(iter(files(saved).values())))
        seed = seeds()['wifi']
        cred = seed['credentials'][0]
        encoded = cred['password_obf']
        cred['password_obf'] = ('A' if encoded[0] != 'A' else 'B') + encoded[1:]
        row, = records(case('wifi', seed, 'load'))
        self.assertEqual(document(row)['credentials'], [])
        self.assertIn(b'checksum mismatch'.hex().encode(), row)

    def test_refused_decode_still_reports_success(self):
        for name, op, key, before in [('device', 'load@rust2', 'priv_obf', b'c' * 64),
                                      ('opds', 'reload@rust1', 'password_obf', PLAIN)]:
            row, saved = records(case(name, seeds()[name], op + ' save'))
            self.assertTrue(row.startswith(b'1\t'))
            self.assertNotIn(b'field ' + before.hex().encode(), row.rstrip(b'\n').split(b'\t'))
            self.assertIn(f'"{key}":""'.encode(), next(iter(files(saved).values())))

    @unittest.skipUnless((OUT / 'candidate').exists(), 'build the STORE1 driver first')
    def test_decode_refusals_and_retry(self):
        changes = json.loads(Path(__file__).with_name('repair.json').read_text())
        for name, op in [('device', 'load@rust2'), ('opds', 'reload@rust1'), ('opds', 'reload@rust2')]:
            retry = op.split('@')[0]
            line = case(name, seeds()[name], op + ' save')
            key = hashlib.sha256((line + '\n').encode()).hexdigest()
            expected = [r.encode().replace(b'{input}', line.split()[2].encode()) for r in changes.pop(key)]
            commands = (line + ' ' + retry + ' save\n').encode()
            rows = subprocess.check_output([OUT / 'candidate'], input=commands).splitlines()
            # Compare without a diff containing any credential bytes.
            self.assertTrue(rows[:2] == expected)
            self.assertTrue(rows[2:] == [r.rstrip(b'\n') for r in records(case(name, seeds()[name], retry + ' save'))])
            with tempfile.TemporaryDirectory(dir=OUT) as temp:
                path = Path(temp) / 'commands'
                path.write_text(line + '\n')
                original = BytesIO(b''.join(records(line)))
                with self.assertRaises(Difference):
                    compare(path, original, BytesIO(original.getvalue()), {key: [r.decode() for r in expected]})
        self.assertFalse(changes)

    @unittest.skipUnless((OUT / 'candidate').exists(), 'build the STORE1 driver first')
    def test_enrollment_and_browser_saves(self):
        def live(name, payload, ops):
            line = (case(name, payload, ops) + '\n').encode()
            return subprocess.check_output([OUT / 'candidate'], input=line).splitlines()

        first, blocked, retry, cached = live('device', seeds()['device'], 'ensure@rust2 save ensure ensure')
        self.assertTrue(first.startswith(b'memory\t') and blocked.startswith(b'0\tfile '))
        self.assertTrue(files(first) == files(blocked) == files(retry))
        self.assertTrue(retry.startswith(b'1\tio ') and cached.startswith(b'1\tfile '))
        # Neither a missing file nor a damaged document should block enrollment.
        for original in (None, b'{', {}):
            first, cached = live('device', original, 'ensure ensure')
            self.assertTrue(first.startswith(b'1\t') and b'io ' not in cached)
        first, blocked, retry = live('opds', seeds()['opds'], 'reload@rust1 browser-put reload')
        self.assertTrue(first.startswith(b'memory\t') and blocked.startswith(b'0\tfile '))
        self.assertTrue(files(first) == files(blocked) == files(retry))
        self.assertTrue(retry.startswith(b'1\tio '))

    def test_live_mutation_survives_failed_save(self):
        for name, op, result in [('ko', 'erase', b'void'), ('recent', 'erase', b'1'),
                                 ('wifi', 'put', b'0'), ('tokens', 'put', b'0'),
                                 ('opds', 'put', b'0'), ('lcp', 'put', b'0')]:
            with self.subTest(name=name):
                seed = seeds()[name]
                first, failed, retry = records(case(name, seed, f'load {op}@full save'))
                self.assertEqual(failed.split(b'\t')[0], result)
                self.assertEqual(files(first), files(failed))
                self.assertNotEqual(document(first), document(retry))

    def test_nvs_cache_and_retry(self):
        failed, retry, cached = records(case('secret', None, 'get@commit get get'))
        self.assertFalse(files(failed))
        self.assertEqual(files(retry), {'devid/secret': bytes(range(17, 49))})
        self.assertNotIn(b'io ', cached)
        self.assertEqual(files(retry), files(cached))

    def test_four_planted_faults(self):
        commands = [case('settings', None, 'pair'), case('wifi', upgrades()['wifi'], 'load'),
                    case('state', seeds()['state'], 'load@rust0')]
        pair, upgrade, refused = records(*commands)
        self.assertTrue(refused.startswith(b'0\t'))
        fields = pair.rstrip(b'\n').split(b'\t')
        writes = [i for i, part in enumerate(fields) if part.startswith(b'io write/')]
        a, b = writes
        fields[a], fields[b] = fields[b], fields[a]
        swapped = b'\t'.join(fields) + b'\n'
        changed = pair.replace(b'7b22', b'7b23', 1)
        missing = upgrade[:upgrade.index(b'\tio mkdir')] + upgrade[upgrade.index(b'\tfile '):]
        faults = {'one byte': (0, changed), 'write order': (0, swapped),
                  'upgrade save': (1, missing), 'allocation result': (2, b'1' + refused[1:])}
        with tempfile.TemporaryDirectory(dir=OUT) as tmp:
            path = Path(tmp) / 'commands'
            path.write_text('\n'.join(commands) + '\n')
            self.assertEqual(verify(path, ORACLE), 3)
            original = [pair, upgrade, refused]
            for label, (i, replacement) in faults.items():
                with self.subTest(label=label):
                    mutant = original.copy()
                    mutant[i] = replacement
                    with self.assertRaisesRegex(Difference, f'line {i + 1},'):
                        compare(path, BytesIO(b''.join(original)), BytesIO(b''.join(mutant)))
            for bad in (original[:-1], original + [pair]):
                with self.assertRaises(Difference):
                    compare(path, BytesIO(b''.join(original)), BytesIO(b''.join(bad)))


if __name__ == '__main__':
    unittest.main()
