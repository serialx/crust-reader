"""Small, local examples of a reviewed reading and a fixture-port control."""
import json
from pathlib import Path
import tempfile
import unittest

import reading_proof as proof


def write(path, value):
    path.write_text(json.dumps(value))
    return proof.capture.sha(path)


class ReadingTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.case = 'x3-o0-d0-reader'
        self.folder = self.root / 'c/runs' / self.case
        self.run = self.folder / 'run'
        self.run.mkdir(parents=True)
        (self.root / 'proof/c').mkdir(parents=True)
        self.log = self.run / 'log.txt'
        self.log.write_text('rst: power\nEntering activity: Boot\n')
        self.images = {'c': {'image': {'traced': {'firmware.bin': 'new'}}}}
        row = dict(profile='image', image={'firmware.bin': 'new'}, marks=1, shots=0,
                   events=write(self.run / 'run.jsonl', dict(step='heap', heaps=[])),
                   log=proof.capture.sha(self.log), trace=write(self.run / 'trace.bin', 1),
                   coverage=write(self.folder / 'run.coverage', 2))
        self.record = dict(case=self.case, side='c', proof=None, path=str(self.folder), runs=[row], logs=1,
                           case_sha=write(self.folder / 'val.json', dict(case=self.case, slot=2)))

    def check(self):
        write(self.root / 'proof/c' / (self.case + '.json'), self.record)
        return proof.audit(self.root, self.case, 'c', self.images, False)

    def test_reviewed_side_image_and_trace(self):
        self.assertEqual(self.check()['runs'][0]['image'], 'new')
        self.record['side'] = 'p'
        with self.assertRaisesRegex(ValueError, 'side'):
            self.check()
        self.record['side'] = 'c'
        self.record['runs'][0]['image']['firmware.bin'] = 'old'
        with self.assertRaisesRegex(ValueError, 'image'):
            self.check()
        self.record['runs'][0]['image']['firmware.bin'] = 'new'
        (self.run / 'trace.bin').unlink()
        with self.assertRaisesRegex(ValueError, 'incomplete'):
            self.check()

    def test_launch_and_refusal(self):
        base = self.root / 'inputs/c'
        base.mkdir(parents=True)
        image = self.images['c']['image']['traced']
        image['firmware.elf'] = 'elf'
        self.record['runs'][0]['image'] = image
        data = write(base / (self.case + '.jsonl'), dict(image=image, output=str(self.run)))
        self.record['proof'] = write(base / (self.case + '.proof.json'), dict(case=self.case, side='c', inputs=data))
        self.assertEqual(self.check()['binding'], 'launch')
        (self.folder / 'refusal').touch()
        with self.assertRaisesRegex(ValueError, 'refused launch'):
            self.check()
        (base / (self.case + '.jsonl')).write_text('changed')
        with self.assertRaisesRegex(ValueError, 'changed'):
            self.check()

    def test_stale_second_boot_and_scripted_crash(self):
        case = 'toast/sleep-crash-all-x3-0'
        log = self.log.read_text() + 'Entering activity: Crash\nEntering activity: Sleep\n'
        self.log.write_text(log)
        self.assertEqual(proof.guest(self.log, case)['crashes'], 1)
        with self.assertRaisesRegex(ValueError, 'unexpected'):
            proof.guest(self.log, self.case)
        for extra in ['rst: power\nfailed verification after copy', 'Guru Meditation Error', 'rst: software',
                      'Entering activity: Crash']:
            self.log.write_text(log + extra)
            with self.assertRaises(ValueError):
                proof.guest(self.log, case)

    def test_port_fields_only(self):
        def fixture(slot, other='a', host=None):
            port = 19300 + slot
            call = dict(headers=[['Host', f'fixture:{host or port}'], ['Other', other]])
            write(self.folder / 'result.json', dict(calls=[call]))
            digest = write(self.folder / 'device.json', f'http://fixture:{port}/')
            write(self.folder / 'all-files.json', {'/device.json': digest})
            return proof.fixture(self.folder, 'service/x3-o0-d0-login', slot)['normalized']
        self.assertEqual(fixture(1), fixture(2))
        self.assertNotEqual(fixture(1), fixture(2, 'b'))
        with self.assertRaisesRegex(ValueError, 'Host'):
            fixture(1, host=19302)

    def test_missing_final_bytes_require_same_slot_and_digest(self):
        case = 'opds/x3-o0-d0-sign-in'
        write(self.folder / 'all-files.json', {'/opds.json': 'original'})
        with self.assertRaisesRegex(ValueError, 'missing final'):
            proof.fixture(self.folder, case, 1)
        write(self.root / 'val.json', dict(case=case, slot=1))
        write(self.root / 'post-digest.json', dict(raw='original', normalized='0'*64, count=1, positions=[57]))
        self.assertEqual(proof.fixture(self.folder, case, 1, self.root)['positions'], [[57]])
        with self.assertRaisesRegex(ValueError, 'wrong final'):
            proof.fixture(self.folder, case, 2, self.root)
        write(self.folder / 'all-files.json', {'/opds.json': 'different'})
        with self.assertRaisesRegex(ValueError, 'wrong final'):
            proof.fixture(self.folder, case, 1, self.root)
