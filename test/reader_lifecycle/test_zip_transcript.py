"""Ordered ZIP service calls, errors, releases and partial output, frozen on 90adefcfc."""
import hashlib
import io
import struct
import subprocess
import zipfile
import zlib

from test_book_zip import HERE, ROOT, evidence_directory, oracle_source
from rust_host import cxx_command, rust_link_flags


def archive(payload, plain, compressed, inflated):
    # Use the ZIP writer for headers only. Pin raw DEFLATE bytes across host zlib versions.
    stream = io.BytesIO()
    with zipfile.ZipFile(stream, 'w') as writer:
        writer.writestr(zipfile.ZipInfo('OPS/body.xhtml'), payload)
    data = bytearray(stream.getvalue())
    central = data.index(b'PK\x01\x02')
    for method, crc in [(8, 14), (central + 10, central + 16)]:
        struct.pack_into('<H', data, method, 8)
        struct.pack_into('<III', data, crc, zlib.crc32(plain), compressed, inflated)
    return data


def fixtures():
    plain = b'a' * 66000
    stream = bytes.fromhex('edc1010d000000c2a0acef5fc21e0e28' + '00' * 63 + 'e0cd00')
    assert zlib.decompress(stream, -15) == plain
    for name, compressed, inflated in [
        ('wrap', len(stream), len(plain)), ('zero', 0, 0),
        ('truncated', len(stream) - 2, len(plain)), ('extra', len(stream) + 1, len(plain)),
        ('exceeds', len(stream), 65000), ('mismatch', len(stream), 66001),
    ]:
        yield name, archive(stream, plain, compressed, inflated)
    for length in (1018, 1019, 1020, 2050):
        plain = b'b' * length
        stream = struct.pack('<BHH', 1, length, length ^ 65535) + plain
        yield str(len(stream)), archive(stream, plain, len(stream), length)


FROZEN = {
    '1023': 'aeb824ed3d7a3402f6ae15ec10447b13a85b1988b3743a5845d465682443a6e2',
    '1024': '9cb3a793df04e65e4f28ff36a80bf685423162ffd93176c10df9ddef0c168731',
    '1025': '42b76205ff8064d0eacfe188f71bcec221c837ce6152f01d4ba9c59bc2e6bcf1',
    '2055': 'ae1412cbfb707594cde234b2fa2b70541b75ad474a688f448c8a3487f33ad566',
    'exceeds': 'dabdc5903bbaa838b85505896b37dfcba3b9991881b23429fd24022f83206591',
    'extra': 'fa8be78eea62855f7c91300a69b75e6167632e82a5dead92008a678263141f9c',
    'mismatch': '92c79ccfc5a15d33d3653e0a8d9c4a2a21ee82034ac828c621607ed92f3a7f12',
    'truncated': 'ccdaf53fcdceac515682d1615b296e6c5e631f02606d109255f0882e8f248d3e',
    'wrap': '3a80c48879b93dee225cab4a8436588fe9ae954ad93685b67895540e3025113f',
    'zero': '8768b42aa19e3c818bcf0fcdaa7533d125c505dfb4aefc39dbb409a03e0b5302',
}


def original_requests(data, trace):
    # For streams the input is loan 2, after the directory scan. Validate
    # even refused requests, then compare with the parent size in the hash.
    compressed, = struct.unpack_from('<I', data, 18)
    expected = min(1024, compressed or 1024)
    runs = trace.split(b'run ')
    for i, run in enumerate(runs):
        if run.startswith((b'1 ', b'2 ')) and b'allocate 2 ' in run:
            request = f'allocate 2 {expected} '.encode()
            assert run.count(request) == 1, (expected, run[:250])
            run = run.replace(request, b'allocate 2 1024 ')
        # TRANSP55 122be8bb6 reduced the decoder state by 4608 B. Check the
        # exact new requests and OOM size before comparing the frozen trace.
        events, separator, output = run.partition(b'\nresult ')
        state = run.startswith(b'6 ')
        changes = [
            (b'claim ', b'3728 ' if state else b'36496 ', b'8336 ' if state else b'41104 '),
            (b'allocate 4 ', b'3728 ', b'8336 '),
            (b'ZIP:Inflate state OOM (', b'3728 bytes)', b'8336 bytes)'),
        ]
        for prefix, current, frozen in changes:
            site = b'\n' + prefix
            if site in events:
                assert events.count(site) == events.count(site + current), (prefix, events[:250])
                events = events.replace(site + current, site + frozen)
        runs[i] = events + separator + output
    return b'run '.join(runs)


def check(name, trace):
    if hashlib.sha256(trace).hexdigest() != FROZEN[name]:
        raise AssertionError(f"{name}: ZIP operation order, diagnostics, result or bytes changed")


def main(output):
    source = output / 'transcript.cpp'
    source.write_text(oracle_source().split('int main(')[0] + '#include "zip_transcript.inc"\n')
    binary = output / 'transcript'
    subprocess.run([*cxx_command(), '-std=c++20', '-UNDEBUG', '-DXP_FFI_HOST_FAULT_INJECTION',
                    '-I', HERE / 'scratch_stubs', '-I', ROOT / 'lib/Memory', '-I', HERE,
                    '-I', ROOT / 'test/ui_runtime', '-I', ROOT / 'test/chapter_html_slim_parser/stubs',
                    source, ROOT / 'lib/Memory/BuildScratch.cpp', *rust_link_flags(), '-o', binary], check=True)
    for name, data in fixtures():
        path = output / 'book.epub'
        path.write_bytes(data)
        trace = subprocess.check_output([binary, path], timeout=30)
        (output / (name + '.trace')).write_bytes(trace)
        trace = original_requests(data, trace)
        check(name, trace)
        # Same events, wrong order. Reject a read before its seek.
        seek = b'seek 0\n'
        at = trace.index(seek)
        end = trace.index(b'\n', at + len(seek)) + 1
        assert trace[at + len(seek):end].startswith(b'read ')
        try:
            check(name, trace[:at] + trace[at + len(seek):end] + seek + trace[end:])
        except AssertionError:
            pass
        else:
            raise AssertionError('accepted out-of-order read')
        print(name, trace.count(b'run '), 'runs, reordered read rejected')


if __name__ == '__main__':
    with evidence_directory('XP_ZIP_TRANSCRIPT_DIR', 'zip-trace-') as folder:
        main(folder)
