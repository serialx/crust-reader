//! Reader-owned progress adapters over the shared mapping and XPath algorithms.
extern crate alloc;
use super::Text;
use xp_core::sync::{
    mapping::{self, Event, Position, Query, Span},
    reverse::Reverse,
};
mod decimal;
pub(super) mod diagnostics;
mod xpath;
pub(super) use xpath::resolve;

pub(super) trait Chapter {
    fn read(&self, consume: &mut dyn FnMut(&[u8])) -> bool;
}
pub(super) enum Diagnostic<'a> {
    ParserAllocation,
    Xml {
        code: u32,
        final_input: bool,
    },
    Resolved {
        mode: u32,
        spine: i32,
        value: u32,
        ratio: f32,
        path: &'a [u8],
    },
    Map {
        position: &'a Position,
        event: &'a Event,
        text: &'a [u8],
    },
    Saved {
        position: &'a Position,
        percentage: f32,
        path: &'a [u8],
    },
}
pub(super) trait Source {
    type Chapter<'a>: Chapter
    where
        Self: 'a;
    fn spine_count(&self) -> i32;
    fn chapter(&self, spine: i32) -> Option<Self::Chapter<'_>>;
    fn query(&mut self, kind: u32, spine: i32, arg: usize, text: &[u8]) -> i64;
    fn progress(&self, spine: i32, fraction: f32) -> Option<f32>;
    fn entity(data: &[u8]) -> i32;
    fn log(&self, diagnostic: Diagnostic<'_>);
    // Resolve the href, then release the temporary section before streaming.
    fn reverse(&mut self, spine: i32, consume: &mut dyn FnMut(&[u8])) -> bool;
}
pub(super) struct Saved {
    pub(super) xpath: Text,
    pub(super) percentage: f32,
}
struct Adapter<'a, S> {
    source: &'a mut S,
    xpath: Text,
    failed: bool,
}
pub(super) unsafe fn span<'a>(value: Span) -> &'a [u8] {
    if value.len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(value.data, value.len) }
    }
}
impl<S: Source> mapping::Mapping for Adapter<'_, S> {
    fn q(&mut self, kind: Query, spine: i32, arg: usize, text: &[u8]) -> i64 {
        self.source.query(kind as u32, spine, arg, text)
    }
    fn read(&mut self, spine: i32, reverse: &mut Reverse) -> bool {
        unsafe extern "C" fn entity<S: Source>(data: *const u8, len: usize) -> i32 {
            S::entity(unsafe { core::slice::from_raw_parts(data, len) })
        }
        self.source
            .reverse(spine, &mut |data| reverse.feed(data, Some(entity::<S>)))
    }
    fn diagnose(&mut self, position: &Position, event: Event, text: &[u8]) {
        self.source.log(Diagnostic::Map {
            position,
            event: &event,
            text,
        });
    }
}
impl<S: Source> mapping::Saving for Adapter<'_, S> {
    fn progress(&mut self, spine: i32, fraction: f32) -> f32 {
        match self.source.progress(spine, fraction) {
            Some(value) => value,
            None => {
                self.failed = true;
                0.0
            }
        }
    }
    fn xpath(&mut self, spine: i32, mode: u32, value: u32, ratio: f32) -> bool {
        match resolve(self.source, spine, mode, value, ratio) {
            Ok(text) => {
                self.xpath = text;
                !self.xpath.bytes().is_empty()
            }
            Err(()) => {
                self.failed = true;
                false
            }
        }
    }
    fn append(&mut self, bytes: &[u8]) {
        if self.failed {
            return;
        }
        if self.xpath.append(bytes).is_err() {
            self.failed = true;
        }
    }
}
#[inline(never)]
pub(super) fn save<S: Source>(source: &mut S, position: &Position) -> Option<Saved> {
    let mut adapter = Adapter {
        source,
        xpath: Text::default(),
        failed: false,
    };
    let percentage = mapping::save(&mut adapter, position);
    if adapter.failed {
        return None;
    }
    adapter.source.log(Diagnostic::Saved {
        position,
        percentage,
        path: adapter.xpath.bytes(),
    });
    Some(Saved {
        xpath: adapter.xpath,
        percentage,
    })
}
#[inline(never)]
pub(super) fn map_position(
    source: &mut impl Source,
    xpath: &[u8],
    percentage: f32,
    current: i32,
    pages: i32,
) -> Position {
    let mut adapter = Adapter {
        source,
        xpath: Text::default(),
        failed: false,
    };
    mapping::map(&mut adapter, xpath, percentage, current, pages, 0)
}
pub(super) fn map(
    source: &mut impl Source,
    xpath: &[u8],
    percentage: f32,
    current: i32,
    pages: i32,
) -> Option<Position> {
    let position = map_position(source, xpath, percentage, current, pages);
    (position.spine >= 0).then_some(position)
}

pub(super) fn rich(
    source: &mut impl Source,
    rich: &mapping::Rich,
    path: &[u8],
    tried: bool,
) -> Option<Position> {
    let mut adapter = Adapter {
        source,
        xpath: Text::default(),
        failed: false,
    };
    mapping::rich(&mut adapter, rich, path, tried)
}
