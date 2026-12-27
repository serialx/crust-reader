#!/usr/bin/env python3
"""Freeze or replay PNG consumer and mutation outcomes, including old hangs."""
import argparse
import concurrent.futures
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
from png_cases import bmp_chunk_case, cases, transition_cases
from run import unpack

ROOT = Path(__file__).resolve().parent

# Compile the actual loan and decoder against a file with observable moves.
# The clock observer is only live between successful lending and return.
LOAN_CPP = r"""
#include <xp_ffi.h>
#include <xp_book.h>
#include <cstdio>
#include <cstring>
#include <string>
#include <utility>
#include <new>
#include <cassert>
#define LOG_DBG(...)
static uint32_t now;
static uint32_t millis() { printf(" now=%u", now); return now; }
static void vTaskDelay(uint32_t ticks);
static bool refuse;
struct HalFile {
  const uint8_t* bytes;
  size_t length, pos = 0;
  HalFile() : bytes(nullptr), length(0) { printf(" empty"); }
  HalFile(const uint8_t* b, size_t n) : bytes(b), length(n) {}
  HalFile(HalFile&& f) : bytes(std::exchange(f.bytes, nullptr)), length(f.length) { printf(" move"); }
  HalFile& operator=(HalFile&& f) {
    assert(!bytes && f.bytes);
    bytes = std::exchange(f.bytes, nullptr);
    printf(" return");
    return *this;
  }
  size_t size() { assert(bytes); printf(" size"); return length; }
  size_t position() { return pos; }
  bool seek(size_t n) { pos = n; return n <= length; }
  int read(uint8_t* out, size_t n) {
    assert(bytes && n <= length - pos);
    if (!pos) printf(" read");
    memcpy(out, bytes + pos, n);
    pos += n;
    return n;
  }
};
struct RenderConfig { int maxWidth, maxHeight; std::string cachePath; };
struct GfxRenderer {
  int getScreenWidth() { printf(" width"); return 8; }
  int getScreenHeight() { printf(" height"); return 5; }
};
extern "C" { GfxRenderer renderer; }
XpImageTarget imageWriteTarget(GfxRenderer& gfx) {
  assert(&gfx == &renderer);
  printf(" target");
  static uint8_t pixels[5];
  return {pixels, 5, 1, 0, 5, 8, 5, 0, 0, 0};
}
void logPngDiagnostic(uint32_t event, auto...) { printf(" png=%u", event); }
void logImageDiagnostic(uint32_t event, uint32_t, uint32_t, uint32_t, uint32_t,
                        const char*, const char*, uint8_t color, uint8_t depth) {
  printf(" image=%u/%u/%u", event, color, depth);
}
namespace PngToFramebufferConverter { void* lendOverlay(GfxRenderer&, HalFile*, XpPngServices*); }
struct OriginalLoan {
  RenderConfig config;
  HalFile input, cache;
  GfxRenderer& renderer;
  const RenderConfig& options;
  const char* path;
  uint32_t lastYieldMs, decodeStart;
  uint8_t color, depth;
};
#include "converter.inc"
static void vTaskDelay(uint32_t ticks) {
  printf(" tick=%u@%u", ticks, live ? live->context.lastYieldMs : now);
}
#include "leaves.inc"
extern "C" void* open_test(const uint8_t* data, size_t size, bool fail) {
  assert(!live);
  printf("\nopen");
  now = UINT32_MAX - 99;
  refuse = fail;
  return new HalFile(data, size);
}
extern "C" int close_test(HalFile* file) {
  assert(file->bytes && !live);
  printf(" close");
  delete file;
  return 1;
}
extern "C" void sample(uint32_t n) { now = n; }
extern "C" void legacy() {
  uint32_t lastYieldMs = 100;
  for (now = 349; now <= 350; ++now) { LEGACY_YIELD }
  printf(" last=%u", lastYieldMs);
}
"""

