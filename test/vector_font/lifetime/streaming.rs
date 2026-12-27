// SAFETY(unsafe_code): The host fixture pins the owner and lends a live generation counter until drop.
//! Trace the real UI source bank up to the first FreeType open.
use super::*;

pub const REGULAR: u32 = 5631 * 1024;
pub const BOLD: u32 = 5626 * 1024;
const PREFIX: usize = 268 * 1024;

#[derive(Debug, PartialEq)]
pub enum Event {
    Open(u32),
    Seek(u32),
    Read(usize, usize),
    Allocate(usize),
    Close,
    Stream(u32, u32),
    Held(Vec<usize>),
}

pub struct Trace {
    pub psram: usize,
    events: Vec<Event>,
}

impl Harness {
    pub fn held(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .filter(|b| b.2 == 3)
            .map(|b| b.1.size())
            .collect()
    }
    pub fn record(&mut self, event: Event) {
        if let Some(t) = &mut self.trace {
            t.events.push(event);
        }
    }
}

impl Trace {
    pub fn read(&mut self, at: usize, dst: &mut [u8]) {
        self.events.push(Event::Read(at, dst.len()));
        // Generated SFNT with a cmap ending at 268 KiB. The remaining bytes
        // need no glyph data because this probe stops before rasterization.
        let mut header = [0; 28];
        header[..6].copy_from_slice(b"\0\x01\0\0\0\x01");
        header[12..16].copy_from_slice(b"cmap");
        header[20..24].copy_from_slice(&28u32.to_be_bytes());
        header[24..].copy_from_slice(&(PREFIX as u32 - 28).to_be_bytes());
        if at < header.len() {
            let count = dst.len().min(header.len() - at);
            dst[..count].copy_from_slice(&header[at..at + count]);
        }
    }
}

fn open_pair(psram: usize) -> Vec<Event> {
    let generation = AtomicU32::new(1);
    let mut storage = Box::<Owner>::new_uninit();
    let owner = storage.as_mut_ptr();
    unsafe {
        font_registry::xp_font_registry_init(owner, &generation, ptr::null_mut());
        H.with_borrow_mut(|h| {
            h.trace = Some(Trace {
                psram,
                events: vec![],
            })
        });
        font_sd::catalog::xp_sd_catalog_dirty(owner, 2, true);
        let family = font_sd::catalog::catalog(owner).find(c"PTVec").unwrap();
        assert!(!font_vector::custom_ui(owner, family, [7, 8, 9]));
        let events = H.with_borrow_mut(|h| {
            h.record(Event::Held(h.held()));
            h.trace.take().unwrap().events
        });
        font_vector::remove_custom_ui(owner);
        font_registry::xp_font_registry_drop(owner);
        H.with_borrow(|h| {
            assert_eq!(h.opens, h.closes);
            assert_eq!(h.handles, 0);
            assert!(h.blocks.is_empty());
        });
        events
    }
}

fn expected(cached: usize) -> Vec<Event> {
    use Event::*;
    // CrossPoint 2.1.0, SdCardFontSystem.cpp:67-125,759-790.
    let mut events = vec![];
    for (i, size) in [REGULAR, BOLD].into_iter().enumerate() {
        events.extend([Open(size), Seek(0), Read(0, 12), Read(12, 16)]);
        if i < cached {
            events.extend([Allocate(PREFIX), Seek(0), Read(0, PREFIX)]);
        }
        events.push(Stream(size / 1024, if i < cached { 268 } else { 0 }));
    }
    events.push(Held(vec![PREFIX; cached]));
    events
}

#[test]
fn ui_streams_both_styles() {
    assert_eq!(open_pair(8 * 1024 * 1024), expected(2));
}

#[test]
fn prefix_requires_more_than_256_kib_in_reserve() {
    let boundary = PREFIX + 256 * 1024;
    assert_eq!(open_pair(0), expected(0));
    assert_eq!(open_pair(boundary), expected(0));
    assert_eq!(open_pair(boundary + 1), expected(1));
}

#[cfg(not(miri))]
#[test]
fn prefix_allocation_failure_is_fatal() {
    use std::os::unix::process::ExitStatusExt;
    if std::env::var_os("PTVEC_PREFIX_OOM").is_some() {
        open_pair(8 * 1024 * 1024);
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "streaming::prefix_allocation_failure_is_fatal",
            "--nocapture",
        ])
        .env("PTVEC_PREFIX_OOM", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(6));
    assert!(String::from_utf8_lossy(&output.stderr).contains("prefix allocation refused: 274432"));
}
