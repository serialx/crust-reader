#!/usr/bin/env python3
"""Install an eink-qemu release and write its local emulator identity."""

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import platform
import re
import shlex
import shutil
import subprocess
import tarfile
import tempfile
from urllib.request import urlopen

from wire_identity import WIRE as WIRE_SOURCE, stamp


REPO = 'serialx/eink-qemu'
RELEASE_API = f'https://api.github.com/repos/{REPO}/releases'


def latest_version():
    with urlopen(f'{RELEASE_API}/latest', timeout=60) as response:
        return json.load(response)['tag_name']


def release_targets(system, machine):
    arch = {'arm64': 'aarch64', 'amd64': 'x86_64'}.get(machine, machine)
    if system not in ('Darwin', 'Linux') or arch not in ('aarch64', 'x86_64'):
        raise ValueError(f'Unsupported platform: {system} {machine}. '
                         'Use macOS or glibc Linux on ARM64 or x86-64.')
    cli_target, qemu_target = {
        'Darwin': ('apple-darwin', 'apple-darwin'),
        'Linux': ('unknown-linux-gnu', 'linux-gnu'),
    }[system]
    return f'{arch}-{cli_target}', f'{arch}-{qemu_target}'


def release_assets(version, targets):
    cli_target, qemu_target = targets
    return (
        f'eink-qemu-cli-{version}-{cli_target}.tar.xz',
        f'eink-qemu-riscv32-softmmu-{version}-{qemu_target}.tar.xz',
    )


def sha256(path):
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


def verify_checksum(path, expected):
    actual = sha256(path)
    if actual != expected:
        raise ValueError(f'SHA-256 mismatch for {path.name}: expected {expected}, got {actual}')


def release_checksums(lines, assets):
    checksums = {}
    for line in lines:
        if match := re.fullmatch(r'([a-fA-F0-9]{64}) [ *](\S+)', line.strip()):
            digest, name = match.groups()
            if name in checksums:
                raise ValueError(f'Duplicate checksum for {name}')
            checksums[name] = digest.lower()
    for asset in assets:
        if asset not in checksums:
            raise ValueError(f'Release checksum file has no SHA-256 for {asset}')
    return {asset: checksums[asset] for asset in assets}


def download(url, path, expected):
    with urlopen(url, timeout=60) as response, path.open('wb') as output:
        shutil.copyfileobj(response, output)
    verify_checksum(path, expected)


def unpack(archive, root):
    with tarfile.open(archive, 'r|xz') as tar:
        for entry in tar:
            name = PurePosixPath(entry.name)
            if name.is_absolute() or '..' in name.parts or not (entry.isdir() or entry.isfile()):
                raise ValueError(f'Unsupported entry in {archive.name}: {entry.name}')
            target = root / name
            if entry.isdir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with tar.extractfile(entry) as source, target.open('xb') as output:
                    shutil.copyfileobj(source, output)
                target.chmod(entry.mode & 0o777)


def build_wire(stage, system):
    flags = ['-bundle', '-undefined', 'dynamic_lookup'] if system == 'Darwin' else ['-shared', '-fPIC']
    cflags = shlex.split(subprocess.check_output(['pkg-config', '--cflags', 'glib-2.0'], text=True))
    libs = shlex.split(subprocess.check_output(['pkg-config', '--libs', 'glib-2.0'], text=True))
    subprocess.run(['cc', *flags, '-I', stage / 'qemu/include', *cflags, WIRE_SOURCE,
                    *libs, '-o', stage / 'qemu/plugins/wire.so'], check=True)


def install(out, version, assets, system):
    if out.exists() or out.is_symlink():
        raise FileExistsError(f'Output directory already exists: {out}')
    out.parent.mkdir(parents=True, exist_ok=True)
    release = f'https://github.com/{REPO}/releases/download/{version}'
    with urlopen(f'{release}/eink-qemu-{version}-checksum.sha256', timeout=60) as response:
        checksums = release_checksums(response.read().decode('utf-8').splitlines(), assets)
    with tempfile.TemporaryDirectory(dir=out.parent, prefix='.emulator-') as temp:
        work = Path(temp)
        stage = work / 'install'
        stage.mkdir()
        for asset, checksum in checksums.items():
            archive = work / asset
            download(f'{release}/{asset}', archive, checksum)
            unpack(archive, stage)

        build_wire(stage, system)
        cli_asset, qemu_asset = assets
        heap = 'libheaptrace.dylib' if system == 'Darwin' else 'libheaptrace.so'
        identity = {
            **stamp(stage / 'qemu/include'),
            'release_version': version,
            'cli_asset': cli_asset,
            'cli_asset_sha256': checksums[cli_asset],
            'qemu_asset': qemu_asset,
            'qemu_asset_sha256': checksums[qemu_asset],
        }
        for key, relative in {
            'cli': 'qemu/bin/eink-qemu',
            'qemu': 'qemu/bin/qemu-system-riscv32',
            'wire_plugin': 'qemu/plugins/wire.so',
            'heap_plugin': f'qemu/plugins/{heap}',
            'rom': 'qemu/share/qemu/esp32c3-rom.bin',
        }.items():
            path = stage / relative
            identity[key] = str(out / relative)
            identity[key + '_sha256'] = sha256(path)
            if key in ('cli', 'qemu'):
                reported = subprocess.check_output([path, '--version'], text=True)
                identity[key + '_version'] = reported.splitlines()[0]

        (stage / 'emulator-identity.json').write_text(json.dumps(identity, indent=2) + '\n')
        out.mkdir()
        stage.rename(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True, help='new installation directory')
    parser.add_argument('--version', help='release tag (default: latest GitHub release)')
    args = parser.parse_args()
    out = args.out.absolute()
    try:
        system, machine = platform.system(), platform.machine()
        targets = release_targets(system, machine)
        version = args.version if args.version is not None else latest_version()
        if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version):
            raise ValueError(f'Unsupported release tag {version!r}. Expected MAJOR.MINOR.PATCH.')
        install(out, version, release_assets(version, targets), system)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError) as exc:
        parser.exit(1, f'Emulator setup failed: {exc}\n')
    print(out / 'emulator-identity.json')


if __name__ == '__main__':
    main()