LOAN_RS = r"""
use std::{ffi::c_void, mem::MaybeUninit, ptr};
type Raw = *mut c_void;
type Paint<T> = Result<T, Refused>;
#[derive(Debug)]
struct Refused;
struct File { raw: Raw, png: Raw, leaves: Leaves }
struct Leaves { file_close: unsafe extern "C" fn(Raw) -> i32 }
struct Card;
extern "C" {
    fn open_test(data: *const u8, size: usize, fail: bool) -> Raw;
    fn close_test(file: Raw) -> i32;
    fn sample(n: u32);
    fn legacy();
    fn xp_native_sleep_png(file: Raw, out: *mut png::Callbacks) -> Raw;
    fn xp_native_sleep_png_drop(png: Raw, file: Raw);
}
include!("loan.inc");

unsafe fn exercise(data: &[u8], size: usize, refuse: bool, probe: bool, success: bool) {
    let mut file = File { raw: open_test(data.as_ptr(), size, refuse), png: ptr::null_mut(),
                          leaves: Leaves { file_close: close_test } };
    let loan = Card.png(&mut file);
    if refuse || size > u32::MAX as usize {
        assert!(loan.is_err() && file.png.is_null());
        return;
    }
    let io = loan.unwrap();
    assert!(Card.png(&mut file).is_err());
    assert_eq!(io.size as usize, size);
    assert_eq!(io.target.is_none(), cfg!(feature="display-uc8253"));
    assert!(!(io.write)(io.context, 0, ptr::null(), 0));
    if probe {
        let (mut w, mut h) = (0, 0);
        assert!(png::xp_png_dimensions(io.context, io.read, io.size, &mut w, &mut h));
        assert_eq!((w, h), (7, 5));
        return;
    }
    let config = xp_core::image::Config { x: 0, y: 0, max_width: 8, max_height: 5,
        screen_width: 8, screen_height: 5, crop_x: 0., crop_y: 0., exact: 0,
        dither: 0, alpha: 1, kind: 0 };
    // The first two samples straddle the threshold across u32 wrap.
    for n in [149, 150] {
        sample(n);
        (io.progress)(io.context);
    }
    sample(401);
    #[cfg(feature="display-uc8253")]
    let ok = {
        unsafe extern "C" fn row(raw: Raw, y: i32) -> *mut u8 {
            assert!((0..5).contains(&y));
            raw.cast::<u8>().add(2 * y as usize)
        }
        let mut pixels = [0u8; 10];
        png::overlay::xp_png_overlay(&io, &config, pixels.as_mut_ptr().cast(), Some(row), None)
            == png::Fault::None
    };
    #[cfg(not(feature="display-uc8253"))]
    let ok = png::xp_png_render(&io, &config, false);
    assert_eq!(ok, success);
}
fn main() {
    let data = include_bytes!("valid.png");
    let bad = include_bytes!("invalid.png");
    // All callback contexts and their byte slices outlive the synchronous operation.
    unsafe {
        legacy();
        exercise(data, data.len(), true, false, false);
        exercise(data, usize::MAX, false, false, false);
        exercise(data, data.len(), false, true, true);
        for _ in 0..2 { exercise(data, data.len(), false, false, true); }
        exercise(bad, bad.len(), false, false, false);
    }
}
"""


