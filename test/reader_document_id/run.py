#!/usr/bin/env python3
"""Compare shipping reader sampling to the retained native KOReader implementation."""
import argparse, io, os, pathlib, re, subprocess, sys, zipfile
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
p = argparse.ArgumentParser()
p.add_argument('--build', type=pathlib.Path, required=True)
p.add_argument('--archive', type=pathlib.Path)
a = p.parse_args()
# No reader may borrow the reserved document callback, even on paths the
# fixture doesn't enter. The declaration and layout assertions can go away.
for path in (ROOT / 'rust/crates/xp-ffi/src').rglob('*.rs'):
    if re.search(r'\.\s*document_io\b', path.read_text()):
        raise AssertionError(f'{path}: reader must use the direct document API')
a.build.mkdir(parents=True, exist_ok=True)
archive = a.archive
if archive is None:
    target = a.build / 'rust'
    subprocess.run(['cargo', 'build', '--offline', '--release', '--manifest-path', str(ROOT / 'rust/Cargo.toml'), '-p', 'xp-ffi', '--features', 'chapter-test,sd-font-catalog'], env=dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_BUILD_JOBS='2'), check=True)
    archive = target / 'release/libxp_ffi.a'
includes = [a.build, HERE, HERE / 'stubs', ROOT / 'src/activities/reader', ROOT / 'rust/crates/xp-ffi/include', ROOT / 'lib/KOReaderSync', ROOT / 'lib/CrossPointPosition', ROOT / 'test/crosspoint_settings/stubs']
# Generate a real plain EPUB; no binary fixture is checked in.
book = io.BytesIO()
with zipfile.ZipFile(book, 'w') as z:
    z.writestr('mimetype', 'application/epub+zip')
    z.writestr('META-INF/container.xml', '<container><rootfiles><rootfile full-path="package.opf"/></rootfiles></container>')
    z.writestr('package.opf', '<package><metadata><title>Test</title></metadata><manifest><item id="c" href="chapter.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>')
    z.writestr('chapter.xhtml', '<p>Still here</p>')
(a.build / 'BookData.inc').write_text(','.join(map(str, book.getvalue())))
sources = [HERE / 'legacy/RustReaderDocument.cpp', HERE / 'Oracle.cpp', HERE / 'ManualSync.cpp', HERE / 'SyncSettings.cpp', ROOT / 'src/activities/reader/RustReaderDocument.cpp', ROOT / 'test/sync_golden/legacy/KOReaderDocumentId.cpp', ROOT / 'test/cmake/xp_ffi_host.cpp']
crypto = [] if sys.platform == 'darwin' else ['-lcrypto']
# ManualSync initializes the app, including the network modes. None of
# these device calls can be reached by a document or manual sync test.
traps = a.build / 'TransferTraps.cpp'
headers = ['rust/crates/xp-ffi/include/xp_web_physical.h',
           'rust/crates/xp-ffi/include/xp_web_storage.h',
           'lib/hal/HalWebSocket.h']
with traps.open('w') as out:
    print('#include <cstdlib>\n#include <xp_ui_network.h>', file=out)
    for header in headers:
        print(f'#include "{ROOT / header}"', file=out)
    print('extern "C" {', file=out)
    for header in headers:
        declarations = (ROOT / header).read_text()
        for signature in re.findall(r'^[\w *]+(?:xp|hal)_web_\w+\([^;]*\);', declarations, re.M):
            print(signature[:-1], '{ std::abort(); }', file=out)
    print("""
    struct Page { XpWebText bytes, etag; };
    extern const Page XP_WEB_PAGES[12] = {};
    extern const uint8_t* const XP_HOME_ICONS[7] = {};
    void xp_native_boot_logo(XpUiRect) { std::abort(); }
    uint32_t xp_native_front_order() { std::abort(); }
    bool xp_prepare_join_network() { std::abort(); }
    uint8_t xp_transfer_layout(XpUiCalibreLayout*) { std::abort(); }
    """, file=out)
    radio = (ROOT / 'src/network/TransferRadio.cpp').read_text()
    radio += (ROOT / 'test/net_diagnostics/legacy/radio.inc').read_text()
    for signature in re.findall(r'^[\w *]+xp_web_\w+\([^)]*\) \{', radio, re.M):
        print(signature, 'std::abort(); }', file=out)
    # The shipping App also links the end menu, update and sleep screens. Trap any attempt
    # to touch their device resources, including the flash partition and physical buttons.
    app = ROOT / 'rust/crates/xp-ffi/src/app'
    names = {name for path in app.rglob('*.rs')
             for name in re.findall(r'\bfn (xp_(?:end|update|native_sleep|native_button)_\w+)\(', path.read_text())}
    # Home, notes and QR are linked through the application but never run here.
    for folder in ('app/home_platform.rs', 'app/home_platform/cache.rs', 'app/qr.rs', 'app/clippings/client.rs', 'notes/mod.rs'):
        text = (app.parent / folder).read_text()
        names.update(re.findall(r'^    (?:safe )?fn (xp_(?:home|qr|clip|notes)_\w+)\(', text, re.M))
    for name in sorted(names):
        print(f'void {name}() {{ std::abort(); }}', file=out)
    print('}', file=out)
sources.append(traps)
subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-O1', '-g', '-UNDEBUG', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_CSS_FAULT_INJECTION=1', '-Wno-deprecated-declarations', '-fsanitize=address,undefined', '-fno-sanitize-recover=all', *[f'-I{x}' for x in includes], *map(str, sources), str(archive), *crypto, '-o', str(a.build / 'oracle')], check=True)
subprocess.run([str(a.build / 'oracle'), str(ROOT / 'test/epubs/test_hidden.epub')], check=True)
