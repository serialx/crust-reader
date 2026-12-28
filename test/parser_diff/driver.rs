// SAFETY(unsafe_code): This host driver lends its file and buffers only for synchronous parser callbacks.
//! One line per input. Encode payloads in full and use logical allocation IDs,
//! never process addresses. This binary only lives in the archived host crate.
//! "consumed" counts successful reads (including rereads after seeks), bytes
//! accepted by feed/step or the prefix reported by page inspection. A refused
//! page inspection commits no prefix. Cache actions have no byte source.
#[cfg(any(parser = "inflate", parser = "zip"))]
use std::mem::MaybeUninit;
#[cfg(any(
    parser = "zip",
    parser = "txt",
    parser = "sdfont",
    parser = "opf",
    parser = "nav"
))]
use std::ptr;
#[cfg(any(parser = "zip", parser = "txt", parser = "opf", parser = "nav"))]
use std::slice;
use std::{
    ffi::c_void,
    io::{self, BufRead, Write},
};

#[cfg(parser = "txt")]
use xp_core::book_io::txt;
#[cfg(parser = "css")]
use xp_core::css;
#[cfg(any(parser = "opf", parser = "nav"))]
use xp_core::epub;
#[cfg(parser = "opf")]
use xp_core::epub::opf;
#[cfg(parser = "gif")]
use xp_core::gif;
#[cfg(any(parser = "inflate", parser = "zip"))]
use xp_core::inflate::InflateState;
#[cfg(parser = "inflate")]
use xp_core::inflate::SmallInflateState;
#[cfg(parser = "json")]
use xp_core::json::reader as json;
#[cfg(parser = "png")]
use xp_core::png;
#[cfg(parser = "sdfont")]
use xp_core::sdfont::{self, parser as font};
#[cfg(parser = "xml")]
use xp_core::xml;
#[cfg(parser = "zip")]
use xp_core::{
    book::{residual::Span, residual_abi::*},
    book_io::{zip_index as index, zip_read as entry},
    zip::{Details, Entry},
};
#[cfg(parser = "page")]
use xp_core::{page, section::Diagnostic};

type Context = *mut c_void;
#[cfg(any(parser = "page", parser = "zip", parser = "sdfont", parser = "png"))]
const LIMIT: usize = 1 << 20;

// Same platform allocator contract as the xp-core host tests.
extern "C" {
    fn malloc(n: usize) -> Context;
    fn realloc(p: Context, n: usize) -> Context;
    fn free(p: Context);
}
#[no_mangle]
unsafe extern "C" fn xp_assets_platform_alloc(n: usize, _: u32) -> *mut u8 {
    malloc(n).cast()
}
#[no_mangle]
unsafe extern "C" fn xp_assets_platform_realloc(p: *mut u8, n: usize, _: u32) -> *mut u8 {
    realloc(p.cast(), n).cast()
}
#[no_mangle]
unsafe extern "C" fn xp_assets_platform_free(p: *mut u8) {
    free(p.cast())
}

fn hex(bytes: &[u8]) -> String {
    const D: &[u8] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

#[derive(Default)]
struct File {
    data: Vec<u8>,
    mode: String,
    #[cfg(any(parser = "txt", parser = "zip", parser = "sdfont"))]
    pos: usize,
    consumed: usize,
    #[cfg(parser = "zip")]
    details: Option<Details>,
    // Each block is owned until release or the end of the directory read.
    #[cfg(parser = "zip")]
    blocks: Vec<Option<Vec<u8>>>,
    #[cfg(parser = "zip")]
    compressed: Vec<u8>,
    #[cfg(any(parser = "txt", parser = "zip"))]
    extracting: bool,
}

impl File {
    #[cfg(any(parser = "txt", parser = "zip"))]
    fn context(&mut self) -> Context {
        ptr::from_mut(self).cast()
    }
    #[cfg(any(
        parser = "txt",
        parser = "zip",
        parser = "png",
        parser = "gif",
        parser = "sdfont"
    ))]
    fn read_at(&mut self, offset: usize, out: &mut [u8]) -> usize {
        let src = self.data.get(offset..).unwrap_or_default();
        let n = src.len().min(out.len());
        out[..n].copy_from_slice(&src[..n]);
        self.consumed += n;
        print!(" read({offset},{})={n},{}", out.len(), hex(&out[..n]));
        n
    }
}