def sleep_loan(work, target):
    import sys
    from png_cases import png
    repo = ROOT.parents[1]
    sys.path.insert(0, str(repo / 'test'))
    from reader_lifecycle.extract import definition

    ffi = repo / 'rust/crates/xp-ffi'
    src = ffi / 'src'
    card = (src / 'app/sleep_device/card.rs').read_text()
    converter = (repo / 'lib/Epub/Epub/converters/PngToFramebufferConverter.cpp').read_text()
    alloc = """
      static void* operator new(size_t n, const std::nothrow_t&) noexcept {
        assert(n == sizeof(OriginalLoan));
        printf(" allocate");
        return refuse ? nullptr : ::operator new(n, std::nothrow);
      }
      static void operator delete(void* p) { printf(" delete"); ::operator delete(p); }
    """
    body = converter[converter.index('namespace {'):]
    body = body.replace('struct OverlayInput {', 'struct OverlayInput {' + alloc)
    body = body.replace('delete input;', 'assert(live == input); live = nullptr; delete input;')
    body = body.replace('extern "C" void xp_native_sleep_png_drop', 'static OverlayInput* live;\n'
                        'extern "C" void xp_native_sleep_png_drop')
    (work / 'converter.inc').write_text(body)
    wrapper = definition((repo / 'src/activities/boot_sleep/SleepFiles.cpp').read_text(),
                         'extern "C" void* xp_native_sleep_png(')
    wrapper = wrapper.replace('return PngToFramebufferConverter::lendOverlay(renderer, file, out);',
                              'return live = static_cast<OverlayInput*>('
                              'PngToFramebufferConverter::lendOverlay(renderer, file, out));')
    leaves = [wrapper, 'extern "C" ' + definition((repo / 'lib/LibraryIndex/LibraryCard.cpp').read_text(),
                                                  'uint32_t xp_card_now('),
              definition((repo / 'src/activities/reader/RustReaderLookup.cpp').read_text(),
                         'extern "C" void xp_reader_yield(')]
    (work / 'leaves.inc').write_text('\n'.join(leaves))
    legacy = definition((ROOT / 'legacy/ImageToFramebufferDecoder.cpp').read_text(),
                        'void ImageToFramebufferDecoder::yieldDuringDecode(')
    (work / 'loan.cpp').write_text(LOAN_CPP.replace('LEGACY_YIELD', legacy.split('{', 1)[1][:-1]))
    stub = (repo / 'test/cmake/xp_ffi_host.cpp').read_text()
    weak = [definition(stub, '__attribute__((weak)) ' + name) for name in
            ('void xp_reader_yield(', 'uint32_t xp_card_now(')]
    (work / 'weak.cpp').write_text('#include <cstdlib>\n#include <cstdint>\nextern "C" {\n' +
                                   '\n'.join(weak) + '\n}')
    subprocess.run(['c++', '-std=c++20', '-DXP_APP_TEST', '-I', ffi / 'include',
                    '-I', repo / 'test/sdfont_legacy/abi', '-c', 'loan.cpp', 'weak.cpp'], cwd=work, check=True)

    (work / 'valid.png').write_bytes(png())
    (work / 'invalid.png').write_bytes(cases()['invalid-history'])
    (work / 'loan.rs').write_text(f'#[path="{src / "png.rs"}"] mod png;\n' + LOAN_RS)
    loan = '\n'.join([
        'impl File { fn release_probe(&mut self) {}', definition(card, 'fn finish('), '}',
        definition(card, 'impl Drop for File'),
        'impl Card {', definition(card, 'fn png('), '}',
        '#[no_mangle]', definition((src / 'book_policy.rs').read_text(),
                                   'pub unsafe extern "C" fn xp_book_image_yield('),
    ])
    subprocess.run(['cargo', 'build', '--locked', '--offline', '-p', 'xp-core',
                    '--target-dir', target.resolve()], cwd=repo / 'rust', check=True)
    lib = target.resolve() / 'debug'
    start = 'open size allocate move empty now=4294967196 width height size'
    end = ' return delete close'
    decode = start + ' now=149 now=150 tick=1@150 read image=267/2/8 now=401 tick=1@401'
    for mode in ('buffered', 'resident'):
        flags = ['--cfg', 'feature="display-uc8253"'] if mode == 'resident' else []
        success = decode + (' target' * 5 if mode == 'buffered' else '') + end
        expected = ['now=349 now=350 tick=1@350 last=350',
                    'open size allocate close', 'open size close', start + ' read' + end,
                    success, success, decode + ' png=26' + end]
        for mutant in (False, True):
            code = loan.replace('< 250', '<= 250') if mutant else loan
            (work / 'loan.inc').write_text(code)
            subprocess.run(['rustc', '--edition=2021', work / 'loan.rs', '-o', work / 'loan',
                            '-L', lib / 'deps', '--extern', f'xp_core={lib / "libxp_core.rlib"}',
                            '-C', f'link-arg={work}/loan.o', '-C', f'link-arg={work}/weak.o',
                            '-C', 'link-arg=-lc++' if sys.platform == 'darwin' else 'link-arg=-lstdc++',
                            *flags], cwd=repo / 'rust', check=True)
            result = subprocess.check_output([work / 'loan'], text=True).strip().splitlines()
            if mutant:
                assert result != expected and all('tick=1@150' not in line for line in result[4:])
                print(mode, 'caught missed equality yield')
            else:
                assert result == expected, (mode, result, expected)
                print(mode, *result, sep='\n')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('build', type=Path)
    parser.add_argument('--sleep-loan', action='store_true')
    parser.add_argument('--capture', action='store_true')
    parser.add_argument('--output', type=Path, default=ROOT / 'png-goldens.json.gz')
    parser.add_argument('--actual', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        if args.sleep_loan:
            sleep_loan(tmp, args.build)
            return
        with tarfile.open(ROOT / 'corpus.tar.gz') as archive:
            archive.extractall(tmp, filter='data')
        inputs = {p.stem: p.read_bytes() for p in tmp.glob('*.png')}
        corpus_names = set(inputs)
        inputs.update({'mutation-' + k: v for k, v in cases().items()})
        inputs.update({'transition-' + k: v for k, v in transition_cases().items()})
        jobs = []
        for name, data in inputs.items():
            path = tmp / (name + '.png')
            path.write_bytes(data)
            # Bound the old converter inputs before scheduling BMP mutations.
            jobs.append((name, 'frame', [str(path), str(tmp / (name + '.pxc')), '6', '0']))
            if name == 'mutation-aspect-tall':
                jobs.extend((name, 'bmp' + str(mode), [str(path), str(mode)]) for mode in (4, 5))
            if (name in corpus_names or name.startswith(('mutation-format-', 'mutation-filter-', 'transition-'))
                    or bmp_chunk_case(name.removeprefix('mutation-'))):
                for mode in range(6):
                    jobs.append((name, 'bmp' + str(mode), [str(path), str(mode)]))
        def run(job):
            name, mode, argv = job
            binary = 'image_oracle' if mode == 'frame' else 'png_bmp_oracle'
            pixels = None
            try:
                result = subprocess.run([str(args.build.resolve() / binary), *argv], capture_output=True, timeout=2)
                out = {'exit': result.returncode, 'bytes': len(result.stdout),
                       'sha256': hashlib.sha256(result.stdout).hexdigest()}
                if result.returncode == 0:
                    out['success'] = result.stdout[60] if mode == 'frame' else result.stdout[0]
                    if mode == 'frame':
                        pixels = {k: v for k, v in unpack(result.stdout).items() if k != 'status'}
                if mode != 'frame' and not args.capture:
                    scratch = subprocess.run([str(args.build.resolve() / binary), *argv, 'scratch'],
                                             capture_output=True, timeout=2)
                    assert (scratch.returncode, scratch.stdout) == (result.returncode, result.stdout), (name, mode, 'scratch')
            except subprocess.TimeoutExpired:
                out = {'timeout': True}
            return name + '/' + mode, out, pixels
        actual, frames = {}, {}
        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
            for key, value, pixels in pool.map(run, jobs):
                actual[key] = value
                if pixels is not None:
                    frames[key] = pixels
        document = {'revision': 'da609bbfbb3f4a901823582fc0378aaf2ef3a55e', 'cases': actual,
                    'inputs': {k: hashlib.sha256(v).hexdigest() for k, v in inputs.items()}}
        packed = gzip.compress(json.dumps(document, sort_keys=True, separators=(',', ':')).encode(), mtime=0)
        if args.actual:
            args.actual.write_bytes(packed)
        if args.capture:
            args.output.write_bytes(packed)
        else:
            expected = json.loads(gzip.decompress(args.output.read_bytes()))
            assert expected['inputs'] == document['inputs'], 'input inventory changed'
            assert expected['cases'].keys() == actual.keys(), 'consumer inventory changed'
            exceptions = json.loads((ROOT / 'png-rejections.json').read_text())
            assert exceptions.keys() <= actual.keys(), 'unknown exception key'
            corrections = json.loads((ROOT / 'png-corrected-valid.json').read_text())
            assert corrections.keys() <= actual.keys(), 'unknown correction key'
            assert not corrections.keys() & exceptions.keys(), 'overlapping corrections'
            for key, corrected in corrections.items():
                ordinary = corrected['ordinary']
                assert actual[key].get('success') == actual[ordinary].get('success') == 1, key
                assert frames[key] == frames[ordinary] == corrected['pixels'], key
            approved_changes = exceptions | corrections
            bad = []
            for key, value in actual.items():
                before = expected['cases'][key]
                if key in approved_changes:
                    approved = approved_changes[key]
                    if approved['old'] != before or approved['expected'] != value or before == value:
                        bad.append(key)
                elif value != before:
                    bad.append(key)
            for k in bad[:20]:
                print(k, expected['cases'][k], actual[k])
            if bad:
                raise SystemExit(f'{len(bad)}/{len(actual)} PNG outcomes differ')
        print(f'{len(inputs)} PNG inputs, {len(actual)} consumer outcomes recorded/checked')
        print('timeouts:', sum('timeout' in v for v in actual.values()))


if __name__ == '__main__':
    main()
