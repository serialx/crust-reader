"""Portable wire identity. Host headers and the local binary are diagnostics."""
from functools import lru_cache
import hashlib
import json
from pathlib import Path
import shlex
import subprocess

WIRE = Path(__file__).resolve().parent.parent / 'panel_reference/wire.c'


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def key(value):
    data = json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':'))
    return hashlib.sha256(data.encode()).hexdigest()


@lru_cache
def wire_dependencies(include):
    # Same include paths as setup_emulator.build_wire. Ask the compiler for
    # transitive dependencies too. Never put installation paths in the key.
    try:
        flags = shlex.split(subprocess.check_output(['pkg-config', '--cflags', 'glib-2.0'], text=True))
        deps = subprocess.check_output(['cc', '-M', '-I', include, *flags, WIRE], text=True)
    except subprocess.CalledProcessError as exc:
        raise ValueError('cannot identify wire plugin headers') from exc
    paths = shlex.split(deps.split(':', 1)[1].replace('\\\n', ' '))
    qemu, host = [], []
    for path in map(Path, paths):
        if path == WIRE or path.name == 'SDKSettings.json':
            continue
        if path.is_relative_to(include):
            qemu.append(path)
        else:
            host.append((path.name, sha(path)))
    if not qemu:
        raise ValueError('missing QEMU wire plugin headers')
    return qemu, key(sorted(host))


def stamp(include):
    headers, host = wire_dependencies(include)
    qemu = key(sorted((str(p.relative_to(include)), sha(p)) for p in headers))
    return dict(wire_source_sha256=sha(WIRE), wire_qemu_headers_sha256=qemu,
                wire_host_headers_sha256=host)


# The two reviewed Darwin builds of 0.12.0 predate source stamps. Never
# infer the source of an arbitrary old binary from the current checkout.
LEGACY = {
    '93790e9c4270100b0a05e669500c71b54ca85d4939a3fabf3a117ed2e0f3f439',
    '6373374ee2a242fdca30415c380f2f6c3b3f4835ee3b82ab0dfb4695be4b3651',
}


def comparison_key(identity):
    fields = ('wire_source_sha256', 'wire_qemu_headers_sha256')
    if any(k in identity for k in fields):
        if not all(identity.get(k) for k in fields):
            raise ValueError('Incomplete wire source identity')
        return tuple(identity[k] for k in fields)
    binary = identity.get('wire_plugin_sha256')
    if (binary in LEGACY and identity['release_version'] == '0.12.0'
            and identity.get('qemu_asset_sha256') ==
            '90d41ea50b3749ef1bec2ea29d9b331f03a585ad3c7126c495db60a51f723362'):
        return ('8cc51a09edd609621955d5f1152f9256ea512dd568f99b9ccb64287954ec668b',
                '2a637486365ca2f013d1eba26cec54c2ce4b838f04b0895b8696b05d4d3cdf57')
    return (binary,)