// All raw callbacks below are synchronous. The driver lends a File for the
// duration of each call, and no borrow of it spans a nested callback.
#[cfg(any(parser = "txt", parser = "zip"))]
unsafe fn file<'a>(c: Context) -> &'a mut File {
    &mut *c.cast::<File>()
}

#[cfg(any(parser = "txt", parser = "zip"))]
unsafe extern "C" fn read(c: Context, p: *mut u8, n: usize) -> i32 {
    let f = file(c);
    if f.mode == "read-error" || (f.extracting && f.mode == "entry-error") {
        print!(" read({},{n})=-1", f.pos);
        return -1;
    }
    let count = if f.mode == "bytewise" {
        print!(" requested={n}");
        n.min(1)
    } else {
        n
    };
    let got = f.read_at(f.pos, slice::from_raw_parts_mut(p, count));
    f.pos += got;
    got as i32
}
#[cfg(any(parser = "txt", parser = "zip"))]
unsafe extern "C" fn write(c: Context, p: *const u8, n: usize) -> usize {
    let count = if file(c).mode == "short-write" {
        n.saturating_sub(1)
    } else {
        n
    };
    print!(" write({n},{})={count}", hex(slice::from_raw_parts(p, n)));
    count
}

#[cfg(parser = "txt")]
unsafe extern "C" fn cache(c: Context, action: u32) -> bool {
    let mut args = file(c).mode.split(':').skip(1);
    let exists = args.next().unwrap() == "1";
    let refuse: u32 = args.next().unwrap().parse().unwrap();
    let ok = if action == 0 {
        exists
    } else {
        action != refuse
    };
    print!(" cache({action})={ok}");
    ok
}
#[cfg(parser = "txt")]
unsafe extern "C" fn validate(c: Context, op: u32, a: i32, b: i32) -> bool {
    let ok = !matches!(
        (op, file(c).mode.as_str()),
        (0, "absent") | (1, "no-html") | (3, "no-raw")
    );
    print!(" validate({op},{a},{b})={ok}");
    ok
}
#[cfg(any(parser = "txt", parser = "zip"))]
unsafe extern "C" fn size(c: Context) -> usize {
    let n = file(c).data.len();
    print!(" size={n}");
    n
}
#[cfg(parser = "txt")]
unsafe extern "C" fn txt_log(_: Context, op: u32, n: usize) {
    print!(" diag({op},{n})");
}

#[cfg(parser = "txt")]
fn text(f: &mut File) {
    let tag = b"<!-- TXT_CACHE_VERSION: 2 -->";
    if f.mode.starts_with("cache:") {
        let result = unsafe { txt::build_cache(f.context(), cache) };
        print!(" result={result}");
    } else if matches!(
        f.mode.as_str(),
        "stream" | "read-error" | "short-write" | "bytewise"
    ) {
        let result = unsafe {
            txt::stream(
                b"book",
                tag,
                &mut [0; txt::BUFFER_SIZE],
                &mut [0; txt::BUFFER_SIZE],
                f.context(),
                read,
                write,
            )
        };
        print!(" result={result}");
    } else {
        let cached = f.data.len() + usize::from(f.mode == "size-changed");
        let services = txt::FileServices {
            context: f.context(),
            control: Some(validate),
            read: Some(read),
            write: None,
            size: Some(size),
            diagnostic: Some(txt_log),
        };
        let result = unsafe { txt::validate(&services, cached, tag) };
        print!(" result={result}");
    }
}

