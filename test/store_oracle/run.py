"""Generate commands, verify the frozen program or compare a second executable."""
import argparse
import hashlib
import json
import lzma
from pathlib import Path
import subprocess
import tempfile

import corpus
from build import HERE, OUT

ORACLE = OUT / 'oracle'
GOLDEN = HERE / 'golden.xz'


class Difference(Exception):
    pass


def generate(commands):
    cases = dict.fromkeys(corpus.generated(ORACLE))
    if not cases:
        raise ValueError('no generated cases')
    with commands.open('wb') as output:
        for case in cases:
            output.write(case.encode('ascii') + b'\n')
    print(f'{len(cases)} scenarios generated', flush=True)


def invoke(executable, commands, output):
    with commands.open('rb') as source:
        subprocess.run([executable.resolve()], stdin=source, stdout=output, check=True)
    output.seek(0)


def migration_notice():
    """The old diagnostic named the destination. Match only that exact constant."""
    source = HERE.parent / 'sync_credentials/frozen/KOReaderCredentialStore.cpp'
    line, = (line for line in source.read_bytes().splitlines() if b'Pre-v2 config' in line)
    parts = line.split(b'"')
    old = b'DBG:KRS:' + parts[3] % parts[5]
    new = b'DBG:KRS:Pre-v2 config used the old default server; pinning legacy server'
    return tuple(b'log ' + text.hex().encode() for text in (old, new))


def compare(commands, expected, actual, repairs=None):
    """Compare whole records, including field order, bytes, results and I/O order."""
    total = 0
    old, new = migration_notice() if repairs is not None else (None, None)
    with commands.open('rb') as source:
        for number, line in enumerate(source, 1):
            words = line.split()
            if len(words) < 5:
                raise Difference(f'invalid command line {number}')
            changes = (repairs or {}).get(hashlib.sha256(line).hexdigest())
            for index, op in enumerate(words[4:]):
                left, right = expected.readline(), actual.readline()
                if changes and left:
                    left = changes[index].encode().replace(b'{input}', words[2]) + b'\n'
                if old and words[1] == b'ko' and old in left:
                    left = b'\t'.join(new if field == old else field for field in left.rstrip(b'\n').split(b'\t')) + b'\n'
                if not left or left != right:
                    offset = next((i for i, (a, b) in enumerate(zip(left, right)) if a != b),
                                  min(len(left), len(right)))
                    raise Difference(f'line {number}, {words[1].decode()} {op.decode()}, output byte {offset}')
                total += 1
    if not total or expected.read(1) or actual.read(1):
        raise Difference('empty command set or unexpected trailing records')
    return total


def digest(commands):
    value = hashlib.sha256()
    with commands.open('rb') as f:
        for block in iter(lambda: f.read(65536), b''):
            value.update(block)
    return value.hexdigest().encode() + b'\n'


def verify(commands, candidate, repairs=None):
    with tempfile.TemporaryFile(dir=OUT) as baseline:
        invoke(ORACLE, commands, baseline)
        if candidate:
            if repairs:
                # Validate the old records too when replaying the captured ABI.
                with lzma.open(GOLDEN) as golden:
                    if golden.readline() == digest(commands):
                        compare(commands, golden, baseline)
                        baseline.seek(0)
            with tempfile.TemporaryFile(dir=OUT) as second:
                invoke(candidate, commands, second)
                return compare(commands, baseline, second, repairs)
        with lzma.open(GOLDEN) as golden:
            if golden.readline() != digest(commands):
                raise Difference('commands differ from the captured corpus (see README for host ABI)')
            return compare(commands, golden, baseline)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    files = parser.add_mutually_exclusive_group()
    files.add_argument('--generate', type=Path, help='write the full command file and exit')
    files.add_argument('--commands', type=Path, help='use this command file for the two implementations')
    parser.add_argument('--candidate', type=Path, help='candidate program to compare with the pinned oracle')
    parser.add_argument('--repair', action='store_true', help='expect STORE1 decode refusals in the candidate')
    args = parser.parse_args()
    if args.repair and not args.candidate:
        parser.error('--repair requires --candidate')
    if args.generate:
        if args.candidate:
            parser.error('--generate is separate from comparison')
        generate(args.generate)
        return
    if args.commands and not args.candidate:
        parser.error('supply --candidate with --commands')
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        commands = args.commands or Path(directory) / 'commands'
        if not args.commands:
            generate(commands)
        try:
            repairs = json.loads((HERE / 'repair.json').read_text()) if args.repair else None
            n = verify(commands, args.candidate, repairs)
        except Difference as error:
            parser.exit(1, f'store mismatch at {error}\n')
        print(f'{n} command results matched byte for byte')


if __name__ == '__main__':
    main()
