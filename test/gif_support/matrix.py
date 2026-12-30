#!/usr/bin/env python3
"""Replay every frozen GIF framebuffer variant without external decoder sources."""
import gzip
import json
from pathlib import Path
import sys
import tarfile
import tempfile
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'image_golden'))
from run import digest, unpack
from gif_cases import run_cases
root = Path(__file__).resolve().parents[1] / 'image_golden'
golden = json.loads(gzip.decompress((root / 'goldens.json.gz').read_bytes()))
with tempfile.TemporaryDirectory(prefix='gif-matrix-') as directory:
    directory = Path(directory)
    with tarfile.open(root / 'corpus.tar.gz') as archive:
        for member in archive.getmembers():
            if member.name.endswith('.gif'):
                data = archive.extractfile(member).read()
                assert digest(data) == golden['corpus'][member.name]
                (directory / member.name).write_bytes(data)
    cases = {k:v for k,v in golden['cases'].items() if k.split('/')[0].endswith('.gif')}
    jobs = []
    for key in cases:
        name, variant, target = key.split('/')
        cache = directory / (key.replace('/', '-') + '.pxc')
        jobs.append((key, [directory / name, cache, variant, target]))

    def compare(key, result):
        result.check_returncode()
        if unpack(result.stdout) != cases[key]:
            return key

    failures = [key for key in run_cases(Path(sys.argv[1]).resolve(), jobs, compare) if key]
    if failures:
        raise SystemExit(f'{len(failures)} GIF matrix differences: {failures[:12]}')
    print(f'{len(cases)} GIF matrix cases passed')