#[cfg(parser = "zip")]
unsafe extern "C" fn open(_: Context) -> bool {
    print!(" open=true");
    true
}
#[cfg(parser = "zip")]
unsafe extern "C" fn allocate(c: Context, n: usize) -> *mut u8 {
    let f = file(c);
    if f.mode == "deny"
        || n > LIMIT
        || (f.extracting && f.mode == "deny-first" && f.blocks.iter().skip(1).all(Option::is_none))
        || (f.extracting && f.mode == "deny-second" && f.blocks.iter().skip(1).any(Option::is_some))
    {
        print!(" alloc({n})=null");
        return ptr::null_mut();
    }
    let mut block = vec![0; n.max(1)];
    let p = block.as_mut_ptr();
    print!(" alloc({n})={}", f.blocks.len());
    f.blocks.push(Some(block));
    p
}
#[cfg(parser = "zip")]
unsafe extern "C" fn release(c: Context, p: *mut u8) {
    let blocks = &mut file(c).blocks;
    let id = blocks
        .iter()
        .position(|b| b.as_ref().is_some_and(|v| v.as_ptr() == p))
        .unwrap();
    print!(" release({id})");
    blocks[id] = None;
}
#[cfg(parser = "zip")]
unsafe extern "C" fn read_at(c: Context, at: u32, p: *mut u8, n: usize) -> bool {
    file(c).read_at(at as usize, slice::from_raw_parts_mut(p, n)) == n
}
#[cfg(parser = "zip")]
unsafe extern "C" fn save(c: Context, d: *const Details) {
    print!(" save({:?})", *d);
    file(c).details = Some(*d);
}
#[cfg(parser = "zip")]
unsafe extern "C" fn detail_log(_: Context, op: u32) {
    print!(" detail({op})");
}
#[cfg(parser = "zip")]
unsafe extern "C" fn control(c: Context, op: u32, arg: u32) -> usize {
    let v = match op {
        XP_BOOK_ZIP_INDEX_OPEN | XP_BOOK_ZIP_INDEX_DETAILS => 1,
        XP_BOOK_ZIP_INDEX_CENTRAL => file(c).details.unwrap().central_offset as usize,
        _ => 0,
    };
    print!(" control({op},{arg})={v}");
    v
}
#[cfg(parser = "zip")]
unsafe extern "C" fn seek(c: Context, offset: usize) -> bool {
    let f = file(c);
    let ok = offset <= f.data.len();
    if ok {
        f.pos = offset;
    }
    print!(" seek({offset})={ok}");
    ok
}
#[cfg(parser = "zip")]
unsafe extern "C" fn visit(_: Context, op: u32, item: *mut Entry, name: Span) -> bool {
    print!(
        " visit({op},{:?},{})=true",
        item.as_ref(),
        hex(name.bytes())
    );
    true
}
#[cfg(parser = "zip")]
unsafe extern "C" fn index_log(_: Context, event: u32, a: u32, b: i32) {
    print!(" index({event},{a},{b})");
}
#[cfg(parser = "zip")]
unsafe extern "C" fn entry_log(_: Context, event: u32, a: u32, b: u32, x: u32, y: u32) {
    print!(" entry({event},{a},{b},{x},{y})");
}

#[cfg(parser = "zip")]
unsafe extern "C" fn init(c: Context, stream: bool, fill: entry::FillFn, ctx: Context) -> bool {
    if file(c).mode == "init-error" {
        print!(" init({stream})=false");
        return false;
    }
    print!(" init({stream})=true");
    let mut input = Vec::new();
    loop {
        let mut p = ptr::null();
        let n = fill(ctx, &mut p);
        print!(" fill={n}");
        if n == 0 {
            break;
        }
        input.extend_from_slice(slice::from_raw_parts(p, n));
    }
    file(c).compressed = input;
    true
}

