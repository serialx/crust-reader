#![forbid(unsafe_code)]
//! Replay the optional diagnostic sink matrix from ResidualCallbacksTest.cpp.
use std::collections::BTreeSet;
use xp_core::{
    book::residual_abi::*,
    book_io::{
        xtc_cover::{generate, Cover, Info},
        xtc_image::Thumbnail,
    },
};

#[derive(Default)]
struct Trace {
    fail: u32,
    copied: bool,
    noisy: bool,
    actions: Vec<(u32, usize, usize)>,
    events: BTreeSet<u32>,
}

impl Trace {
    fn call(&mut self, op: u32) -> bool {
        self.actions.push((op, 0, 0));
        self.fail != op
    }
}

impl Cover for Trace {
    fn exists(&mut self) -> bool {
        self.call(XP_BOOK_XTC_EXISTS);
        self.copied
    }
    fn ready(&mut self) -> bool {
        self.call(XP_BOOK_XTC_READY)
    }
    fn has_pages(&mut self) -> bool {
        self.call(XP_BOOK_XTC_PAGES)
    }
    fn setup(&mut self) {
        self.call(XP_BOOK_XTC_SETUP);
    }
    fn first_page(&mut self) -> Option<Info> {
        if !self.call(XP_BOOK_XTC_FIRST) {
            return None;
        }
        self.call(1000);
        Some(Info {
            width: 16,
            height: 16,
            depth: 1,
        })
    }
    fn generate_cover(&mut self) -> bool {
        self.call(XP_BOOK_XTC_GENERATE_COVER)
    }
    fn copy(&mut self) -> bool {
        if !self.call(XP_BOOK_XTC_OPEN_SOURCE) || !self.call(XP_BOOK_XTC_OPEN_TARGET) {
            return true;
        }
        self.copied = self.call(XP_BOOK_XTC_COPY);
        self.copied
    }
    fn prepare(&mut self, bitmap: usize, row: usize, plan: Option<Thumbnail>) -> bool {
        self.actions.push((1001, bitmap, row));
        self.actions
            .push((1002, plan.map_or(0, |p| usize::from(p.height)), 0));
        self.fail != 13
    }
    fn load(&mut self) -> bool {
        self.call(XP_BOOK_XTC_LOAD)
    }
    fn open_image(&mut self) -> bool {
        self.call(XP_BOOK_XTC_OPEN_IMAGE)
    }
    fn render(&mut self) {
        self.call(XP_BOOK_XTC_RENDER);
    }
    fn log(&mut self, event: u32, _: usize) {
        if self.noisy {
            self.events.insert(event);
        }
    }
}

#[test]
fn optional_sink_preserves_cover_and_thumbnail_transactions() {
    let mut events = BTreeSet::new();
    for thumb in [false, true] {
        for height in [8, 32] {
            for fail in 0..=13 {
                let mut noisy = Trace {
                    fail,
                    noisy: true,
                    ..Trace::default()
                };
                let mut quiet = Trace {
                    fail,
                    ..Trace::default()
                };
                assert_eq!(
                    generate(&mut noisy, thumb, height),
                    generate(&mut quiet, thumb, height)
                );
                assert_eq!(noisy.actions, quiet.actions);
                assert_eq!(noisy.copied, quiet.copied);
                assert!(quiet.events.is_empty());
                events.extend(noisy.events);
            }
        }
    }
    assert_eq!(events.len(), 13);
}
