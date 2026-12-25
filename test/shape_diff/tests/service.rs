//! The whole pipeline: text in, tokens out, compared with the C++ `ComplexShaper`.
//!
//! The C++ side has global state (language, caches, budget), so every test holds `Cxx::lock`.

mod random_font;
mod shaper_support;

use shape_diff::*;
use shaper_support::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    env,
    ffi::{CStr, CString},
    fs,
    ptr::NonNull,
    rc::Rc,
    slice,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, MutexGuard,
    },
};
use xp_shape::{
    cache::hash,
    host::{Event, FontFile, Host, Limits},
    scripts::{script_of, syllable_break_allowed},
    service::Shaping,
    text::Bytes,
};

#[repr(C)]
struct ServiceData {
    _opaque: [u8; 0],
}
extern "C" {
    fn service_new(bytes: *const u8, length: u32, key: u32, scale: u32) -> *mut ServiceData;
    fn service_free(service: *mut ServiceData);
    fn service_shape(service: *mut ServiceData, text: *const i8, length: &mut usize) -> *const u8;
    fn service_language(bcp47: *const i8);
    fn service_memo(begin: bool);
    fn service_budget(bytes: usize);
    fn service_flash(holds: bool);
    fn service_heap(free: u32, largest: u32);
    fn service_clock(millis: u32);
    fn service_counts(out: *mut u32);
    fn service_break_allowed(previous: u32, current: u32) -> bool;
    fn service_script(cp: u32) -> i32;
}

static LOCK: Mutex<()> = Mutex::new(());
/// C++ shapers alive in all tests. They share one glyph buffer, one run cache and their faces.
static SERVICES: AtomicUsize = AtomicUsize::new(0);

/// The global C++ state in its first condition. Declare it before every `CxxService`, so that it
/// is dropped after them: a shaper that is left gives its large buffer to the next test.
struct Cxx(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Cxx {
    fn lock() -> Self {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cxx = Self(guard);
        cxx.reset();
        cxx
    }
    fn reset(&self) {
        set_language(None, "");
        heap(usize::MAX, usize::MAX);
        clock(0);
        flash(true);
        unsafe { service_budget(LIMITS.budget) };
    }
}

impl Drop for Cxx {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let left = SERVICES.load(Ordering::SeqCst);
            assert_eq!(left, 0, "C++ shapers outlive the lock");
        }
    }
}

fn flash(holds: bool) {
    FLASH.set(holds);
    unsafe { service_flash(holds && Device::can_map(0, 0)) };
}
fn set_language(rust: Option<&mut Shaping<Device>>, bcp47: &str) {
    let text = CString::new(bcp47).unwrap();
    unsafe { service_language(text.as_ptr().cast()) };
    if let Some(rust) = rust {
        rust.set_language(text.as_bytes_with_nul());
    }
}
fn heap(free: usize, largest: usize) {
    HEAP.set((free, largest));
    let narrow = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    unsafe { service_heap(narrow(free), narrow(largest)) };
}
fn clock(millis: u32) {
    CLOCK.set(millis);
    unsafe { service_clock(millis) };
}

/// One C++ shaper on font bytes that outlive it.
struct CxxService(NonNull<ServiceData>);
impl CxxService {
    fn new(font: &[u8], key: u32, scale: u32) -> Self {
        let service = unsafe { service_new(font.as_ptr(), font.len() as u32, key, scale) };
        SERVICES.fetch_add(1, Ordering::SeqCst);
        Self(NonNull::new(service).unwrap())
    }
    fn shape(&self, text: &CStr) -> Option<Vec<u8>> {
        let mut length = 0;
        unsafe {
            let out = service_shape(self.0.as_ptr(), text.as_ptr().cast(), &mut length);
            (!out.is_null()).then(|| slice::from_raw_parts(out, length).to_vec())
        }
    }
}
impl Drop for CxxService {
    fn drop(&mut self) {
        unsafe { service_free(self.0.as_ptr()) };
        SERVICES.fetch_sub(1, Ordering::SeqCst);
    }
}

