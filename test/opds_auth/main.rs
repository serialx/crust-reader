//! Standalone single-threaded driver. The failing allocator must never
//! affect the test runner, the input or the preallocated recording buffer.
#![allow(dead_code, unused_imports)]
// Other host-only OPDS modules import their core dependencies from crate::.
pub use xp_core::*;
#[path = "../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
use opds::{auth::*, Error};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Meter;
#[global_allocator]
static METER: Meter = Meter;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static FAIL: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if CALLS.fetch_add(1, Relaxed) + 1 == FAIL.load(Relaxed) {
            return std::ptr::null_mut();
        }
        let p = System.alloc(layout);
        if !p.is_null() {
            let n = layout.size();
            PEAK.fetch_max(LIVE.fetch_add(n, Relaxed) + n, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(p, layout);
    }
}

fn number(input: &mut &[u8]) -> u32 {
    u32::from_le_bytes(input.split_off(..4).unwrap().try_into().unwrap())
}
fn field<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let len = number(input) as usize;
    input.split_off(..len).unwrap()
}

struct Trace(Vec<u8>);
impl Trace {
    fn number(&mut self, n: usize) {
        self.0.extend_from_slice(&(n as u32).to_le_bytes());
    }
    fn field(&mut self, s: &[u8]) {
        self.number(s.len());
        self.0.extend_from_slice(s);
    }
}

struct Reply<'a> {
    status: i32,
    page: &'a [u8],
    headers: Vec<Header<'a>>,
}

fn run(
    kind: &[u8],
    data: &[u8],
    user: &[u8],
    pass: &[u8],
    script: &[Reply],
    trace: &mut Trace,
) -> Result<(), Error> {
    match kind {
        b"doc" => {
            let (ok, doc) = document(data)?;
            for flag in [ok, doc.basic, doc.password, doc.implicit] {
                trace.number(flag as usize);
            }
            trace.field(&doc.token_url);
            trace.field(&doc.refresh_url);
            trace.field(&doc.implicit_url);
        }
        b"field" => {
            let (ok, s) = string_field(data, user)?;
            trace.number(ok as usize);
            trace.field(&s);
        }
        b"form" => {
            let f = login_form(data, user, pass)?;
            trace.number(f.found as usize);
            trace.number(f.has_password as usize);
            trace.field(&f.action);
            trace.field(&f.body);
        }
        b"flow" => {
            let mut next = Login::start(data, user, pass, b"fixture").map(Next::Request);
            let mut replies = script.iter();
            while let Ok(Next::Request(request)) = next {
                trace.field(request.url());
                for (k, v) in request.headers() {
                    trace.field(k);
                    trace.field(v);
                }
                trace.field(b"");
                trace.field(request.method());
                trace.field(request.body());
                let r = replies.next().expect("unexpected request");
                // Charge the O4 caller for retaining the response during parsing.
                let data = &r.page[..r.page.len().min(MAX_PAGE)];
                let mut page = Vec::new();
                page.try_reserve_exact(data.len())?;
                page.extend_from_slice(data);
                next = request.respond(r.status, &r.headers, &page);
            }
            trace.field(b"");
            match next {
                Ok(Next::Token(token)) => {
                    trace.number(1);
                    trace.field(&token);
                }
                Err(Error::Invalid) => {
                    trace.number(0);
                    trace.field(b"");
                }
                Err(e) => return Err(e),
                _ => unreachable!(),
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn main() {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    let mut input = bytes.as_slice();
    let mut trace = Trace(Vec::with_capacity(2 << 20));
    let mut faults = 0;
    while !input.is_empty() {
        let (kind, data, user, pass) = (
            field(&mut input),
            field(&mut input),
            field(&mut input),
            field(&mut input),
        );
        let script: Vec<_> = (0..number(&mut input))
            .map(|_| Reply {
                status: number(&mut input) as i32,
                page: field(&mut input),
                headers: (0..number(&mut input))
                    .map(|_| (field(&mut input), field(&mut input)))
                    .collect(),
            })
            .collect();
        let baseline = LIVE.load(Relaxed);
        PEAK.store(baseline, Relaxed);
        let mut attempt = |fail| {
            trace.0.clear();
            CALLS.store(0, Relaxed);
            FAIL.store(fail, Relaxed);
            let result = run(kind, data, user, pass, &script, &mut trace);
            FAIL.store(0, Relaxed);
            assert_eq!(LIVE.load(Relaxed), baseline);
            result
        };
        attempt(0).unwrap();
        let peak = PEAK.load(Relaxed) - baseline;
        for i in 1..=CALLS.load(Relaxed) {
            assert_eq!(attempt(i), Err(Error::Allocation));
            faults += 1;
        }
        attempt(0).unwrap();
        trace.number(peak);
        trace.number(trace.0.len() + 4);
        std::io::stdout().write_all(&trace.0).unwrap();
    }
    eprintln!("{faults} allocation failures checked");
}
