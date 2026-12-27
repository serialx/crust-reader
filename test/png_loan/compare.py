#!/usr/bin/env python3
"""Compare the two production inflate policies in temporary copies of the PNG reader.

Run python3 test/png_loan/compare.py [--score54 /path/to/score54].
Only the optional replay needs the recorded public X3 screens.
"""
import argparse
import ast
import random
import zlib
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
RUST = HERE.parents[1] / 'rust'
CORE = RUST / 'crates/xp-core/src'
sys.path.insert(0, str(HERE.parent / 'ui_screens'))
import fixtures

# C3 layout. The two states include their tables. The host has wider pointers.
STATE = {'fast': 3720, 'small': 1076}
HOST = {'fast': 3728, 'small': 1088} if sys.maxsize > 2**32 else STATE
STEP = 'crate::STEPS.fetch_add(1, ::core::sync::atomic::Ordering::Relaxed);'


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError(f'expected one instrumentation point in {path}: {old}')
    path.write_text(text.replace(old, new))


def host_rustc():
    env = dict(os.environ, RUSTC_BOOTSTRAP='1')
    cargo = subprocess.check_output(
        ['cargo', 'build', '--locked', '--offline', '-p', 'xp-ui', '--message-format=json'],
        cwd=RUST, env=env, text=True)
    libs = {entry['target']['name']: Path(f)
            for entry in map(json.loads, cargo.splitlines()) if entry['reason'] == 'compiler-artifact'
            for f in entry['filenames'] if f.endswith('.rlib')}
    rustc = ['rustc', '--edition=2021', '-O', '-L', f'dependency={libs["adler2"].parent}']
    return rustc, libs, env


def build(tmp):
    rustc, libs, env = host_rustc()
    subprocess.run(rustc + ['--cfg', 'feature="display-uc8253"', '--extern', f'xp_ui={libs["xp_ui"]}',
                            '--extern', f'xp_core={libs["xp_core"]}', HERE / 'retry.rs', '-o', tmp / 'retry'],
                   cwd=RUST, env=env, check=True)
    mini = tmp / 'mini'
    shutil.copytree(CORE / 'inflate/miniz/src', mini)
    with (mini / 'lib.rs').open('a') as f:
        f.write('\npub static STEPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);\n')
    # Count a direct lookup and each extra tree edge, or each canonical length
    # tried. Include availability probes. Do not count table construction.
    core = mini / 'inflate/core.rs'
    tables = mini / 'inflate/tables.rs'
    replace(core, 'const fn fast_lookup', 'fn fast_lookup')
    for path, token in [(core, 'self.look_up[(bit_buf'), (core, 'symbol = i32::from(tree.get'),
                        (tables, 'symbol =\n                i32::from(self.tree'),
                        (tables, 'code = (code << 1) | (bits as u32 & 1);')]:
        replace(path, token, STEP + '\n' + token)
    lib = tmp / 'libcounted.rlib'
    subprocess.run(rustc + ['--crate-type=rlib', '--crate-name=counted', '--extern',
                            f'adler2={libs["adler2"]}', mini / 'lib.rs', '-o', lib],
                   cwd=RUST, env=env, check=True)
    shutil.copy(HERE / 'probe.rs', tmp)
    shutil.copy(CORE / 'inflate/mod.rs', tmp / 'inflate.rs')
    shutil.copytree(CORE / 'png', tmp / 'png')
    png = tmp / 'png/mod.rs'
    replace(png, 'bytes.try_reserve_exact(len).ok()?;',
            'if !crate::request(len * mem::size_of::<T>()) { return None; }\n'
            'bytes.try_reserve_exact(len).ok()?;')
    replace(png, 'let raw = unsafe { alloc_zeroed',
            'if !crate::request(mem::size_of::<Self>()) { return None; }\n'
            'let raw = unsafe { alloc_zeroed')
    replace(png, 'self.input_pos += used;',
            'println!("inflate {start} {status} {used} {wrote}"); self.input_pos += used;')
    for policy in STATE:
        if policy == 'small':
            replace(png, 'inflate::InflateState', 'inflate::SmallInflateState as InflateState')
        subprocess.run(rustc + ['--extern', f'miniz_oxide={lib}', '--extern', f'xp_core={libs["xp_core"]}',
                                '--extern', f'xp_gif={libs["xp_gif"]}', tmp / 'probe.rs', '-o', tmp / policy],
                       cwd=RUST, env=env, check=True)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(tmp, policy, source, mode, fail, bg):
    out = tmp / 'bytes'
    cmd = [tmp / policy, source, mode, out, str(fail)]
    if bg:
        cmd.append(bg)
    lines = subprocess.check_output(cmd, text=True, timeout=30).splitlines()
    steps = int(lines.pop().removeprefix('steps '))
    sizes = []
    for i, line in enumerate(lines):
        if line.startswith('request '):
            _, n, size, ok = line.split()
            # Normalize only the workspace field, never order or acceptance.
            if n == '2':
                if int(size) != HOST[policy] + 3072:
                    raise AssertionError(f'unexpected host workspace {size}')
                lines[i] = f'request {n} workspace {ok}'
                size = STATE[policy] + 3072
            if ok == 'true':
                sizes.append(int(size))
    # No decoder buffer is released before the last request. The real
    # Pipeline additionally owns one gray + alpha line for packed output.
    peak = sum(sizes) + (1056 if bg else 0)
    return lines, out.read_bytes(), steps, peak