#[cfg(parser = "zip")]
unsafe extern "C" fn inflate(c: Context, p: *mut u8, n: usize, produced: *mut usize) -> i32 {
    // Both retained members fit in one output chunk. Refuse larger outputs.
    let mut state = MaybeUninit::<InflateState>::uninit();
    InflateState::init_in_place(state.as_mut_ptr(), false);
    let (status, used, written) = state.assume_init_mut().step(
        &file(c).compressed,
        false,
        slice::from_raw_parts_mut(p, n),
        0,
        false,
    );
    *produced = written;
    print!(" inflate({n})={status},{used},{written}");
    if status == 1 {
        1
    } else {
        2
    }
}
#[cfg(parser = "zip")]
unsafe extern "C" fn exact(c: Context, p: *mut u8, n: usize) -> bool {
    let mut count = 0;
    let ok = inflate(c, p, n, &mut count) == 1 && count == n;
    print!(" exact({n})={ok}");
    ok
}

#[cfg(parser = "zip")]
fn archive(f: &mut File) {
    let (target, mode) = f.mode.split_once(':').unwrap_or((&f.mode, ""));
    let target = target.as_bytes().to_vec();
    f.mode = mode.to_owned();
    let c = f.context();
    let d = index::DetailServices {
        ctx: c,
        open,
        size,
        allocate,
        read: read_at,
        save,
        diagnostic: Some(detail_log),
    };
    let details = unsafe { index::details(&d, false) };
    print!(" details={details}");
    if !details {
        return;
    }
    let mut name = [0; 256];
    let idx = index::Services {
        ctx: c,
        control,
        seek,
        read,
        cache: visit,
        name: name.as_mut_ptr(),
        diagnostic: Some(index_log),
    };
    let directory = unsafe { index::enumerate(&idx, false) };
    print!(" directory={directory}");
    let prepared = unsafe { entry::prepare(&idx, Span::new(&target), Span::new(&[])) };
    print!(" prepare={prepared:?}");
    let Some(e) = prepared else { return };
    let io = entry::Services {
        context: c,
        read,
        allocate,
        release,
        init,
        exact,
        inflate,
        write,
        diagnostic: Some(entry_log),
    };
    let start = unsafe {
        let state = file(c);
        state.extracting = true;
        state.pos
    };
    let result = unsafe {
        entry::stream(
            &io,
            e.method,
            e.compressed_size,
            e.uncompressed_size,
            1024,
            false,
        )
    };
    print!(" stream={result}");
    unsafe {
        file(c).pos = start;
    }
    let mut count = 0;
    let p = unsafe {
        entry::memory(
            &io,
            e.method,
            e.compressed_size,
            e.uncompressed_size,
            true,
            &mut count,
        )
    };
    if p.is_null() {
        print!(" memory=null,{count}");
    } else {
        // Only the returned initialized bytes and requested trailing NUL are live.
        unsafe {
            print!(
                " memory={count},{}",
                hex(slice::from_raw_parts(p, count + 1))
            );
            release(c, p);
        }
    }
    assert!(f.blocks.iter().skip(1).all(Option::is_none));
}

#[cfg(parser = "page")]
fn packed(f: &mut File) {
    let mut diagnostic = Diagnostic::default();
    let result = page::inspect_detailed(&f.data, &mut diagnostic);
    print!(" inspect={result:?},{diagnostic:?}");
    let len = result.map_or(0, |v| v.arena_size);
    assert!(len <= LIMIT);
    let mut buf = vec![0; len.saturating_sub(usize::from(f.mode == "short"))];
    diagnostic = Diagnostic::default();
    let decoded = page::decode_detailed(&f.data, 7, &mut buf, &mut diagnostic);
    print!(" decode={decoded:?},{diagnostic:?}");
    if let Ok(info) = result {
        f.consumed = info.consumed;
        assert!(f.consumed <= f.data.len());
    }
    if decoded.is_err() {
        return;
    }
    print!(" arena={}", hex(&buf));
    let page = match page::Page::open(&buf) {
        Ok(p) => p,
        Err(e) => {
            print!(" open={e:?}");
            return;
        }
    };
    print!(
        " open={:?} bounds={:?} size={:?}",
        page.info(),
        page.image_bounds(),
        page.encoded_size()
    );
    for i in 0..page.element_count() {
        print!(" position({i})={:?}", page.position(i));
        match page.element(i) {
            Ok(e) => {
                print!(" tag={:?} record={:?}", e.tag(), e.record());
                match e.line() {
                    Ok(line) => {
                        for j in 0..line.count {
                            print!(" word({j})={:?},{:?}", line.word(j, 3), line.ruby(j));
                        }
                    }
                    Err(err) => print!(" line={err:?}"),
                }
            }
            Err(e) => print!(" element={e:?}"),
        }
    }
}

