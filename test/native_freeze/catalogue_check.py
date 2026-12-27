"""Compare all native catalogue schedules with the live update owner."""
from itertools import zip_longest
import os
from pathlib import Path
import subprocess
import tempfile

from reader_sources import ROOT, catalogue, definition, observe, replace_once
from rust_host import cxx_command

HERE = Path(__file__).resolve().parent
FIXTURE = HERE / 'catalogue'
FFI = ROOT / 'rust/crates/xp-ffi/src'
UPDATES = FFI / 'app/updates'


def stage(work):
    """Keep allocation and mutation sites tied to the shipping Rust methods."""
    def read(name):
        return (UPDATES / (name + '.rs')).read_text()

    code = read('bank')
    code = replace_once(code, 'malloc(bytes)', 'crate::request(bytes)')
    code = replace_once(code, 'free(p.as_ptr().cast())', 'crate::relinquish(p.as_ptr().cast())')
    (work / 'bank.rs').write_text(code)

    code = replace_once(read('buffers'), 'let mut buf = Bank::with_capacity_in',
                        'crate::tag::<u8>(c"label", false); let mut buf = Bank::with_capacity_in')
    # Match the reference compiler's std::string policy, including libc++ on Linux.
    macros = subprocess.check_output([*cxx_command(), '-std=c++20', '-dM', '-E', '-x', 'c++', '-'],
                                     input='#include <string>\n', text=True)
    selector = 'cfg!(target_os = "macos")'
    if code.count(selector) != 2:
        raise AssertionError('expected both label policy selectors in buffers.rs')
    code = code.replace(selector, 'true' if '#define _LIBCPP_VERSION ' in macros else 'false')
    (work / 'buffers.rs').write_text(code)
    code = read('catalogue')
    for statement, bank, kind, checked in [
            ('let strings_ok', 'strings', 'u8', 'true'),
            ('let files_ok', 'files', 'u8', 'true'),
            ('self.groups.reserve_exact', 'groups', 'u32', 'false'),
            ('self.families.reserve_exact', 'families', 'Family', 'false'),
            ('self.indices.reserve_exact', 'indices', 'u32', 'false')]:
        code = replace_once(code, statement, f'crate::tag::<{kind}>(c"{bank}", {checked}); ' + statement)
    code = replace_once(code, 'fn special(', 'pub fn special(')
    code = replace_once(code, 'self.indices.clear();', 'crate::output("clear filteredIndices_\\n".into()); self.indices.clear();')
    files = 'self.files = Bank::new_in(Heap);'
    strings = 'self.strings = Bank::new_in(Heap);'
    code = replace_once(code, files + '\n        ' + strings,
                        f'if crate::planted(c"release-order") {{ {strings} {files} }} else {{ {files} {strings} }}')
    (work / 'catalogue.rs').write_text(code)

    code = read('content')
    for field in ['phase', 'values']:
        code = code.replace(f'    {field}:', f'    pub {field}:', 1)
    code = replace_once(code, 'fn prepare_rows(', 'pub fn prepare_rows(')
    code = replace_once(code, 'self.values\n            .reserve_exact',
                        'crate::tag::<Label>(c"values", false); self.values.reserve_exact')
    code = replace_once(code, 'self.rows.reserve_exact(n.saturating_sub',
                        'crate::tag::<DataRow>(c"rows", false); self.rows.reserve_exact(n.saturating_sub')
    code = replace_once(code, 'self.rows.clear();', 'crate::output("clear rowItems_\\n".into()); self.rows.clear();')
    (work / 'content.rs').write_text(code)
    code = read('manifest')
    (work / 'manifest.rs').write_text(replace_once(code, 'data.allocate(', 'data.observed_allocate('))
    methods = [definition(read('fonts'), 'fn ' + name + '(') for name in ('change', 'filter', 'status', 'clear_rows')]
    (work / 'methods.rs').write_text('impl Screen {\n' + '\n'.join(methods) + '\n}\n' +
                                    definition(read('paint'), 'unsafe extern "C" fn row('))
    (work / 'live.rs').write_bytes((FIXTURE / 'live.rs').read_bytes())


