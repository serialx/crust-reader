"""Stored-file comparison of the version 1 sleep overlay."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

from lane_kit.B.E.fat35 import stored_files


NAME = '/.crosspoint/sleep_123.ovl'


def overlay(time=1, pixel=0, width=792, height=528, source_crc=42):
    header = struct.pack('<4sHHHBBQIII', b'OVLF', 1, width, height, 0, 1, 123, 512, time, source_crc)
    body = header + bytes([pixel]) + bytes(width * height // 8 * 3 - 1)
    return body + struct.pack('<I', zlib.crc32(body))


class StoredOverlay(unittest.TestCase):
    def test_version_one_only(self):
        for data in (overlay(), overlay(width=800, height=480)):
            result = stored_files([(NAME, data, set())])
            self.assertEqual(result['normalized_overlays'], [NAME])
            for path, invalid in [(NAME + '.tmp', data), (NAME.upper(), data), ('/sleep_123.ovl', data),
                                  ('/.crosspoint/sleep_456.ovl', data), (NAME, data[:-1]),
                                  (NAME, data[:-1] + bytes([data[-1] ^ 1])), (NAME, overlay(width=800))]:
                self.assertEqual(stored_files([(path, invalid, set())]),
                                 {'files': {path: hashlib.sha256(invalid).hexdigest()}})

    def test_time_and_crc_only(self):
        with tempfile.TemporaryDirectory() as folder:
            roots = [Path(folder) / side for side in ('parent', 'candidate')]
            command = [sys.executable, Path(__file__).parent / 'lane_kit/lanes.py', 'compare', *roots]

            def save(root, data):
                result = stored_files([(NAME, data, set())])
                path = root / 'results/sleep+x3-o0-d0-sl3-oom.json'
                path.parent.mkdir(exist_ok=True, parents=True)
                path.write_text(json.dumps(dict(result, case='sleep/x3-o0-d0-sl3-oom', timing=[], heap=[])))

            save(roots[0], overlay())
            save(roots[1], overlay(time=2))
            output = subprocess.check_output(command, text=True)
            self.assertIn(NAME, output)
            self.assertIn('source FAT time and trailing CRC', output)
            for data in (overlay(time=2, pixel=1), overlay(time=2, source_crc=43)):
                save(roots[1], data)
                bad = subprocess.run(command, capture_output=True, text=True)
                self.assertEqual(bad.returncode, 1)
                self.assertIn('DIFFERS files', bad.stdout)