#[cfg(any(parser = "opf", parser = "nav"))]
unsafe extern "C" fn diagnostic(
    _: Context,
    event: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    p: *const u8,
    n: u32,
    q: *const u8,
    m: u32,
) {
    // next_diagnostic supplies the two borrowed spans for this call only.
    print!(
        " diag({event},{a},{b},{c},{d},{},{})",
        hex(slice::from_raw_parts(p, n as usize)),
        hex(slice::from_raw_parts(q, m as usize))
    );
}
#[cfg(any(parser = "opf", parser = "nav"))]
const DIAGNOSTICS: epub::diagnostic::Diagnostics = epub::diagnostic::Diagnostics {
    context: ptr::null_mut(),
    diagnostic: Some(diagnostic),
};

// Drain all events before each feed. The last chunk may be empty.
#[cfg(any(parser = "xml", parser = "opf", parser = "nav"))]
fn feed(f: &mut File, mut drain: impl FnMut(&[u8], bool) -> (usize, bool)) {
    for _ in 0..=f.data.len() + 1 {
        let end = (f.consumed + 31).min(f.data.len());
        let part = &f.data[f.consumed..end];
        let final_chunk = end == f.data.len();
        print!(" feed({},{},{final_chunk})", f.consumed, part.len());
        let (used, done) = drain(part, final_chunk);
        assert!(used <= part.len());
        print!(" used={used}");
        f.consumed += used;
        if done {
            return;
        }
    }
    panic!("parser stopped making progress");
}

#[cfg(parser = "xml")]
fn xml_file(f: &mut File) {
    let mut p = xml::Parser::new();
    feed(f, |bytes, last| {
        let n = p.feed(bytes, last);
        loop {
            let e = p.next();
            print!(
                " event({:?},{},{},{},{},{:?})",
                e.kind,
                e.byte,
                e.line,
                e.error,
                hex(e.data),
                e.fields
            );
            match e.kind {
                xml::Kind::NeedInput => return (n, false),
                xml::Kind::Done | xml::Kind::Error | xml::Kind::Stopped => return (n, true),
                _ => {}
            }
        }
    });
}
#[cfg(parser = "opf")]
fn package(f: &mut File) {
    let mut p = opf::Parser::new(false, false);
    print!(" base={:?}", p.set_base(b"OEBPS/"));
    feed(f, |bytes, last| {
        let n = p.feed(bytes, last);
        loop {
            let r = p.next_diagnostic(&DIAGNOSTICS);
            print!(
                " opf({},{},{},{},{},{:?})",
                r.id,
                r.error,
                r.line,
                hex(r.value),
                hex(r.href),
                r.index.map(f32::to_bits)
            );
            match r.id {
                opf::NEED_INPUT => return (n, false),
                opf::DONE | opf::ERROR => return (n, true),
                _ => {}
            }
        }
    });
}
#[cfg(parser = "nav")]
fn navigation(f: &mut File) {
    let kind = match f.mode.as_str() {
        "container" => epub::ParserKind::Container,
        "ncx" => epub::ParserKind::Ncx,
        "nav" => epub::ParserKind::Nav,
        _ => unreachable!(),
    };
    let mut p = epub::Parser::new(kind);
    print!(" base={:?}", p.set_base(b"OEBPS/"));
    feed(f, |bytes, last| {
        let n = p.feed(bytes, last);
        loop {
            let r = p.next_diagnostic(&DIAGNOSTICS);
            print!(
                " nav({},{},{},{},{},{},{})",
                r.kind as u32,
                r.error,
                r.line,
                r.level,
                hex(r.value),
                hex(r.href),
                hex(r.anchor)
            );
            match r.kind {
                epub::RecordKind::NeedInput => return (n, false),
                epub::RecordKind::Done | epub::RecordKind::Error => return (n, true),
                _ => {}
            }
        }
    });
}

