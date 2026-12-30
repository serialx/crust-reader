"""Compare two ordinary Rust reader-loop steps with the immutable native trace.

Compare unchanged events with native traces and pin the full event stream,
including directional prewarming and the lock around queued turns.
"""
from test_part import link_build_inputs, positive_only
import argparse
import collections
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from extract import definition
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags

GOLDENS = {
    False: ('loop.golden.gz', '2c942dbe59aac7f1248497a01d49e7f1928ea4344498125129ac0a4518dc2a4d',
            'ef3f8a82847d37f29b2ad005ef71b4faff2eb026d662e367b666bdfc7604cf22', 316808),
    True: ('loop-release.golden.gz', '9a7fdd7ad2545507745a31020f4e34ea2ef3737a252171bb4de3bddd35a56992',
           '38f19b63c6c0390e5e280f1cb63d739e40444d7bc0e1f8391887242e99800e0b', 309908),
}
EPUB = Path('crates/xp-ffi/src/app/epub')
EVENT = re.compile(rb'(\d+) (\S+) (-?\d+) (-?\d+)\n')
HEADER = re.compile(rb'case (\d+) (\d+) (\d+)\n')


def digest(data):
    return hashlib.sha256(data).hexdigest()


def replace_once(source, before, after):
    assert source.count(before) == 1, ('expected one replacement', before)
    return source.replace(before, after, 1)


