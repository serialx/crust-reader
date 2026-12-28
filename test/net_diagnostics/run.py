"""Freeze the J5D diagnostic stream without retaining any input or log line."""
import argparse
import hashlib
import re
from pathlib import Path
import subprocess
import tempfile
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command, rustc_cxx_link_args

FLAGS = ['-std=c++20', '-I', HERE / 'stubs', '-I', ROOT / 'lib/Logging',
         '-I', ROOT / 'rust/crates/xp-ffi/include']


EXPECTED = {
    -1: '878d16759ea23c4a9afb78659b973a5c5dae016f3c48500206b4dd60a9cd7cc4',
    0: 'b56db1309e173a122db4d226a04d54cfd7db34b59527ca44b4b81dd199e8bb4a',
    1: '983f4be7c3f2516075b5bf4044e7d7f3b1ce8106014cbb587ddf5a197da72b52',
    2: 'e96fe912dfed0d25daab2b93b07c5c4694405da6c26d381dc1d46734f83bd852',
}


def transcript(work, level):
    binary = work / 'probe'
    flags = [] if level < 0 else ['-DENABLE_SERIAL_LOG', f'-DLOG_LEVEL={level}']
    source = HERE / 'probe.cpp'
    subprocess.run([*cxx_command(), *FLAGS, *flags, '-I', HERE, source, '-o', binary], check=True)
    # Darwin and glibc print a null pointer differently.
    return subprocess.check_output([binary]).replace(b'server=(nil)', b'server=0x0')


def shipping(work, level, fault):
    ffi = ROOT / 'rust/crates/xp-ffi/src'
    # net_log::subscription needs this type even though J5D has no subscription cases.
    plugin = (ffi / 'plugin.rs').read_text()
    diagnostic = re.search(r'^(?:#\[[^\n]+\]\n)*pub\(crate\) enum SubscriptionDiagnostic \{.*?^\}',
                           plugin, re.M | re.S)
    if not diagnostic:
        raise SystemExit('cannot extract SubscriptionDiagnostic from plugin.rs')
    modules = {'plugin': diagnostic[0]}
    functions = []
    for name, src, module, ty in [
        ('lifecycle', 'web/lifecycle', 'web::lifecycle', 'Log'),
        ('file', 'web', 'web', 'Event'),
        ('upload', 'web', 'web', 'TransferEvent'),
        ('config', 'web/config', 'web::config', 'Event'),
        ('fetch', 'web/fetch', 'web::fetch', 'Diagnostic'),
        ('job', 'web/jobs', 'web::jobs', 'Event'),
        ('font', 'web/fonts', 'web::fonts', 'Event'),
        ('http', 'http_transfer/abi', 'http_transfer::abi', 'Diagnostic'),
        ('wifi', '../../xp-ui/src/network/wifi_physical', 'network::wifi_physical', 'Diagnostic'),
    ]:
        text = (ffi / (src + '.rs')).read_text()
        body = re.search(r'enum ' + ty + r' \{.*?\n\}', text, re.S)[0]
        first, _, second = module.partition('::')
        chunk = 'pub ' + body
        if second:
            chunk = 'pub mod ' + second + '{' + chunk + '}'
        modules[first] = modules.get(first, '') + chunk
        variants = re.findall(r'^    (\w+)', body, re.M)
        path = module + '::' + ty
        functions.append(f'fn {name}_event(i:u32)->{path}{{' + ''.join(
            f'if i=={path}::{v} as u32 {{return {path}::{v};}}' for v in variants) + 'panic!()}')
    (work / 'events.rs').write_text(''.join('pub mod ' + k + '{' + v + '}' for k, v in modules.items())
                                    + ''.join(functions))
    source = (ffi / 'net_log.rs').read_text()
    if fault:
        source = source.replace('line!(ERR, c"WEB", "Out of memory")',
                                'line!(DBG, c"WEB", "Out of memory")')
    (work / 'net_log.rs').write_text(source)
    (work / 'probe.rs').write_bytes((HERE / 'probe.rs').read_bytes())
    cfg = 'off' if level < 0 else str(level)
    flags = [] if level < 0 else ['-DENABLE_SERIAL_LOG', f'-DLOG_LEVEL={level}']
    binary = work / 'shipping'
    objects = []
    for source in (HERE / 'probe.cpp', ROOT / 'src/network/NetLog.cpp'):
        obj = work / (source.stem + '.o')
        subprocess.run([*cxx_command(), *FLAGS, *flags, '-DNETD', '-c', source, '-o', obj], check=True)
        objects.append(obj)
    if sys.platform == 'darwin':
        links = ['-lc++', *(f'-Clink-arg={obj}' for obj in objects)]
    else:
        links = rustc_cxx_link_args(*objects)
    platform = work / 'target/debug'
    subprocess.run(['rustc', '--edition=2021', '-Cpanic=abort', *links,
                    '--extern', f'crust_platform={platform}/libcrust_platform.rlib',
                    '-L', f'dependency={platform}/deps',
                    '--cfg', f'xp_log_level="{cfg}"', work / 'probe.rs', '-o', binary], check=True)
    return subprocess.check_output([binary]).replace(b'server=(nil)', b'server=0x0')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fault', action='store_true')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as path:
        work = Path(path)
        # All four probes use the same native printf binding as the shipping logger.
        subprocess.run(['cargo', 'build', '--locked', '--manifest-path', ROOT / 'rust/Cargo.toml',
                        '--target-dir', work / 'target', '-p', 'crust-platform'], check=True)
        for level in (-1, 0, 1, 2):
            output = transcript(work, level)
            if hashlib.sha256(output).hexdigest() != EXPECTED[level]:
                raise SystemExit(f'diagnostic stream differs at level {level}')
            # Two dead C cases have no Rust producer. The pinned J5D digest still covers them.
            output = re.sub(rb'(\[\d+ (?:3 2|7 14)\])[^[]*', rb'\1', output)
            actual = shipping(work, level, args.fault)
            if actual != output:
                index = next((i for i, (a, b) in enumerate(zip(actual, output)) if a != b),
                             min(len(actual), len(output)))
                raise SystemExit(f'Rust differs at level {level}, byte {index}')
            print(f'level {level} matches J5D')


if __name__ == '__main__':
    main()