#[cfg(parser = "css")]
fn stylesheet(f: &mut File) {
    let mut store = css::Store::default();
    let mut parser = css::Stream::default();
    let status = parser.prepare();
    print!(" prepare={status:?}");
    if status.is_err() {
        return;
    }
    let report = |ev: css::Diagnostic, a, b| print!(" diag({},{a},{b})", ev as u32);
    let log = css::Diagnostics(Some(&report));
    for part in f.data.chunks(97) {
        parser.feed_with_diagnostics(&mut store, part, &log);
        f.consumed += part.len();
    }
    let status = parser.finish_with_diagnostics(&mut store, &log);
    let mut order = vec![0; store.rule_count()];
    let result = store.cache_order(&mut order);
    print!(" finish={status:?} order={result:?},{order:?}");
    if result.is_err() {
        return;
    }
    let mut buf = vec![0; 70000];
    for i in order {
        let record = store.cache_record(i, &mut buf);
        print!(" record({i})={record:?}");
        if let Ok(n) = record {
            print!(",{}", hex(&buf[..n]));
        }
    }
}

#[cfg(parser = "inflate")]
fn compressed(f: &mut File) {
    let mut fast = MaybeUninit::<InflateState>::uninit();
    let mut small = MaybeUninit::<SmallInflateState>::uninit();
    let wrapped = f.mode == "zlib";
    // Both aligned states are initialized once, with disjoint output histories.
    let (fast, small) = unsafe {
        InflateState::init_in_place(fast.as_mut_ptr(), wrapped);
        SmallInflateState::init_in_place(small.as_mut_ptr(), wrapped);
        (fast.assume_init_mut(), small.assume_init_mut())
    };
    let mut a = vec![0; 128 * 1024];
    let mut b = vec![0; 128 * 1024];
    let first = fast.step(&f.data, false, &mut a, 0, false);
    let second = small.step(&f.data, false, &mut b, 0, false);
    assert!(first.1 <= f.data.len() && second.1 <= f.data.len());
    f.consumed = first.1;
    print!(" fast={first:?},{} small={second:?}", hex(&a[..first.2]));
    if a[..first.2] == b[..second.2] {
        print!(",same");
    } else {
        print!(",{}", hex(&b[..second.2]));
    }
}

#[cfg(parser = "png")]
impl png::Source for File {
    fn len(&self) -> u32 {
        print!(" len={}", self.data.len());
        self.data.len() as u32
    }
    fn read(&mut self, o: u32, b: &mut [u8]) -> usize {
        self.read_at(o as usize, b)
    }
    fn progress(&mut self) {
        print!(" progress");
    }
    fn diagnostic(&mut self, e: png::Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        print!(" diag({},{a},{b},{c},{d})", e as u32);
    }
}