const LIMITS: Limits = if cfg!(feature = "internal-memory") {
    Limits::INTERNAL
} else {
    Limits::PSRAM
};

thread_local! {
    static CARD: RefCell<HashMap<CString, Rc<Vec<u8>>>> = RefCell::default();
    static HEAP: Cell<(usize, usize)> = const { Cell::new((usize::MAX, usize::MAX)) };
    static CLOCK: Cell<u32> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static FLASH: Cell<bool> = const { Cell::new(true) };
    static MAPPED: RefCell<Vec<&'static mut [u8]>> = const { RefCell::new(Vec::new()) };
    /// Blocks out, to find leaks.
    static BLOCKS: Cell<i32> = const { Cell::new(0) };
}

struct Memory<'a>(&'a [u8]);
impl FontFile for Memory<'_> {
    fn size(&self) -> u32 {
        self.0.len() as u32
    }
    fn read_at(&mut self, offset: u32, bytes: &mut [u8]) -> bool {
        let source = self.0.get(offset as usize..);
        match source.and_then(|source| source.get(..bytes.len())) {
            Some(source) => {
                bytes.copy_from_slice(source);
                true
            }
            None => false,
        }
    }
}

/// A board whose flash holds a copy of each shaping table, while `FLASH` is set.
struct Device;
unsafe impl Host for Device {
    const LIMITS: Limits = LIMITS;
    const FONT_FILES: bool = true;
    type File<'a> = Memory<'a>;

    fn allocate(bytes: usize) -> *mut u8 {
        BLOCKS.set(BLOCKS.get() + 1);
        unsafe { libc_malloc(bytes) }
    }
    unsafe fn free(block: *mut u8) {
        BLOCKS.set(BLOCKS.get() - 1);
        libc_free(block);
    }
    fn free_heap() -> usize {
        HEAP.get().0
    }
    fn largest_block() -> usize {
        HEAP.get().1
    }
    fn millis() -> u32 {
        CLOCK.get()
    }
    fn log(event: Event) {
        EVENTS.with_borrow_mut(|events| events.push(event));
    }
    fn with_file<T>(path: &CStr, read: impl FnOnce(&mut Memory<'_>) -> T) -> Option<T> {
        let file = CARD.with_borrow(|card| card.get(path).cloned())?;
        Some(read(&mut Memory(&file)))
    }
    fn can_map(_: u32, _: u32) -> bool {
        LIMITS.heap_source != usize::MAX && FLASH.get()
    }
    fn map(path: &CStr, offset: u32, _: u32, length: u32) -> *const u8 {
        let file = CARD.with_borrow(|card| card.get(path).cloned());
        let Some(file) = file.filter(|_| FLASH.get()) else {
            return std::ptr::null();
        };
        let table = &file[offset as usize..][..length as usize];
        // A copy, so that a use after `unmap` shows.
        let copy: &'static mut [u8] = Box::leak(table.into());
        MAPPED.with_borrow_mut(|mapped| {
            mapped.push(copy);
            assert!(mapped.len() <= LIMITS.faces, "too many tables mapped");
            mapped.last().unwrap().as_ptr()
        })
    }
    unsafe fn unmap(table: *const u8) {
        MAPPED.with_borrow_mut(|mapped| {
            let i = mapped.iter().position(|t| t.as_ptr() == table).unwrap();
            mapped.swap_remove(i).fill(0xEE);
        });
    }
}
extern "C" {
    #[link_name = "malloc"]
    fn libc_malloc(bytes: usize) -> *mut u8;
    #[link_name = "free"]
    fn libc_free(block: *mut u8);
}

/// A .cpfont file with one style, 0, that holds only its shaping table.
fn card_font(name: &str, layout: &[u8], scale: u32) -> CString {
    let mut file = vec![0; 64];
    file[..8].copy_from_slice(b"CPFONT\0\0");
    file[8] = 4;
    file[12] = 1;
    file[60..64].copy_from_slice(&64u32.to_le_bytes());
    file.extend(b"CPSH\x02\0\0\0");
    for value in [scale, layout.len() as u32, hash(layout)] {
        file.extend(value.to_le_bytes());
    }
    file.extend(layout);
    let path = CString::new(name).unwrap();
    CARD.with_borrow_mut(|card| card.insert(path.clone(), Rc::new(file)));
    path
}

/// Runs of the scripts, joined by what stands between words, and some damaged UTF-8.
fn sentence(rng: &Rng, words: &mut dyn Iterator<Item = Vec<u32>>, scripts: usize) -> Vec<u8> {
    let mut text = Vec::new();
    for _ in 0..scripts {
        let Some(word) = words.next() else { break };
        let word: String = word.iter().filter_map(|&cp| char::from_u32(cp)).collect();
        text.extend(word.as_bytes());
        match rng.below(16) {
            0 => text.extend("।".as_bytes()),
            1 => text.extend("\u{200D}".as_bytes()),
            2 => text.extend(b"abc, 12"),
            3 => text.extend("é\u{4E00}😀".as_bytes()),
            4 => text.extend(rng.pick(&[
                &b"\xE0\xA4"[..],
                b"\xE0",
                b"\xE0\xA4\x41",
                b"\xBF\xC2",
                b"\xF0\x9F",
                b"\xE0\x80\x80",
                b"\xF4\x90\x80\x80",
            ])),
            5 => {} // two words as one run
            _ => text.push(b' '),
        }
    }
    text
}

struct Pair<'a> {
    rust: Shaping<Device>,
    cxx: CxxService,
    /// The path of the card font, or the bytes of a TTF file.
    source: Result<CString, &'a [u8]>,
    scale: u32,
    out: Bytes,
}

