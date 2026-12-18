"""Compare the KOReader cache-only transaction with the native load it replaces."""
import os
import shutil
import subprocess

from evidence_directory import evidence_directory
from test_book_load import HERE, ROOT, build, persisted_files, restore


def main(output):
    binary, _, _ = build(output, main_source=(HERE / 'sync_book_main.cpp').read_text())
    cache = output / 'cache'

    def run(mode, name, stage, env):
        log = subprocess.check_output([binary, mode, name], cwd=output, env={**os.environ, **env})
        (output / f'{name}-{stage}-{mode}.log').write_bytes(log)
        return log.splitlines()

    def pair(name, stage, seed, expected, **env):
        traces = []
        for mode in ('native', 'sync'):
            restore(cache, seed)
            traces.append(run(mode, name, stage, env))
            assert persisted_files(cache) == seed, (name, stage, mode)
        assert traces[0] == traces[1], (name, stage, traces)
        assert b'result %d' % expected in traces[0], (name, stage)
        print(name, stage, len(traces[0]), 'matching records')

    pair('missing.epub', 'missing', {}, False)
    shutil.copy2(ROOT / 'test/epubs/crosspoint-table-edge-cases.epub', output / 'source.epub')
    (output / 'source.txt').write_bytes(b'Example text')
    for name in ('source.epub', 'source.txt'):
        pair(name, 'cold', {}, False)
        assert b'result 1' in run('seed', name, 'build', {})
        seed = persisted_files(cache)
        pair(name, 'warm', seed, True)
        pair(name, 'stale', {**seed, 'book.bin': '00' + seed['book.bin'][2:]}, False)
        pair(name, 'trailing', {**seed, 'book.bin': seed['book.bin'] + '00'}, False)
        if name.endswith('.epub'):
            pair(name, 'key-error', seed, False, BOOK_KEY_ERROR='1')


if __name__ == '__main__':
    with evidence_directory('XP_SYNC_BOOK_EVIDENCE_DIR', 'sync-book-') as output:
        main(output)
