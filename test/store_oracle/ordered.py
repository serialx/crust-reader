"""Check one live execution against both the file oracle and the STORE1 event pin."""
import argparse
import json
import lzma
from pathlib import Path
import struct
import subprocess
import tempfile

from run import Difference, GOLDEN, HERE, OUT, compare, digest

PIN = HERE / 'ordered.xz'
COUNT = struct.Struct('<I')
EVENT = struct.Struct('<6I')


def record(stream):
    header = stream.read(COUNT.size)
    if len(header) != COUNT.size:
        raise Difference('missing event count')
    n, = COUNT.unpack(header)
    if n > 65536:
        raise Difference('invalid event count')
    data = stream.read(n * EVENT.size)
    if len(data) != n * EVENT.size:
        raise Difference('truncated events')
    return data


def check(commands, expected, actual):
    total = 0
    refused = 0
    with commands.open('rb') as source:
        for line, command in enumerate(source, 1):
            for step, op in enumerate(command.split()[4:], 1):
                left, right = record(expected), record(actual)
                if left != right:
                    first = next((i for i, (a, b) in enumerate(zip(left, right)) if a != b),
                                 min(len(left), len(right)))
                    raise Difference(f'line {line}, operation {step}, event {first // EVENT.size + 1}')
                total += len(left) // EVENT.size
                fault = op.partition(b'@')[2]
                if fault.startswith((b'str', b'cpp', b'rust')):
                    refused += 1
    if not total or expected.read(1) or actual.read(1):
        raise Difference('empty or trailing events')
    return total, refused


def verify(commands, executable):
    with tempfile.TemporaryDirectory(dir=OUT) as tmp, tempfile.TemporaryFile(dir=OUT) as output:
        events = Path(tmp) / 'events'
        with commands.open('rb') as source:
            subprocess.run([executable.resolve(), '--trace', events], stdin=source, stdout=output, check=True)
        output.seek(0)
        pin = digest(commands)
        with lzma.open(GOLDEN) as golden, lzma.open(PIN) as expected, events.open('rb') as actual:
            if golden.readline() != pin or expected.readline() != pin:
                raise Difference('wrong command digest for captured ABI')
            results = compare(commands, golden, output, json.loads((HERE / 'repair.json').read_text()))
            total, refused = check(commands, expected, actual)
            print(f'{results} results, {total} ordered events, {refused} injected refusals matched')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate', type=Path, default=OUT / 'candidate')
    parser.add_argument('--commands', type=Path, default=OUT / 'commands')
    args = parser.parse_args()
    try:
        verify(args.commands, args.candidate)
    except Difference as error:
        parser.exit(1, f'store mismatch at {error}\n')