impl<'a> Pair<'a> {
    fn card(font: &'a [u8], scale: u32) -> Self {
        Self {
            rust: Shaping::new(),
            cxx: CxxService::new(font, hash(font) | 1, scale),
            source: Ok(card_font("/font", font, scale)),
            scale,
            out: Bytes::new(),
        }
    }
    fn file(font: &'a [u8], scale: u32) -> Self {
        Self {
            rust: Shaping::new(),
            cxx: CxxService::new(font, 0, scale),
            source: Err(font),
            scale,
            out: Bytes::new(),
        }
    }
    fn rust(&mut self, text: &[u8]) -> Option<&[u8]> {
        let shaped = match &self.source {
            Ok(path) => self.rust.shape_card(path, 0, text, &mut self.out),
            Err(font) => {
                let mut file = Memory(font);
                self.rust
                    .shape_file(&mut file, self.scale, text, &mut self.out)
            }
        };
        shaped.then_some(&self.out)
    }
    /// Whether the text was shaped, the same by both.
    #[track_caller]
    fn compare(&mut self, text: &[u8], what: &str) -> bool {
        let terminated = CString::new(text).unwrap();
        let cxx = self.cxx.shape(&terminated);
        let rust = self.rust(text);
        assert!(
            rust == cxx.as_deref(),
            "{what}: {:?}\nRust {rust:02X?}\nC++  {cxx:02X?}",
            String::from_utf8_lossy(text)
        );
        rust.is_some()
    }
}

impl Drop for Pair<'_> {
    fn drop(&mut self) {
        self.rust.release();
        if !std::thread::panicking() {
            assert_eq!(self.rust.stats().current, 0, "a table stayed in memory");
            assert!(MAPPED.with_borrow(Vec::is_empty), "a table stayed mapped");
        }
    }
}

const LANGUAGES: [&str; 6] = ["", "hi", "mr-IN", "ne", "bn", "sa"];

