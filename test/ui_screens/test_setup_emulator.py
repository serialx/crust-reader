import hashlib
from io import BytesIO
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from setup_emulator import download, latest_version, release_assets, release_checksums, release_targets


class EmulatorSetupTest(unittest.TestCase):
    def test_latest_uses_the_release_api(self):
        with patch('setup_emulator.urlopen', return_value=BytesIO(b'{"tag_name":"1.2.3"}')) as request:
            self.assertEqual(latest_version(), '1.2.3')
        request.assert_called_once_with('https://api.github.com/repos/serialx/eink-qemu/releases/latest',
                                        timeout=60)

    def test_release_platforms(self):
        cases = [
            ('Darwin', 'arm64', 'aarch64-apple-darwin', 'aarch64-apple-darwin'),
            ('Darwin', 'x86_64', 'x86_64-apple-darwin', 'x86_64-apple-darwin'),
            ('Linux', 'aarch64', 'aarch64-unknown-linux-gnu', 'aarch64-linux-gnu'),
            ('Linux', 'amd64', 'x86_64-unknown-linux-gnu', 'x86_64-linux-gnu'),
        ]
        for system, machine, cli, qemu in cases:
            with self.subTest(system=system, machine=machine):
                self.assertEqual(release_assets('1.2.3', release_targets(system, machine)), (
                    f'eink-qemu-cli-1.2.3-{cli}.tar.xz',
                    f'eink-qemu-riscv32-softmmu-1.2.3-{qemu}.tar.xz',
                ))

    def test_refuses_unsupported_platform(self):
        for system, machine in [('Windows', 'AMD64'), ('Linux', 'riscv64')]:
            with self.subTest(system=system, machine=machine):
                with self.assertRaisesRegex(ValueError, f'Unsupported platform: {system} {machine}'):
                    release_targets(system, machine)

    def test_release_checksum_entries(self):
        wanted, other = 'a' * 64, 'b' * 64
        lines = [f'{other}  other.tar.xz', '# release asset', f'{wanted} *asset.tar.xz']
        self.assertEqual(release_checksums(lines, ['asset.tar.xz']), {'asset.tar.xz': wanted})
        with self.assertRaisesRegex(ValueError, 'no SHA-256 for missing.tar.xz'):
            release_checksums(lines, ['missing.tar.xz'])
        with self.assertRaisesRegex(ValueError, 'Duplicate checksum for asset.tar.xz'):
            release_checksums(lines + [lines[-1]], ['asset.tar.xz'])

    def test_download_refuses_wrong_checksum(self):
        with tempfile.TemporaryDirectory() as temp:
            dest = Path(temp) / 'asset.tar.xz'
            content = b'emulator'
            digest = hashlib.sha256(content).hexdigest()
            with patch('setup_emulator.urlopen', side_effect=lambda *_args, **_kw: BytesIO(content)):
                download('https://example.invalid/asset', dest, digest)
                self.assertEqual(dest.read_bytes(), content)
                with self.assertRaisesRegex(ValueError, 'SHA-256 mismatch for asset.tar.xz'):
                    download('https://example.invalid/asset', dest, '0' * 64)
