"""Compare the sync subset in memory, including each ordered allocation refusal."""
import argparse
from io import BytesIO
import hashlib
import json
import lzma
import os
from pathlib import Path
import subprocess
import tempfile

import build
import corpus
import ordered
import run

HERE = Path(__file__).resolve().parent / 'ko'


def pack(rows):
    return ('\n'.join(rows) + '\n').encode('ascii')


class Commands:
    def __init__(self, rows):
        self.data = pack(rows)

    def open(self, mode):
        return BytesIO(self.data)


def check_trace():
    # The pin covers the full stream, including the stores we skip below.
    rows = list(dict.fromkeys(corpus.generated(run.ORACLE)))
    pin = hashlib.sha256(pack(rows)).hexdigest().encode() + b'\n'
    commands = Commands(row for row in rows if row.split()[1] == 'ko')
    records = BytesIO()
    events = BytesIO()
    with lzma.open(ordered.PIN) as trace, lzma.open(run.GOLDEN) as golden:
        if trace.readline() != pin or golden.readline() != pin:
            raise run.Difference('wrong command stream or host ABI')
        for row in rows:
            for _ in row.split()[4:]:
                value, result = ordered.record(trace), golden.readline()
                if row.split()[1] == 'ko':
                    records.write(result)
                    events.write(ordered.COUNT.pack(len(value) // ordered.EVENT.size))
                    events.write(value)
        if trace.read(1) or golden.read(1):
            raise run.Difference('trailing records in pin')
    records.seek(0)
    events.seek(0)
    with tempfile.TemporaryDirectory(dir=run.OUT) as tmp:
        path = Path(tmp) / 'ordered'
        child = subprocess.run([run.OUT / 'candidate', '--trace', path], input=commands.data,
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True)
        repairs = json.loads((run.HERE / 'repair.json').read_text())
        count = run.compare(commands, records, BytesIO(child.stdout), repairs)
        with path.open('rb') as stream:
            total, refusals = ordered.check(commands, events, stream)
    print(f'{count} sync operations, {total} ordered events, {refusals} refusals matched')


def check_recovery():
    """Compare the real Rust editor save immediately after a refused load."""
    for operations in ('load@rust0 owner load', 'load load@rust0 owner load',
                       'load load@str0 owner load', 'load load@read owner load'):
        commands = pack([corpus.case('ko', corpus.seeds()['ko'], operations)])

        def records(binary):
            child = subprocess.run([binary], input=commands, stdout=subprocess.PIPE,
                                   stderr=subprocess.DEVNULL, check=True)
            return child.stdout.splitlines()

        expected = records(run.ORACLE)
        actual = records(run.OUT / 'candidate')
        if (len(expected) != len(operations.split()) or expected != actual or
                not expected[-3].startswith(b'0\t') or not expected[-1].startswith(b'1\t') or
                b'\tio write/' not in expected[-2] or b'\tio rename ' not in expected[-2]):
            raise run.Difference('editor recovery')
    print('4 failed loads followed by editor write, rename and successful reload matched')


def native_calls(base):
    reader = (base / 'src/activities/reader/RustEpubResources.cpp').read_text()
    main = (base / 'src/main.cpp').read_text()
    client = (base / 'lib/KOReaderSync/KOReaderSyncClient.cpp').read_text()

    def body(signature):
        start = client.index(signature)
        if signature.startswith('std::string copy'):
            return client[start:].splitlines()[0]
        return client[start:client.index('\n}', start) + 2]

    present, = (line.partition(' = ')[2].rstrip(',') for line in reader.splitlines()
                if '.has_sync_credentials =' in line)
    boot, = (line.strip() for line in main.splitlines() if 'ko::load();' in line)
    return '\n'.join(['extern "C" XpKoOptions oracle_sync_options(float);',
                      'extern "C" bool oracle_sync_filename();',
                      'extern "C" bool oracle_sync_sleep();',
                      'constexpr auto options = oracle_sync_options;',
                      'constexpr auto filename = oracle_sync_filename;',
                      'constexpr auto xp_reader_sleep_enabled = oracle_sync_sleep;',
                      f'void boot() {{ {boot} }}', f'constexpr auto present = {present};',
                      body('std::string copy('),
                      body('XpSyncSpan xp_ko_secret('), body('void xp_ko_header(')]) + '\n'


def compile_probe(base, command):
    # Reuse the candidate's instrumented archive, card and SDK dependencies.
    import trace_hooks
    from shutil import copytree

    frozen = base / 'frozen'
    copytree(HERE / 'frozen', frozen, dirs_exist_ok=True)
    trace_hooks.replace(frozen / 'LiveSync.h', '<KOReaderCredentialStore.cpp>', '"KOReaderCredentialStore.cpp"')
    trace_hooks.replace(frozen / 'KOReaderCredentialStore.cpp', 'std::mutex', 'ordered::Mutex<1>')
    probe = base / 'probe'
    probe.mkdir(exist_ok=True)
    (probe / 'LiveSync.h').write_bytes((build.HERE / 'LiveSync.h').read_bytes())
    for folder in (frozen, probe):
        for index, field in enumerate(('username', 'password'), 2):
            op = f'ko::text().{field}.clear();'
            event = f' ordered::emit(ordered::Clear, {index}, ko::text().{field}.size());'
            trace_hooks.replace(folder / 'LiveSync.h', op, op + event)
    (base / 'Calls.inc').write_text(native_calls(base))
    cmd = command.copy()
    cmd[1:1] = ['-DKO_LIFETIME', HERE / 'Lifetime.cpp', HERE / 'Reference.cpp',
                build.HERE.parent / 'settings_store/LegacyCodec.cpp']
    cmd[-1] = run.OUT / 'ko-lifetime'
    build.run(*cmd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', action='store_true', help='build the live store and lifetime probes')
    args = parser.parse_args()
    if args.build:
        os.environ['RUSTC_BOOTSTRAP'] = '1'
        with tempfile.TemporaryDirectory(dir=run.OUT) as tmp:
            base = Path(tmp)
            compile_probe(base, build.build(base, True))
    check_trace()
    check_recovery()
    subprocess.run([run.OUT / 'ko-lifetime'], check=True)


if __name__ == '__main__':
    try:
        main()
    except run.Difference:
        raise SystemExit('sync store result or ordered trace mismatch') from None