/// Compares a font on `count` sentences of the scripts it covers. Returns how many were shaped.
fn compare_font(cxx: &Cxx, font: &Font, card: bool, count: usize, seed: u64) -> usize {
    cxx.reset();
    let rng = Rng::new(seed);
    let scale = rng.pick(&[2133, 1067, 640, 3200, 64 * 37 + 5]);
    let mut pair = if card {
        Pair::card(&font.bytes, scale)
    } else {
        Pair::file(&font.bytes, scale)
    };
    let covered: Vec<Letters> = match Faces::new(&font.bytes) {
        Some(faces) => SCRIPTS
            .into_iter()
            .filter(|&s| {
                faces
                    .rust
                    .nominal_glyph(xp_shape::scripts::probe(s))
                    .is_some()
            })
            .map(Letters::new)
            .collect(),
        None => Vec::new(),
    };
    let letters = if covered.is_empty() {
        letters()
    } else {
        covered
    };
    let mut syllables: Vec<Vec<u32>> = letters.iter().flat_map(Letters::syllables).collect();
    for i in (1..syllables.len()).rev() {
        syllables.swap(i, rng.below(i + 1));
    }
    let mut words = syllables.into_iter().cycle();
    let mut shaped = 0;
    for i in 0..count {
        if i % 400 == 0 {
            set_language(Some(&mut pair.rust), rng.pick(&LANGUAGES));
        }
        let text = if rng.one_in(4) {
            let mut random = std::iter::repeat_with(|| {
                let letters = &letters[rng.below(letters.len())];
                letters.random(&rng)
            });
            sentence(&rng, &mut random, 1 + rng.below(3))
        } else {
            sentence(&rng, &mut words, 1 + rng.below(6))
        };
        shaped += usize::from(pair.compare(&text, &font.name));
    }
    shaped
}

#[test]
fn card_fonts_match() {
    let cxx = Cxx::lock();
    for (i, font) in layout_fonts().iter().enumerate() {
        let shaped = compare_font(&cxx, font, true, 20_000 * rounds(), 1 + i as u64);
        assert!(shaped > 10_000, "{}: {shaped}", font.name);
    }
}

/// TTF and OTF files, planned from their own tables. Each text loads its tables again.
#[test]
fn font_files_match() {
    let cxx = Cxx::lock();
    let mut shaped = 0;
    for (i, font) in all_fonts().iter().enumerate() {
        shaped += compare_font(&cxx, font, false, 1_000 * rounds(), 100 + i as u64);
    }
    assert!(shaped > 3_000, "{shaped}");
}

/// Fonts with random lookups that nest up to and past the limit, and damaged ones.
#[test]
fn random_and_damaged_fonts_match() {
    let cxx = Cxx::lock();
    let count = env::var("XP_SHAPE_RANDOM_FONTS").map_or(600, |n| n.parse().unwrap());
    let mut made = 0;
    let mut shaped = 0;
    let layouts = layout_fonts();
    EVENTS.take();
    for seed in 0..count as u64 {
        let mut rng = Rng::new(5_000 + seed);
        let bytes = if seed % 4 == 3 {
            let mut bytes = layouts[rng.below(layouts.len())].bytes.clone();
            damage(
                &mut bytes,
                &rng,
                &[b"cmap", b"GDEF", b"GSUB", b"GPOS", b"hmtx", b"CPpl"],
            );
            bytes
        } else if let Some(bytes) = random_font::random_font(&mut rng, seed % 2 == 1) {
            bytes
        } else {
            continue;
        };
        made += 1;
        let font = Font {
            name: format!("font {seed}"),
            bytes,
        };
        let card = seed % 4 == 3 && seed % 8 == 3;
        shaped += compare_font(&cxx, &font, card, 60 * rounds(), seed);
    }
    let deep = EVENTS
        .take()
        .iter()
        .filter(|e| **e == Event::TooDeep)
        .count();
    assert!(made > count / 2 && shaped > 10 * made, "{made} {shaped}");
    assert!(deep > 0, "no font nested past the limit");
}