def build(work, deps, sdk, live):
    work.mkdir(exist_ok=True)
    if live:
        stage(work)
        files = catalogue()
    else:
        (work / 'reference.rs').write_bytes((FIXTURE / 'reference.rs').read_bytes())
        files = {'catalogue.inc': (HERE / 'frozen/catalogue/catalogue.inc').read_text()}
    (work / 'catalogue.inc').write_text(observe(files)['catalogue.inc'])
    source = (FIXTURE / 'manifest.rs').read_text().replace('../../../rust/crates/xp-ffi/src', FFI.as_posix())
    (work / 'parser.rs').write_text(source)
    lib = work / 'parser.a'
    flags = ['--cfg', 'live'] if live else []
    for name in (['xp_core', 'xp_ui'] if live else ['xp_core']):
        archive = max(deps.glob(f'lib{name}-*.rlib'), key=lambda p: p.stat().st_mtime)
        flags.extend(['--extern', f'{name}={archive}'])
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort',
                    '-Clto=fat', '-Copt-level=1', '-L', f'dependency={deps}', *flags,
                    work / 'parser.rs', '-o', lib], check=True, cwd=ROOT / 'rust',
                   env=dict(os.environ, RUSTC_BOOTSTRAP='1'))
    exe = work / 'catalogue'
    subprocess.run([*cxx_command(), '-std=c++20', '-O1', '-UNDEBUG', '-fno-omit-frame-pointer',
                    *(['-DLIVE'] if live else []), '-I', work, '-I', sdk, '-I', FFI.parent / 'include',
                    FIXTURE / 'Trace.cpp', lib, '-o', exe], check=True)
    return exe


# Native request class -> (Rust bank, native element width, checked failure).
# The two host vectors use the measured ABI of the corresponding binary.
# Files are compared in bytes. Empty new[] and the one-byte Rust sentinel
# each reach malloc with one byte. Label growth is compared byte for byte.
BANKS = {
    'stringArena_': ('strings', 1, True),
    'files_': ('files', 1, True),
    'scriptGroupLabels_': ('groups', 4, False),
    'families_': ('families', 28, False),
    'filteredIndices_': ('indices', 4, False),
    'rowLabels_': ('values', 'string', False),
    'rowItems_': ('rows', 'item', False),
    'string growth': ('label', 1, False),
}


def schedules(binary):
    """One record per schedule, including repeated headers with different manifest bytes."""
    with tempfile.TemporaryFile() as trace:
        subprocess.run([binary], stdout=trace, timeout=60, check=True)
        trace.seek(0)
        events = []
        for line in trace:
            if line.startswith(b'case U ') and events:
                yield events
                events = []
            events.append(line.rstrip(b'\n'))
        if events:
            yield events


def normalize(events, abi, live):
    """Check each request at its event in the trace, retaining IDs and bank releases."""
    output = []
    pending = []
    site = None
    held = {}
    ordinal = 0
    families = groups = 0
    failed = False
    for line in events:
        if line.startswith(b'loan storage '):
            failed = line.startswith(b'loan storage 0')
            assert failed or not pending
        elif line.startswith(b'loan '):
            size, files, groups, families = map(int, line.split()[1:])
            pending = [('stringArena_', size), ('files_', files * 12)]
            if groups:
                pending.append(('scriptGroupLabels_', groups))
            if families:
                pending.extend([('families_', families), ('filteredIndices_', families)])
        elif line == b'reserve rows':
            assert not pending
            n = max(families + 2, groups + 1)
            pending = [('rowLabels_', n), ('rowItems_', n)]
        elif line.startswith(b'site '):
            assert live and site is None
            _, index, bank, width, checked = line.decode().split()
            site = int(index), bank, int(width), int(checked)
            continue
        elif line.startswith(b'allocate '):
            i, size, refused = map(int, line.split()[1:])
            ordinal += 1
            assert i == ordinal
            name, count = pending.pop(0) if pending else ('string growth', None)
            bank, width, checked = BANKS[name]
            if live:
                assert site and site[:2] == (i, bank) and site[3] == checked, (site, name, i)
                if isinstance(width, int):
                    assert site[2] == width
                width = site[2]
                site = None
            else:
                width = abi.get(width, width)
            units, extra = divmod(size, width)
            if bank == 'files' and count == 0:
                assert size == int(live)
                units = 0
            assert not extra and (count is None or units == count), (name, size, width, count)
            if not refused:
                held[i] = bank
            output.append((i, bank, units, refused))
            if refused and not checked:
                # The reference unwinds native objects. The live worker must
                # terminate here, before any later operation can run.
                assert events[-1] == b'host allocation threw' or live
                return output, (i, bank)
            continue
        elif line.startswith(b'release '):
            i = int(line.split()[1])
            if held.pop(i) == 'label':
                # Verify each release exactly once via held. C++ assign can
                # retain capacity for later rows. Rust clears the label vector
                # before building the replacement. Bank frees stay ordered.
                continue
        elif failed and line.startswith((b'file ', b'arena ')):
            # Native new[] zero-initializes the surviving half. Rust reserves
            # capacity only. Neither side has a readable catalogue on failure.
            assert not live
            continue
        output.append(line)
    assert not site and not held
    return output, None


