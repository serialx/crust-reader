"""Build the immutable fd624d61d side independently of the worktree's stores."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import generated_i18n_headers

OUT = ROOT / 'build/store_oracle'
BASE = 'fd624d61dc3694c5e9004650f9540a8cfacf8c9a'
SDK = '91af3399f451dc582971cf36d05b59ba607b3a84'
TLS = 'c765c831e5c2a0971410692f92f7a81d6ec65ec2'


def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)


def sdk_source(sdk, out):
    # Compile the SDK methods verbatim. Only the volume, clock and Serial are fake.
    code = (sdk / 'libs/hardware/SDCardManager/src/SDCardManager.cpp').read_text()
    methods = ['String SDCardManager::readFile(', 'bool SDCardManager::openFileForReadWithBackup(',
               'bool SDCardManager::openFileForWrite(const char* moduleName, const char* path,',
               'bool SDCardManager::recoverWrittenFile(', 'bool SDCardManager::replaceFile(',
               'bool SDCardManager::writeFile(']
    chunks = ['#include "HalStorage.h"']
    for signature in methods:
        start = code.index(signature)
        chunks.append(code[start:code.index('\n}', start) + 2])
    out.write_text('\n'.join(chunks) + '\n')


def build(base, candidate=False):
    tls = OUT / 'mbedtls'
    sdk = ROOT / 'freeink-sdk'
    for repo, pin in [(tls, TLS), (sdk, SDK)]:
        if subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=repo, text=True).strip() != pin:
            raise SystemExit(f'Wrong dependency revision in {repo}, expected {pin}')
        run('git', 'diff', '--quiet', 'HEAD', cwd=repo)
    paths = ['rust', 'src', 'lib', 'scripts', 'test/settings_store/stubs',
             'test/sync_golden/stubs', 'test/cmake/xp_ffi_host.cpp']
    # Take tracked sources from the working tree for the live side, including
    # uncommitted edits. Keep test-only exports out of the product crate.
    if candidate:
        paths.extend(["test/**/*.rs", "test/**/*.inc"])
    sources = (['git', 'ls-files', '-z', '--', *paths] if candidate else ['git', 'archive', BASE, *paths])
    unpack = ['tar', '-c', '--null', '-T', '-'] if candidate else ['cat']
    with subprocess.Popen(sources, cwd=ROOT, stdout=subprocess.PIPE) as files, \
            subprocess.Popen(unpack, cwd=ROOT, stdin=files.stdout, stdout=subprocess.PIPE) as archive:
        subprocess.run(['tar', '-xf', '-', '-C', base], stdin=archive.stdout, check=True)
        if archive.wait() or files.wait():
            raise SystemExit('Cannot export the pinned source')
    with (base / 'rust/crates/xp-ffi/src/lib.rs').open('a') as archive_root:
        archive_root.write('\n' + (HERE / 'exports.rs').read_text())
        if candidate:
            archive_root.write('\n' + (HERE / 'ko/exports.rs').read_text())
        driver = HERE / ('repair.rs' if candidate else 'legacy.rs')
        archive_root.write('\nmod oracle_driver {\n' + driver.read_text() + '}\n')
    if candidate:
        import joint
        joint.install(base)
        import trace_hooks
        trace_hooks.install(base)
        import leaves
        leaves.install(base)
        import state_probe
        state_probe.install(base)
    target = OUT / ('live-target' if candidate else 'target')
    jobs = min(4, int(os.environ.get('CARGO_BUILD_JOBS', '4')))
    run('cargo', 'build', '--locked', '-j', str(jobs), '--release', '--target-dir', target,
        '-p', 'xp-ffi', '--features', 'app-test,sd-font-catalog', cwd=base / 'rust')
    release = target / 'release'
    i18n, = generated_i18n_headers(release)
    src = base / 'src'
    lib = base / 'lib'
    test = base / 'test'
    includes = [HERE, base, test / 'settings_store/stubs', src, lib / 'Serialization', lib / 'DeviceSecret',
                lib / 'KOReaderSync', lib / 'HttpHeader', lib / 'Epub', i18n.parent,
                lib / 'BlePageTurner/include', sdk / 'libs/network/BleKeyboardHost/include',
                base / 'rust/crates/xp-ffi/include', tls / 'include', tls / 'library',
                test / 'sync_golden/stubs', ROOT]
    flags = [f'-I{i}' for i in includes]
    run('cc', '-c', tls / 'library/base64.c', *flags, '-DMBEDTLS_CONFIG_FILE="oracle_mbedtls.h"',
        '-o', base / 'base64.o')
    if sys.platform != 'darwin':
        run('cc', '-c', sdk / 'libs/font/FreeInkFont/third_party/freetype/src/base/md5.c',
            '-o', base / 'md5.o')
        flags.append(base / 'md5.o')
    sdk_source(sdk, base / 'Card.cpp')
    # As in settings_store, avoid the platform-only font registry.
    settings = (src / 'CrossPointSettings.cpp').read_text()
    (base / 'Settings.cpp').write_text(settings.replace('"ReaderFontSizes.h"', '"StoreTestFontSizes.h"'))
    stores = ['CrossPointState', 'LcpPassphraseStore', 'RecentPhysical' if candidate else 'RecentBooksStore', 'WifiCredentialStore',
              'OpdsServerStore', 'OpdsTokenStore', 'OpdsBrowserStores']
    if candidate:
        stores = [s for s in stores if s not in ('LcpPassphraseStore', 'OpdsTokenStore')]
        flags.extend(['-include', HERE / 'Trace.h', HERE / 'Trace.cpp'])
    account = [] if candidate else [lib / 'KOReaderSync/KOReaderCredentialStore.cpp',
                                    lib / 'KOReaderSync/KOReaderStorage.cpp']
    command = ['c++', '-std=c++20', '-O2', '-DSTORE_LIVE' if candidate else '-DSTORE_REFERENCE', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_CSS_FAULT_INJECTION',
        '-DFREEINK_CAP_FRONTLIGHT=1', '-DFREEINK_CAP_HAPTIC=1', '-DFREEINK_CAP_WARMLIGHT=1',
        '-DFREEINK_DEVICE_PICCO=1', *flags, HERE / 'Oracle.cpp', base / 'Card.cpp', base / 'Settings.cpp',
        *(src / f'{name}.cpp' for name in stores), *account, lib / 'Serialization/PersistableStore.cpp',
        lib / 'Serialization/ObfuscationUtils.cpp', lib / 'DeviceSecret/DeviceSecret.cpp',
        test / 'cmake/xp_ffi_host.cpp', base / 'base64.o', release / 'libxp_ffi.a', '-o', OUT / ('candidate' if candidate else 'oracle')]
    run(*command)
    return command


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate', action='store_true', help='build the live side from tracked worktree files')
    args = parser.parse_args()
    os.environ['RUSTC_BOOTSTRAP'] = '1'
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        build(Path(temp), args.candidate)
