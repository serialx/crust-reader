"""Replay every frozen plane, polarity and strip target against the Rust adapter."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile

from pictures import compare
from run import ROOT, digest, unpack


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('binary', type=Path)
    parser.add_argument('--workers', type=int, choices=range(1, 5), default=4)
    args = parser.parse_args()
    expected = json.loads(gzip.decompress((ROOT / 'goldens.json.gz').read_bytes()))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with tarfile.open(ROOT / 'corpus.tar.gz') as archive:
            archive.extractall(root, filter='data')
        if expected['corpus'] != {p.name: digest(p.read_bytes()) for p in root.iterdir()}:
            raise SystemExit('Picture inventory changed')

        def check(key):
            name, variant, target = key.split('/')
            cache = root / f'{name}-{variant}-{target}.pxc'
            result = subprocess.run([args.binary, root / name, cache, variant, target],
                                    capture_output=True, check=True)
            try:
                compare(expected['cases'][key], unpack(result.stdout))
            except ValueError as error:
                raise RuntimeError((key, error)) from error
            cache.unlink(missing_ok=True)

        with ThreadPoolExecutor(max_workers=args.workers) as workers:
            for i, _ in enumerate(workers.map(check, expected['cases']), 1):
                if i % 5000 == 0:
                    print(i, flush=True)
        print(len(expected['cases']), 'matched')


if __name__ == '__main__':
    main()
