"""Private numeric trace and digest comparison for the store leaves."""
from hashlib import sha256
from pathlib import Path
import subprocess
import tempfile

from ordered import COUNT, EVENT, Difference, OUT, record


def run(cases, trace='--trace'):
    # As for test_joint, keep the driver's private wire records in memory.
    data = ''.join(line + '\n' for _, line in cases).encode()
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        path = Path(tmp) / 'events'
        output = subprocess.check_output([OUT / 'candidate', trace, path], input=data)
        results = iter(output.splitlines(keepends=True))
        with path.open('rb') as stream:
            for name, line in cases:
                for step, op in enumerate(line.split()[4:]):
                    result = next(results, None)
                    if not result:
                        raise Difference(f'{name} step {step}: missing result')
                    yield name, step, op, record(stream), result
            if stream.read(1) or next(results, None) is not None:
                raise Difference('extra reader record')


def pack(data, result):
    return COUNT.pack(len(data) // EVENT.size) + data + sha256(result).digest()


def check(stream, data, result):
    expected = record(stream)
    if expected != data:
        offset = next((i for i, (a, b) in enumerate(zip(expected, data)) if a != b), min(len(expected), len(data)))
        raise Difference(f'event {offset // EVENT.size + 1}')
    if stream.read(32) != sha256(result).digest():
        raise Difference('result')
