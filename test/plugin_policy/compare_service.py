"""Compare the frozen service linked to the fd624d61d host archive with the port."""
from pathlib import Path
import argparse
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[1]
parser = argparse.ArgumentParser()
for name in ('reference', 'archive', 'build', 'json-include'):
    parser.add_argument('--' + name, type=Path, required=True)
args = parser.parse_args()


def trace(source, archive, out):
    # The public cases include generated queues, byte escapes, oversized files,
    # wrapping clocks, interrupted writes, rejected paths and grant retries.
    result = subprocess.run([sys.executable, here / 'run.py', '--source', source,
                             '--archive', archive, '--build', out,
                             '--json-include', args.json_include], capture_output=True)
    if result.returncode:
        raise SystemExit(f'{out.name} oracle failed (trace withheld)')
    return (out / 'actual.txt').read_bytes()


def compare(expected, actual):
    if expected != actual:
        raise ValueError('service trace mismatch')


old = trace(here / 'legacy', args.reference, args.build / 'old')
new = trace(root, args.archive, args.build / 'new')
compare(old, new)
for field in (b'request ', b'header ', b'begin ', b'timeout ', b'FILE '):
    assert field in new
    try:
        compare(old, new.replace(field, b'fault ', 1))
    except ValueError:
        continue
    raise SystemExit('missed planted trace fault')
print('48 traces identical, 5 planted faults detected')