#[cfg(parser = "png")]
fn png_image(f: &mut File) {
    for mode in [png::Mode::Frame, png::Mode::Bmp] {
        let info = png::info(f, mode);
        print!(" {mode:?}={info:?}");
        let Some(info) = info else { continue };
        if u64::from(info.width) * u64::from(info.height) > LIMIT as u64 {
            print!(" cap");
            continue;
        }
        let Some(mut decoder) = png::Decoder::new(info, mode, f) else {
            print!(" no-decoder");
            continue;
        };
        let ok = decoder.decode(f, |r, y| {
            print!(
                " row({y},{},{},{},{},{},{},{},{},{},{},{})",
                r.x,
                r.y,
                r.width,
                r.height,
                r.stride,
                hex(r.pixels),
                hex(r.palette),
                r.pixel_type,
                r.depth,
                r.has_alpha,
                r.transparent
            );
            true
        });
        print!(" decode={ok}");
    }
}
#[cfg(parser = "gif")]
impl gif::Read for File {
    fn read(&mut self, o: u32, b: &mut [u8]) -> usize {
        self.read_at(o as usize, b)
    }
    fn poll(&mut self) {
        print!(" poll");
    }
    fn diagnostic(&mut self, e: gif::Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        print!(" diag({},{a},{b},{c},{d})", e as u32);
    }
}
#[cfg(parser = "gif")]
struct Rows;
#[cfg(parser = "gif")]
impl gif::Rows for Rows {
    fn row(
        &mut self,
        info: gif::Info,
        y: u16,
        pixels: &[u8],
        gray: &[u8],
        key: Option<u8>,
    ) -> bool {
        print!(" row({info:?},{y},{},{},{key:?})", hex(pixels), hex(gray));
        true
    }
}
#[cfg(parser = "gif")]
fn gif_image(f: &mut File) {
    let mut info = gif::Info::default();
    let result = gif::inspect(f, &mut info);
    print!(" inspect={result},{info:?}");
    let decoded = gif::decode(f, &mut Rows);
    print!(" decode={decoded:?}");
}

#[cfg(parser = "json")]
impl json::Read for &mut File {
    fn peek_next(&mut self) -> Option<u8> {
        self.data.get(self.consumed).copied()
    }
    fn take_next(&mut self) -> Option<u8> {
        let b = self.peek_next()?;
        self.consumed += 1;
        Some(b)
    }
}
#[cfg(parser = "json")]
struct Visitor;
#[cfg(parser = "json")]
impl json::Visitor for Visitor {
    fn begin(&mut self, k: json::Kind, start: usize) -> Result<json::StringPolicy, json::Error> {
        print!(" begin({k:?},{start})");
        Ok(json::StringPolicy {
            retained: true,
            ..Default::default()
        })
    }
    fn text(&mut self, b: &[u8]) -> Result<(), json::Error> {
        print!(" text({})", hex(b));
        Ok(())
    }
    fn end(&mut self, k: json::Kind, end: usize) -> Result<(), json::Error> {
        print!(" end({k:?},{end})");
        Ok(())
    }
}
#[cfg(parser = "json")]
fn document(f: &mut File) {
    let status = json::document(f, json::MAX_DEPTH, &mut Visitor);
    print!(" document={status:?}");
}

#[cfg(parser = "sdfont")]
impl font::Reader for File {
    #[cfg(sdfont_reader_size)]
    fn size(&self) -> u32 {
        self.data.len() as u32
    }
    fn read(&mut self, b: &mut [u8]) -> usize {
        let n = self.read_at(self.pos, b);
        self.pos += n;
        n
    }
    fn seek(&mut self, offset: u32) -> bool {
        let ok = offset as usize <= self.data.len();
        print!(" seek({offset})={ok}");
        if ok {
            self.pos = offset as usize;
        }
        ok
    }
    fn diagnostic(&mut self, event: u32, a: u32, b: u32, c: u32) {
        print!(" diag({event},{a},{b},{c})");
    }
    fn parse_error(e: &sdfont::Diagnostic, a: u32, b: u32) {
        print!(" error({e:?},{a},{b})");
    }
}

