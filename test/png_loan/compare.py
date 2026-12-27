#!/usr/bin/env python3
"""Compare the two production inflate policies in temporary copies of the PNG reader.

Run python3 test/png_loan/compare.py [--score54 /path/to/score54].
Only the optional replay needs the recorded public X3 screens.
"""
import argparse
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
STATE = {'fast': 8328, 'small': 1076}
HOST = {'fast': 8336, 'small': 1088} if sys.maxsize > 2**32 else STATE
LOAN_MIN = 39072 + 4092  # Five released blocks and one encoded slot.
STEP = 'crate::STEPS.fetch_add(1, ::core::sync::atomic::Ordering::Relaxed);'


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError(f'expected one instrumentation point in {path}: {old}')
    path.write_text(text.replace(old, new))


def build(tmp):
    env = dict(os.environ, RUSTC_BOOTSTRAP='1')
    cargo = subprocess.check_output(
        ['cargo', 'build', '--locked', '--offline', '-p', 'xp-core', '--message-format=json'],
        cwd=RUST, env=env, text=True)
    libs = {entry['target']['name']: Path(f)
            for entry in map(json.loads, cargo.splitlines()) if entry['reason'] == 'compiler-artifact'
            for f in entry['filenames'] if f.endswith('.rlib')}
    rustc = ['rustc', '--edition=2021', '-O', '-L', f'dependency={libs["adler2"].parent}']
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
        if line.startswith('loan '):
            if int(line.split()[1]) != max(LOAN_MIN, HOST[policy] + 3072 + 32768):
                raise AssertionError(f'unexpected loan {line}')
            lines[i] = 'loan workspace+window'
            sizes.append(max(LOAN_MIN, STATE[policy] + 3072 + 32768))
        elif line.startswith('request '):
            _, n, size, ok = line.split()
            # Normalize only the workspace field, never order or acceptance.
            if n == '2' and mode != 'compact':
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
        # The 13 Vec descriptors stay live. Compact releases five blocks
        # after the background copy, before borrowing decoder storage.
        initial = 528 * 792 // 4
        retained = 8 * 8184 if mode == 'compact' else initial
        print(name, 'frame + decode peak', *(13 * 12 + max(initial, retained + r[3]) for r in (fast, small)))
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
    compact, events = compare(tmp, 'compact', overlay, True, 'compact', bg=bg)
    if compact != plain or (args.score54 and compact != expected):
        raise AssertionError('rendered pixels changed')
    io = ('read ', 'progress', 'inflate ', 'diagnostic ', 'result ')
    if [x for x in original if x.startswith(io)] != [x for x in events if x.startswith(io)]:
        raise AssertionError('compact storage changed decoder order')
    for tag in ('background', 'painted'):
        blocks = [x.split() for x in events if x.startswith(tag)]
        if [int(x[1]) for x in blocks] != list(range(13)):
            raise AssertionError(f'{tag} block order')
        print(tag, [int(x[2]) for x in blocks])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--score54', type=Path)
    parser.add_argument('--plant-refusal', action='store_true', help='negative control, must fail')
    with tempfile.TemporaryDirectory() as work:
        main(Path(work), parser.parse_args())
