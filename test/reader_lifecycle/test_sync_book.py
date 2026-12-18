"""Compare the KOReader cache-only transaction with the native load it replaces."""
import os
import re
import subprocess
import zipfile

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
    for filename, method in [('source.epub', zipfile.ZIP_DEFLATED), ('stored.epub', zipfile.ZIP_STORED)]:
        with zipfile.ZipFile(ROOT / 'test/epubs/crosspoint-table-edge-cases.epub') as source, \
                zipfile.ZipFile(output / filename, 'w') as target:
            for item in source.infolist():
                data = source.read(item)
                if item.filename.endswith('.opf'):
                    data = data.replace(b'</metadata>', (
                        '<dc:identifier>urn:isbn:9781234567897</dc:identifier>'
                        '<dc:identifier>urn:asin:B000123456</dc:identifier>'
                        '<meta name="calibre:series" content="Série"/>'
                        '<meta name="calibre:series_index" content="2.5"/></metadata>').encode())
                    data = data.replace(b'<manifest>', b' ' * 3072 + b'<manifest>')
                if item.filename.endswith(('.opf', 'container.xml')):
                    item.compress_type = method
                target.writestr(item, data)
    (output / 'source.txt').write_bytes(b'Example text')
    for name in ('source.epub', 'stored.epub', 'source.txt'):
        pair(name, 'cold', {}, False)
        assert b'result 1' in run('seed', name, 'build', {})
        seed = persisted_files(cache)
        pair(name, 'warm', seed, True)
        raw = run('upload', name, 'metadata', {})
        pairs = re.findall(rb'reference\n(.*?)candidate\n(.*?)end\n', b'\n'.join(raw) + b'\n', re.S)
        assert len(pairs) > 1
        for index, (old, new) in enumerate(pairs):
            before, after = ([x for x in side.splitlines() if x.startswith((b'io ', b'close '))]
                             for side in (old, new))
            assert before == after, (name, index, before[-4:], after[-4:])
        print(name, len(pairs), 'paired metadata reads including every I/O failure')
        assert persisted_files(cache) == seed
        if name.endswith('.txt'):
            assert b'result 1' in run('mapping', name, 'warm', {})
            assert persisted_files(cache) == seed
        pair(name, 'stale', {**seed, 'book.bin': '00' + seed['book.bin'][2:]}, False)
        pair(name, 'trailing', {**seed, 'book.bin': seed['book.bin'] + '00'}, False)
        if name.endswith('.epub'):
            pair(name, 'key-error', seed, False, BOOK_KEY_ERROR='1')


if __name__ == '__main__':
    with evidence_directory('XP_SYNC_BOOK_EVIDENCE_DIR', 'sync-book-') as output:
        main(output)
