#!/usr/bin/env python3
"""Exercise production dictionary publication and font reader recovery."""
import argparse
import pathlib
import struct
import subprocess
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[2]


def extract_definition(output):
    # Compile the production methods without unrelated index/UI dependencies.
    source = (ROOT / 'src/util/Dictionary.cpp').read_text()
    parts = [line for line in source.splitlines() if line.startswith('constexpr ') and
             ('DICT_TMP_FILE =' in line)]
    assert len(parts) == 1
    # The original direct caller now lives in the host oracle. Use the same
    # production data-file lifetime and callbacks as the reader lookup.
    direct = (ROOT / 'test/dictionary_engine/Direct.inc').read_text()
    parts.append(source[source.index('bool Dictionary::buildPath('):source.index('namespace {\nstruct OpenFiles')])
    parts.append(source[source.index('namespace {\nstruct DataFiles'):source.index('namespace {\nstruct SearchFiles')])
    parts.append(direct[:direct.index('bool Dictionary::open(')])
    parts.append(direct[direct.index('bool Dictionary::readDefinition('):])
    output.write_text('\n'.join(parts) + '\n')


def run(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    data = bytes(range(256)) * 8
    # A stored block makes the injected byte position unambiguous: one completed
    # 512-byte slice, then a partial second slice when input fails at byte 700.
    compressed = b'\x01' + struct.pack('<HH', len(data), 0xffff - len(data)) + data
    ra = struct.pack('<HHHH', 1, len(data), 1, len(compressed))
    extra = b'RA' + struct.pack('<H', len(ra)) + ra
    encoded = b'\x1f\x8b\x08\x04' + bytes(6) + struct.pack('<H', len(extra)) + extra
    encoded += compressed + struct.pack('<II', zlib.crc32(data), len(data))
    path = output / 'recovery.dict.dz'
    path.write_bytes(encoded)
    subprocess.run([binary, str(path)], check=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--extract', type=pathlib.Path)
    parser.add_argument('--probe')
    parser.add_argument('--output', type=pathlib.Path)
    args = parser.parse_args()
    if args.extract:
        extract_definition(args.extract)
    else:
        run(args.probe, args.output)