/// A file with one text per line for each script, from test/ot_shaper/generate_corpus.py.
#[test]
fn corpus_matches() {
    let Some(folder) = env::var_os("XP_SHAPE_TEXTS") else {
        return;
    };
    let cxx = Cxx::lock();
    let mut lines = 0;
    for font in all_fonts() {
        // One card font or a font file each; both load the tables once here.
        cxx.reset();
        let card = font.name.ends_with(".layout");
        let mut pair = if card {
            Pair::card(&font.bytes, 2133)
        } else {
            Pair::file(&font.bytes, 2133)
        };
        for entry in fs::read_dir(&folder).unwrap() {
            let text = fs::read(entry.unwrap().path()).unwrap();
            // Many lines as one text: a font file loads for each text.
            let step = if card { 1 } else { 200 };
            let all: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
            for some in all.chunks(step) {
                pair.compare(&some.join(&b'\n'), &font.name);
                lines += some.len();
            }
        }
    }
    eprintln!("{lines} lines");
}

/// Three fonts in turn, where two or eight faces fit, and repeated texts from the cache.
#[test]
fn fonts_in_turn_match() {
    let _cxx = Cxx::lock();
    let fonts = layout_fonts();
    let mut rust = Shaping::<Device>::new();
    let mut out = Bytes::new();
    let mut sources = Vec::new();
    for (i, font) in fonts.iter().enumerate() {
        for scale in [1000, 2133, 2500] {
            let path = card_font(&format!("/{i}-{scale}"), &font.bytes, scale);
            let service = CxxService::new(&font.bytes, hash(&font.bytes) | 1, scale);
            sources.push((path, service));
        }
    }
    let rng = Rng::new(77);
    let words: Vec<Vec<u32>> = letters()
        .iter()
        .flat_map(|l| {
            let all = l.syllables();
            (0..12)
                .map(|_| all[rng.below(all.len())].clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut shaped = 0;
    for round in 0..30_000 {
        if round % 3_000 == 0 {
            set_language(Some(&mut rust), rng.pick(&LANGUAGES));
        }
        let mut picked = std::iter::repeat_with(|| words[rng.below(words.len())].clone());
        let text = sentence(&rng, &mut picked, 1 + rng.below(4));
        let (path, service) = &sources[rng.below(sources.len())];
        let expected = service.shape(&CString::new(&text[..]).unwrap());
        let found = rust.shape_card(path, 0, &text, &mut out);
        assert_eq!(found.then_some(&out[..]), expected.as_deref(), "{path:?}");
        shaped += usize::from(found);
    }
    assert!(shaped > 5_000, "{shaped}");
    let reused = rust.stats().reused_runs;
    assert!(reused > 100, "{reused}");
    drop(rust);
    assert_eq!(BLOCKS.get(), 0, "a block was not freed");
    assert!(MAPPED.with_borrow(Vec::is_empty), "a table stayed mapped");
}

/// A run longer than the glyph buffer, when the heap refuses a larger one: both shape it in the
/// same pieces, or not at all.
#[test]
fn pieces_match_on_a_tight_heap() {
    if LIMITS.reserve == 0 {
        return; // boards with PSRAM never refuse the buffer
    }
    let _cxx = Cxx::lock();
    let mut pieces = 0;
    for (i, font) in layout_fonts().iter().take(4).enumerate() {
        let rng = Rng::new(900 + i as u64);
        let faces = Faces::new(&font.bytes).unwrap();
        let script = SCRIPTS
            .into_iter()
            .find(|&s| {
                faces
                    .rust
                    .nominal_glyph(xp_shape::scripts::probe(s))
                    .is_some()
            })
            .unwrap();
        let letters = Letters::new(script);
        let syllables = letters.syllables();
        for _ in 0..1_500 {
            heap(usize::MAX, usize::MAX);
            let mut pair = Pair::card(&font.bytes, 2133);
            pair.rust.begin_scope(); // keep the buffer, as the C++ shaper does
            let word = |n: usize| -> String {
                let all = (0..n).flat_map(|_| syllables[rng.below(syllables.len())].clone());
                all.filter_map(char::from_u32).collect()
            };
            // The first word sizes the buffer; then nothing larger is allowed.
            pair.compare(word(1 + rng.below(4)).as_bytes(), &font.name);
            heap(0, 0);
            let before = pair.rust.stats();
            let long = word(3 + rng.below(12));
            let shaped = pair.compare(long.as_bytes(), &font.name);
            let whole = pair.compare(long.as_bytes(), &font.name);
            assert_eq!(shaped, whole);
            // What was shaped in pieces is not in the cache.
            if shaped && pair.rust.stats().shaped_runs == before.shaped_runs + 2 {
                pieces += 1;
            }
            heap(usize::MAX, usize::MAX);
            pair.rust.end_scope();
        }
    }
    assert!(pieces > 500, "{pieces}");
}

/// Within a memo every run is shaped once, and a text that failed fails again.
#[test]
fn the_memo_matches() {
    let _cxx = Cxx::lock();
    let fonts = layout_fonts();
    let font = fonts.iter().find(|f| f.name.contains("Sinhala")).unwrap();
    let mut pair = Pair::card(&font.bytes, 2133);
    let words = ["ශ්‍රී", "ලංකාව", "ක්‍රියා", "පොත"];
    pair.rust.begin_scope(); // keeps the shaper whose text failed
    pair.rust.begin_memo();
    unsafe { service_memo(true) };
    // Too small for the table and its face: refused, and refused again when there is memory.
    flash(false);
    let budget = font.bytes.len() + 100;
    unsafe { service_budget(budget) };
    pair.rust.set_budget(budget);
    assert!(!pair.compare(words[0].as_bytes(), "refused"));
    unsafe { service_budget(LIMITS.budget) };
    pair.rust.set_budget(LIMITS.budget);
    flash(true);
    clock(5_000);
    assert!(!pair.compare(words[0].as_bytes(), "still refused"));
    let counts = |pair: &Pair| {
        let mut cxx = [0; 2];
        unsafe { service_counts(cxx.as_mut_ptr()) };
        let rust = pair.rust.stats();
        ([rust.shaped_runs, rust.reused_runs], cxx)
    };
    let (rust, cxx) = counts(&pair);
    for _ in 0..3 {
        for word in &words[1..] {
            assert!(pair.compare(word.as_bytes(), "in the memo"));
        }
    }
    let (rust_after, cxx_after) = counts(&pair);
    assert_eq!(rust_after, [rust[0] + 3, rust[1] + 6]);
    assert_eq!(cxx_after, [cxx[0] + 3, cxx[1] + 6]);
    pair.rust.end_memo();
    pair.rust.end_scope();
    unsafe { service_memo(false) };
    assert!(pair.compare(words[0].as_bytes(), "after the memo"));
}

#[test]
fn scripts_and_breaks_match() {
    let cps: Vec<u32> = (0x08F0..0x0E10)
        .chain([
            0x20, 0x200B, 0x200C, 0x200D, 0x200E, 0x25CB, 0x25CC, 0x25CD, 0,
        ])
        .collect();
    for &a in &cps {
        let expected = unsafe { service_script(a) };
        assert_eq!(script_of(a).map_or(-1, |s| s as i32), expected, "{a:04X}");
        for &b in &cps {
            let expected = unsafe { service_break_allowed(a, b) };
            assert_eq!(syllable_break_allowed(a, b), expected, "{a:04X} {b:04X}");
        }
    }
}

/// The character map that never ends the C++ search (README): the text comes back unshaped.
#[test]
fn a_font_with_two_to_the_31_groups_returns() {
    let fonts = layout_fonts();
    let mut cmap = words(&[0, 1, 3, 10, 0, 12, 12, 0]);
    for value in [16u32, 0, 1 << 31] {
        cmap.extend(value.to_be_bytes());
    }
    let font = with_table(&fonts[1].bytes, b"cmap", &cmap);
    let path = card_font("/endless", &font, 2133);
    let mut rust = Shaping::<Device>::new();
    let mut out = Bytes::new();
    assert!(!rust.shape_card(&path, 0, "প্রকাশ".as_bytes(), &mut out));
    assert!(!rust.shape_file(&mut Memory(&font), 2133, "প্রকাশ".as_bytes(), &mut out));
}