// The font allocator has no context argument. The driver is single-threaded.
// Keep only live identities, so even a recycled address has a new logical ID.
#[cfg(parser = "sdfont")]
thread_local! {
    static BLOCKS: std::cell::RefCell<Vec<Option<Context>>> = const {std::cell::RefCell::new(Vec::new())};
}
#[cfg(parser = "sdfont")]
unsafe fn font_alloc(n: usize) -> *mut u8 {
    if n == 0 || n > LIMIT {
        print!(" denied");
        return ptr::null_mut();
    }
    let p = malloc(n);
    if !p.is_null() {
        BLOCKS.with_borrow_mut(|v| {
            print!(" id={}", v.len());
            v.push(Some(p));
        });
    }
    p.cast()
}
#[cfg(parser = "sdfont")]
unsafe fn font_free(p: *mut u8) {
    if p.is_null() {
        print!(" null");
        return;
    }
    BLOCKS.with_borrow_mut(|v| {
        let i = v.iter().position(|q| *q == Some(p.cast())).unwrap();
        print!(" id={i}");
        v[i] = None;
    });
    free(p.cast());
}
#[cfg(parser = "sdfont")]
unsafe extern "C" fn styles(n: usize) -> *mut u8 {
    print!(" styles({n})");
    font_alloc(n)
}
#[cfg(parser = "sdfont")]
unsafe extern "C" fn resident(n: usize) -> *mut u8 {
    print!(" resident({n})");
    font_alloc(n)
}
#[cfg(parser = "sdfont")]
unsafe extern "C" fn free_styles(p: *mut u8, n: usize) {
    print!(" free_styles({n})");
    font_free(p)
}
#[cfg(parser = "sdfont")]
unsafe extern "C" fn free_resident(p: *mut u8, b: bool) {
    print!(" free_resident({b})");
    font_free(p)
}
#[cfg(parser = "sdfont")]
fn sd_font(f: &mut File) {
    let allocator = font::Allocator {
        styles,
        resident,
        free_styles,
        free_resident,
    };
    let registry = font::IntervalRegistry::new();
    // Unique malloc blocks are suitably aligned and paired with free. The
    // registry outlives the load and every borrowed style.
    let font = unsafe { font::ParsedFont::load(f, allocator, &registry) };
    if let Some(font) = font {
        print!(" loaded={},{:08x}", font.style_count(), font.content_hash());
        for id in 0..4 {
            if let Some(s) = font.style(id) {
                print!(
                    " style({id})={:?},{:?},{}",
                    s.header, s.offsets, s.intervals_are_bmp16
                );
            }
        }
    } else {
        print!(" refused");
    }
    BLOCKS.with_borrow_mut(|v| {
        assert!(v.iter().all(Option::is_none));
        v.clear();
    });
}

fn main() {
    for input in io::stdin().lock().lines() {
        let line = input.unwrap();
        let mut parts = line.splitn(3, ' ');
        let id = parts.next().unwrap();
        let mode = parts.next().unwrap().to_owned();
        let raw = parts.next().unwrap();
        let data = (0..raw.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&raw[i..i + 2], 16).unwrap())
            .collect();
        print!("{id}");
        io::stdout().flush().unwrap();
        let mut f = File {
            data,
            mode,
            ..File::default()
        };
        assert!(!f.mode.is_empty());
        match id.split_once('/').unwrap().0 {
            #[cfg(parser = "txt")]
            "txt" => text(&mut f),
            #[cfg(parser = "zip")]
            "zip" => archive(&mut f),
            #[cfg(parser = "page")]
            "page" => packed(&mut f),
            #[cfg(parser = "xml")]
            "xml" => xml_file(&mut f),
            #[cfg(parser = "opf")]
            "opf" => package(&mut f),
            #[cfg(parser = "nav")]
            "nav" => navigation(&mut f),
            #[cfg(parser = "css")]
            "css" => stylesheet(&mut f),
            #[cfg(parser = "inflate")]
            "inflate" => compressed(&mut f),
            #[cfg(parser = "png")]
            "png" => png_image(&mut f),
            #[cfg(parser = "gif")]
            "gif" => gif_image(&mut f),
            #[cfg(parser = "json")]
            "json" => document(&mut f),
            #[cfg(parser = "sdfont")]
            "sdfont" => sd_font(&mut f),
            _ => panic!("unknown parser"),
        }
        println!(" consumed={}", f.consumed);
    }
}