def project(raw, release):
    lines = raw.splitlines(keepends=True)
    starts = [index for index, line in enumerate(lines) if line.startswith(b'case ')]
    assert starts[0] == 0 and len(starts) == 4608 and len(lines) == GOLDENS[release][3]
    starts.append(len(lines))
    counts = collections.Counter()
    idle_tail = collections.defaultdict(list)
    output = []
    for case, (begin, end) in enumerate(zip(starts, starts[1:])):
        block = lines[begin:end]
        header = HEADER.fullmatch(block[0])
        assert header and tuple(int(header[index]) for index in (1, 2, 3)) == (case // 144, case % 144 // 4, case % 4)
        phase, action, edge = map(int, header.groups())
        power = phase == 21 and 32 <= action <= 35
        if power:
            counts['end_menu_power'] += 1
        after_back = None
        output.append(block[0])
        original_index = projected_index = states = depth = attempts = 0
        for index, line in enumerate(block[1:], 1):
            if line.startswith(b'state '):
                assert depth == attempts == 0
                after_back = None
                states += 1
                output.append(line)
                continue
            match = EVENT.fullmatch(line)
            assert match and int(match[1]) == original_index, line
            original_index += 1
            name, a, b = match[2], int(match[3]), int(match[4])
            if name == b'lock':
                assert depth == attempts == 0 and (a, b) == (0, 0)
                depth = attempts = 1
            elif name == b'try':
                assert depth == attempts == 0 and a in (0, 1) and b == 0
                attempts = 1; depth = a
            elif name == b'unlock':
                assert attempts == 1 and depth == a and b == 0
                attempts = depth = 0
            if name == b'overlay-discard':
                assert phase == 17 and states == 0 and depth == attempts == 0 and (a, b) == (0, 0)
                following = EVENT.fullmatch(block[index + 1])
                assert following and following.groups()[1:] == (b'update', b'0', b'0')
                values = [(b'lock', 0, 0), (name, a, b), (b'unlock', 1, 0)]
                counts['discard_scopes'] += 1
            else:
                values = [(name, a, b)]
            # The end menu owns the shortcut. Keep the native no-input tail
            # for this edge and step, except that action 34 still turns.
            if phase == 21 and name == b'back':
                after_back = index
            elif after_back is not None:
                if action == 1:
                    idle_tail[edge, states].extend(values)
                elif power:
                    distance = index - after_back
                    if distance <= 2:
                        assert name == b'release' and a == distance + 1
                    if action == 34:
                        if distance <= 2:
                            values = []
                    else:
                        values = idle_tail[edge, states] if distance == 1 else []
            for event, first, second in values:
                output.append(f'{projected_index} {event.decode()} {first} {second}\n'.encode())
                projected_index += 1
            counts[name.decode()] += 1
        assert states == 2 and depth == attempts == 0
        counts['cases'] += 1
    assert counts['discard_scopes'] == counts['overlay-discard'] == 144
    assert counts['cases'] == 4608
    assert counts['heap-free'] == 7102 and counts['heap-max'] == 6820
    assert counts['framebuffer'] == 7524 and counts['font-cache'] == 3309
    assert counts['read-folder'] == 282 and counts['build-start'] == 426
    assert counts['end_menu_power'] == 16
    assert len(output) == len(lines) + 288 - 16
    return b''.join(output), dict(counts)


def transformed_fixture(template):
    source = replace_once(template, '#include "loop_methods.inc"', (HERE / 'loop_session_rust.inc').read_text())
    original_state = definition(source, 'static void state(')
    source = replace_once(source, original_state, '''static void state(const EpubReaderActivity& owner) {
  assert(&loop_session::bridge().owner == &owner);
  loop_session::bridge().printState();
}''')
    marker = '        std::printf("case %u %u %u\\n", phase, action, edge);\n        r.loop();'
    return replace_once(source, marker, '        std::printf("case %u %u %u\\n", phase, action, edge);\n'
                                        '        loop_session::Bridge loopSession(r);\n        r.loop();')


def rust_mutants(owner, maintenance):
    button_probe = '        let buttons = self.button_turn();\n'
    pending = '        if self.model(|state| state.manual_turn != 0) && !guard {\n'
    changed = replace_once(owner, button_probe, '')
    yield 'buttons-before-pending-turn', EPUB / 'loop_owner.rs', replace_once(changed, pending, button_probe + pending)
    changed = replace_once(owner, 'self.page_turn(!previous)', 'self.page_turn(next)')
    changed = replace_once(changed, 'self.note_page_turn(!previous, succeeded)', 'self.note_page_turn(next, succeeded)')
    yield 'next-overrides-previous', EPUB / 'loop_owner.rs', changed
    begin = maintenance.index('    pub(super) fn loop_prewarm(')
    end = maintenance.index('    pub(super) fn loop_partial_build(', begin)
    scope = maintenance[begin:end]
    gate = '        if unsafe { self.leaves.log_on(0) } != 0 {\n'
    changed = replace_once(scope, gate, '        unsafe { (self.runtime.now_ms)() };\n' + gate)
    yield 'forced-prewarm-end-clock', EPUB / 'loop_maintenance.rs', maintenance[:begin] + changed + maintenance[end:]


# 36b9430e/6b868235 change prewarm probes and the idle cursor. c584cb67
# holds the render lock for a queued turn and requests the update before haptics.
# Pin the entire trace as well as comparing unaffected events against the native reference.
READER_TRACES = {
    False: 'f589d65838216d29148844f3bde90fedb493b6678736b523eaf4430842ee8774',
    True: 'f410ab903bdc73b29322560aa2efa11bf4878ca6cea76ed63b654dd33e545b68',
}


def reader_events(trace):
    events = []
    changed = set(b'millis try unlock heap-free heap-max page-load font-cache prewarm-start font-id page-render prewarm-end debug'.split())
    for line in trace.splitlines():
        if line.startswith(b'state '):
            fields = line.split()
            events.append(b' '.join(fields[:2] + fields[4:]))
        elif line.startswith(b'case '):
            events.append(line)
        else:
            event = line.split(b' ', 1)[1]
            if event.split()[0] not in changed:
                events.append(event)
    return re.sub(rb'(note-turn [01] 1)\nhaptic 0 0\nupdate 0 0',
                  rb'\1\nupdate 0 0\nhaptic 0 0', b'\n'.join(events))



def mismatch(actual, expected):
    left, right = actual.splitlines(), expected.splitlines()
    for index, (a, b) in enumerate(zip(left, right)):
        if a != b:
            return {'line': index + 1,
                    'actual': [line.decode(errors='replace') for line in left[max(0, index - 4):index + 5]],
                    'expected': [line.decode(errors='replace') for line in right[max(0, index - 4):index + 5]]}
    return {'actual_lines': len(left), 'expected_lines': len(right)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--evidence-dir', type=Path, default=os.environ.get('XP_LOOP_EVIDENCE_DIR'))
    args = parser.parse_args()
    golden_name, gzip_sha, raw_sha, raw_lines = GOLDENS[args.release]
    golden = (HERE / golden_name).read_bytes()
    assert digest(golden) == gzip_sha
    raw = gzip.decompress(golden)
    assert digest(raw) == raw_sha
    expected, counts = project(raw, args.release)
    template = (HERE / 'loop_oracle.cpp').read_text()
    fixture = transformed_fixture(template)
    queue = (HERE / 'queued_turns.inc').read_text()
    queue += r'''
static int stalledTurn() {
  EpubReaderActivity reader;
  reader.automaticPageTurnActive = true;
  reader.section->partial = true;
  reader.section->startOk = false;
  reader.section->currentPage = reader.section->pageCount - 1;
  loop_session::Bridge session(reader);
  reader.loop();
  XpEpubTestLoopObservation state{};
  xp_epub_test_loop_observe(session.rust, &state);
  assert(state.automatic && state.partial_failed);
  return 0;
}
'''
    fixture = replace_once(fixture, 'int main() {', queue + '''
int main(int argc, char** argv) {
  if (argc > 1) return std::string(argv[1]) == "stall" ? stalledTurn() : queuedTurns();''')
    paths = [HERE / name for name in ('loop_oracle.cpp', 'loop_session_fixture.h', 'loop_session_rust.inc',
                                     'overlay_actions_session_fixture.h', 'queued_turns.inc', 'test_loop_session.py')]
    paths.extend(sorted((ROOT / 'rust' / EPUB).rglob('*.rs')))
    paths.extend(ROOT / name for name in ('rust/crates/xp-ffi/include/xp_epub_session.h',
                                         'rust/crates/xp-ffi/include/xp_ui_reader.h',
                                         'rust/crates/xp-ui/src/reader/render.rs',
                                         'rust/crates/xp-ui/src/reader/input.rs'))
    hashes = {str(path.relative_to(ROOT)): digest(path.read_bytes()) for path in paths}
    sources = {EPUB / name: (ROOT / 'rust' / EPUB / name).read_text()
               for name in ('loop_owner.rs', 'loop_maintenance.rs')}
    test_name = 'reader_loop_oracle' + ('_release' if args.release else '')
    try:
        with tempfile.TemporaryDirectory(prefix='reader-loop-session-') as directory:
            work = Path(directory)
            evidence = args.evidence_dir / test_name if args.evidence_dir else work / 'evidence'
            evidence.mkdir(parents=True, exist_ok=True)
            (evidence / 'projected.trace').write_bytes(expected)
            (evidence / 'projection.json').write_text(json.dumps(counts, indent=2) + '\n')
            flags = rust_link_flags()

            def compile_fixture(name, code, archive=None):
                cpp = work / (name + '.cpp'); cpp.write_text(code)
                binary = work / name
                link = flags if archive is None else rust_link_flags(archive=str(archive))
                subprocess.run(['c++', '-std=c++17', '-UNDEBUG', '-O0', '-fsanitize=address,undefined',
                                f'-DLOOP_LOG_LEVEL={1 if args.release else 2}', '-I', str(HERE), '-I', str(ROOT / 'src'),
                                str(cpp), *link, '-o', str(binary)], check=True)
                return binary

            def capture(name, binary):
                result = subprocess.run([str(binary)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                (evidence / (name + '.stdout')).write_bytes(result.stdout)
                (evidence / (name + '.stderr')).write_bytes(result.stderr)
                return result

            binary = compile_fixture('candidate', fixture)
            queued = subprocess.check_output([str(binary), 'burst'])
            assert queued.count(b' turn 0 1') == 4 and queued.count(b' turn 1 1') == 5
            subprocess.run([str(binary), 'stall'], check=True, stdout=subprocess.PIPE)
            candidate = capture('candidate', binary)
            assert candidate.returncode == 0, candidate.stderr.decode(errors='replace')
            actual_events, expected_events = reader_events(candidate.stdout), reader_events(expected)
            assert actual_events == expected_events, mismatch(actual_events, expected_events)
            assert digest(candidate.stdout) == READER_TRACES[args.release]
            summary = {'test_name': test_name, 'cases': 4608, 'steps': 9216, 'release_log': args.release,
                       'original_gzip_sha256': gzip_sha, 'original_trace_sha256': raw_sha, 'original_trace_lines': raw_lines,
                       'projected_trace_sha256': digest(expected), 'projected_trace_lines': len(expected.splitlines()),
                       'candidate_trace_sha256': digest(candidate.stdout), 'projection_counts': counts,
                       'source_sha256': hashes, 'policy': 'one Rust owner per case; two real loop steps; full trace hash plus native event comparison',
                       'publication': 'exact five-fact sequence at create and after each build attempt; complete=0, estimate=pageCount',
                       'baseline': 'immutable ' + golden_name}
            (evidence / 'baseline.json').write_text(json.dumps(summary, indent=2) + '\n')
            print(json.dumps(summary), flush=True)
            if positive_only():
                return
            copied_repo = work / 'source'; copied_rust = copied_repo / 'rust'
            shutil.copytree(ROOT / 'rust', copied_rust, ignore=shutil.ignore_patterns('target', '__pycache__'))
            link_build_inputs(ROOT, copied_repo)
            target = work / 'target'
            for name, path, changed in rust_mutants(sources[EPUB / 'loop_owner.rs'], sources[EPUB / 'loop_maintenance.rs']):
                for source_path, original_source in sources.items():
                    (copied_rust / source_path).write_text(original_source)
                (copied_rust / path).write_text(changed)
                # Only a successful compile followed by divergence counts as a killed mutant.
                subprocess.run(['cargo', 'build', '--manifest-path', str(copied_rust / 'Cargo.toml'),
                                '--target-dir', str(target), '-p', 'xp-ffi', '--release', '--locked',
                                '--features', 'app-test,sd-font-catalog'], cwd=copied_rust, check=True)
                result = capture(name, compile_fixture(name, fixture, target / 'release/libxp_ffi.a'))
                killed = result.returncode != 0 or result.stdout != candidate.stdout
                record = {'test_name': test_name, 'mutant': name, 'kind': 'production-rust', 'source': str(path),
                          'original_source_sha256': digest(sources[path].encode()), 'mutant_source_sha256': digest(changed.encode()),
                          'returncode': result.returncode, 'trace_sha256': digest(result.stdout),
                          'stderr_sha256': digest(result.stderr), 'killed': killed}
                (evidence / (name + '.json')).write_text(json.dumps(record, indent=2) + '\n')
                print(json.dumps(record), flush=True)
                assert killed, ('actual Rust mutant survived', name)
    finally:
        assert (HERE / golden_name).read_bytes() == golden, 'immutable golden changed'
        for path, before in hashes.items():
            assert digest((ROOT / path).read_bytes()) == before, ('source changed during test', path)


if __name__ == '__main__':
    main()