def compare(tmp, name, data, accepted, mode='frame', fail=0, bg=None, plant=False):
    src = tmp / 'input'
    src.write_bytes(data)
    fast = run(tmp, 'fast', src, mode, fail, bg)
    small = run(tmp, 'small', src, mode, 0 if plant else fail, bg)
    a, b = fast[0], small[0]
    if a != b:
        i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        raise AssertionError(f'{name} event {i}: {a[i:i+1]} != {b[i:i+1]}')
    if a[-1] != f'result {str(accepted).lower()}' or fast[1] != small[1]:
        raise AssertionError(f'{name} result or bytes: {a[-1]} {sha(fast[1])} {sha(small[1])}')
    if fail and not any(s.startswith(f'request {fail} ') and s.endswith('false') for s in a):
        raise AssertionError(f'{name} did not exercise refusal')
    if accepted and not (fast[2] and small[2]):
        raise AssertionError(f'{name} missing table work')
    print(name, a[-1], 'bytes', len(fast[1]), sha(fast[1]), 'events', len(a), sha('\n'.join(a).encode()),
          'refills', a.count('progress'), 'steps', fast[2], small[2], 'decoder peak', fast[3], small[3])
    if bg:
        print(name, 'frame + decode peak', *(13 * 12 + 528 * 792 // 4 + r[3] for r in (fast, small)))
    return fast[1], a


def check_planes(tmp, src, bg, pixels, original):
    # Logical columns become physical rows 527..0 in the X3 transfer.
    # Project the independent packed-path pixels into absolute plane bits.
    levels = bytes([16, 81, 157, 239])
    reads = [tuple(map(int, e.split()[1:])) for e in original if e.startswith('read ')]
    print('one decode reads', len(reads), 'bytes', sum(n for _, _, n in reads),
          'first', reads[:3], 'last', reads[-1])
    for bit, mode in enumerate(('lsb', 'msb')):
        events, plane, steps, peak = run(tmp, 'fast', src, mode, 0, bg)
        if events != original or len(plane) != 99 * 528:
            raise AssertionError(f'{mode} decoder transcript or geometry changed')
        payload = bytearray()
        for origin in (480, 400, 320, 240, 160, 80, 0):
            for row in reversed(range(origin, min(origin + 80, 528))):
                start = row * 99
                column = pixels[527-row::528]
                expected = int(''.join(str((levels.index(v) >> bit) & 1)
                                       for v in column), 2).to_bytes(99, 'big')
                if plane[start:start+99] != expected:
                    raise AssertionError(f'{mode} band {origin} physical row {row}')
                payload.extend(expected)
        print(mode, 'wire bytes', len(payload), sha(payload), 'steps', steps,
              'plane + decode peak', len(plane) + peak)


def main(tmp, args):
    build(tmp)

    def fixture(kind, w, h):
        path = tmp / f'{kind}.png'
        fixtures.overlay_png(path, kind, w, h)
        return path.read_bytes()

    overlay = fixture('rgba', 528, 792)
    if sha(overlay) != '464753b0fbdd25fa1bb6ac857c9e95db04ceec54a28cd2e51defd29a5c5ee177':
        raise AssertionError('overlay differs from SCORE54')
    rgb = fixture('rgb', 173, 99)
    gray = fixture('gray1', 65, 93)
    compare(tmp, 'overlay', overlay, True)
    rgb_bytes, _ = compare(tmp, 'rgb', rgb, True)
    compare(tmp, 'gray1', gray, True)
    bmp, _ = compare(tmp, 'to-bmp', rgb, True, 'bmp')
    compare(tmp, 'bmp-signature', bmp, False)
    # Keep a valid IDAT extent on truncation so the inflater sees partial data.
    short = rgb[:len(rgb)//2]
    compare(tmp, 'truncated', short[:33] + (len(short)-41).to_bytes(4, 'big') + short[37:], False)
    compare(tmp, 'length', rgb[:33] + b'\xff'*4 + rgb[37:], False)
    compare(tmp, 'ihdr-crc', rgb[:29] + bytes([rgb[29] ^ 1]) + rgb[30:], False)
    # Frame skips Adler and the cover explicitly ignores it. Freeze this too.
    adler = 41 + int.from_bytes(rgb[33:37], 'big') - 1
    bad = rgb[:adler] + bytes([rgb[adler] ^ 1]) + rgb[adler+1:]
    if compare(tmp, 'adler', bad, True)[0] != rgb_bytes:
        raise AssertionError('Adler affected frame output')
    if compare(tmp, 'bmp-adler', bad, True, 'bmp')[0] != bmp:
        raise AssertionError('Adler affected BMP output')
    for n in (1, 2, 3):
        compare(tmp, f'refuse-{n}', overlay, False, fail=n, plant=args.plant_refusal and n == 2)

    bg = tmp / 'background'
    bg.write_bytes(bytes([239]) * (528*792))
    if args.score54:
        shots = args.score54 / 'sleep/cp/run/shots'
        for name in ('list', 'sleep'):
            raw, _ = compare(tmp, name, (shots / f'{name}.png').read_bytes(), True)
            if name == 'list':
                if sha(raw) != 'f613cf720986bca6db305c2b8b8a3e107657a4625b6d712f1af48255316eaef2':
                    raise AssertionError('unexpected SCORE54 background')
                bg.write_bytes(raw)
            else:
                if sha(raw) != 'ad7abca72687e574185f962be2a54979beddb54620fd206ea5a75e9c853dd342':
                    raise AssertionError('unexpected SCORE54 sleep screen')
                expected = raw
    plain, original = compare(tmp, 'packed', overlay, True, 'packed', bg=bg)
    check_planes(tmp, tmp / 'input', bg, plain, original)
    if args.score54 and plain != expected:
        raise AssertionError('packed image differs from CrossPoint')
    check_retry(tmp, overlay, bg.read_bytes(), plain)


def check_retry(tmp, overlay, background, expected):
    window, workspace = 32768, HOST['fast'] + 3072
    descriptors = 13 * (24 if sys.maxsize > 2**32 else 12)
    first = [descriptors] + [8184] * 12 + [6336]
    last = [-8184] * 12 + [-6336, -descriptors]
    decoder = [window, workspace, 4226, 1056, -workspace, -4226]
    normal = first + decoder + [-window, -1056] + last
    start = first + [window] + [-8184] * 5
    retry = start + decoder + [-1056, 8184] + [-8184] * 8 + [-window, -6336, -descriptors]
    refused = start + decoder + [-window, -1056] + last[5:]
    diag = 2**32 - 2

    errors = []

    def run_case(name, data, page, fail, verdict, allocations):
        (tmp / 'pngfile').write_bytes(data)
        (tmp / 'page').write_bytes(page)
        summary = subprocess.check_output([tmp / 'retry', 'pngfile', 'page', str(fail)],
                                          text=True, cwd=tmp, timeout=30)
        result, reason, trace = summary.split(maxsplit=2)
        if (result, reason) != verdict or ast.literal_eval(trace) != allocations:
            raise AssertionError(f'{name}: {summary}')
        events = ast.literal_eval((tmp / 'events').read_text())
        if fail in (1, 2, 11):
            # The first attempt reports the format and PNG summary, then DecoderAlloc.
            diagnostics = [event for tag, event in events if tag == diag]
            if diagnostics != [32, 267, 21]:
                errors.append((name, diagnostics))
        pixels = (tmp / 'result.raw').read_bytes()
        print(name, result, 'events', len(events), 'allocations', len(allocations), sha(pixels))
        return events, pixels

    ordinary = ('true', 'Unreadable')
    repaired = ('true', 'Memory')
    memory = ('false', 'Memory')
    data_error = ('false', 'Unreadable')
    original, pixels = run_case('ordinary', overlay, background, 0, ordinary, normal)
    again, output = run_case('retry', overlay, background, 1, repaired, retry)
    denied = original[:original.index((diag, 25))] + [(diag, 21)]

    def retry_events(transcript):
        # Keep every read and progress event, in order, on the silent retry.
        return denied + [event for event in transcript if event[0] != diag]

    if again != retry_events(original) or pixels != expected or output != expected:
        errors.append('retry changed pixels or decoder order')
    finish = start + decoder + [-1056, 8184, -window] + last[5:]
    events, blank = run_case('finish', overlay, background, 11, memory, finish)
    if events != again or blank != bytes([16]) * len(expected):
        errors.append('finish refusal changed the transcript or published a partial page')
    for name, fail, alloc, log in [
            ('workspace', 10, first + [window, workspace, -window] + last, denied),
            ('second-window', 2, start + [window] + last[5:], retry_events(denied))]:
        if run_case(name, overlay, background, fail, memory, alloc)[0] != log:
            errors.append(name)

    def idat(payload):
        return (overlay[:33] + len(payload).to_bytes(4, 'big') + b'IDAT' + payload
                + zlib.crc32(b'IDAT' + payload).to_bytes(4, 'big') + overlay[-12:])

    rng = random.Random(54)
    # An initial singleton would overwrite the next unread byte. A later
    # noisy block independently exercises the slot capacity check.
    singleton = bytes([16]) + bytes([239]) * (528*792-1)
    run_case('first-singleton', overlay, singleton, 1, memory, first + [window] + last)
    busy = bytes([239]) * (528*62) + bytes(rng.choices([16, 239], k=528*730))
    if run_case('busy-page', overlay, busy, 1, memory, first + [window] + last)[0] != denied:
        raise AssertionError('busy page overwrote unread input or retried')
    noise = b''.join(b'\0' + b''.join(rng.randbytes(3) + b'\xff' for _ in range(528))
                     for _ in range(792))
    run_case('busy-picture', idat(zlib.compress(noise)), background, 1, memory,
             start + decoder + [-1056, -window] + last[5:])
    short = idat(overlay[41:81021])
    failed, _ = run_case('short', short, background, 0, data_error, normal)
    if run_case('short-after-refusal', short, background, 1, memory, refused)[0] != retry_events(failed):
        errors.append('changed reads or diagnostics after truncated image')
    bad = overlay[:29] + bytes([overlay[29] ^ 1]) + overlay[30:]
    run_case('bad-crc', bad, background, 0, data_error, first + last)
    if errors:
        raise AssertionError(f'unexpected retry transcript: {errors}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--score54', type=Path)
    parser.add_argument('--plant-refusal', action='store_true', help='negative control, must fail')
    with tempfile.TemporaryDirectory() as work:
        main(Path(work), parser.parse_args())