def compare(reference, actual, abi, status=0):
    expected, refusal = normalize(reference, abi, False)
    result, stopped = normalize(actual, abi, True)
    if refusal:
        i, bank = refusal
        # Same contract as ui_updates/trace/verify.py. No exception unwinds Rust.
        assert status == 86, f'refusal {i} at {bank} did not terminate (exit {status})'
        assert actual.count(f'refused {i}'.encode()) == 1
        assert actual[-3:] == [
            next(line for line in actual if line.startswith(f'allocate {i} '.encode())),
            f'refused {i}'.encode(),
            f'abort {i} {bank} PANIC (exception/abort) abort() was called at PC 0x... on core 0'.encode()]
    else:
        assert status == 0
    assert refusal == stopped, (refusal, stopped)
    if result != expected:
        for i, (a, b) in enumerate(zip_longest(expected, result)):
            if a != b:
                raise AssertionError(f'{reference[0]!r}, event {i}: {str(a)[:120]} != {str(b)[:120]}')


def check(old, live):
    string, item = map(int, subprocess.check_output([old, '--abi']).split())
    abi = {'string': string, 'item': item}
    reference = schedules(old)
    current = schedules(live)
    files = sweeps = refusals = terminal = 0
    remaining = []
    controls = {}
    for expected in reference:
        fields = expected[0].decode().split()
        if fields[2] not in ('sweep', 'reserve'):
            compare(expected, next(current), abi)
            files += 1
            continue
        group, count = fields[3:5]
        fail = fields[5] if fields[2] == 'reserve' else '0'
        if fail == '0':
            assert not remaining
            # Every allocation of this successful baseline must be refused
            # once, in order, under the same group and family counts.
            remaining = [(group, count, e.split()[1].decode()) for e in expected if e.startswith(b'allocate ')]
        else:
            assert remaining.pop(0) == (group, count, fail)
        args = [live, 'normal', group, count, fail]
        run = subprocess.run(args, stdout=subprocess.PIPE, timeout=10)
        compare(expected, run.stdout.splitlines(), abi, run.returncode)
        if fail == '0':
            sweeps += 1
            controls.setdefault('normal', (expected, args))
        else:
            refusals += 1
            if run.returncode == 86:
                terminal += 1
                controls.setdefault('terminal', (expected, args))
    assert next(current, None) is None
    assert files == 109 and sweeps == 2 and not remaining
    assert refusals - terminal == 4
    print(f'catalogue: {files + sweeps + refusals} schedules matched '
          f'({files} file, {sweeps} sweeps, {refusals} refusals of which {terminal} terminal)')
    for fault in ['all', 'status', 'late-status', 'extra-clear', 'release-order', 'absorbed']:
        expected, args = controls['terminal' if fault == 'absorbed' else 'normal']
        run = subprocess.run([live, fault, *args[2:]], stdout=subprocess.PIPE, timeout=10, check=True)
        try:
            compare(expected, run.stdout.splitlines(), abi, run.returncode)
        except AssertionError as error:
            if fault == 'absorbed':
                assert 'did not terminate' in str(error), error
            else:
                assert 'event ' in str(error), error
            print(f'rejected {fault}: {error}')
        else:
            raise AssertionError(f'survived: {fault}')


def run(directory, deps, sdk):
    directory = directory.resolve()
    check(build(directory / 'old-catalogue', deps, sdk, False),
          build(directory / 'live-catalogue', deps, sdk, True))
