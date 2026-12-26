#![forbid(unsafe_code)]
use std::cell::RefCell;
use xp_ui::reader::render::{self, Buffer, Command, Log, Query, Renderer};

#[derive(Debug, PartialEq)]
enum Event {
    Base,
    Counter(u32),
    Borrow,
    Allocate,
    Skip,
    Plane,
    GrayDisplay,
    Cleanup,
}

struct NoGray {
    events: RefCell<Vec<Event>>,
}
impl Renderer for NoGray {
    fn query(&self, query: Query) -> u32 {
        match query {
            Query::OverlayCaps | Query::TextAa | Query::IsX3 => 1,
            Query::Counter => 4,
            Query::Height => 528,
            Query::WidthBytes => 99,
            _ => 0,
        }
    }
    fn execute(&self, command: Command) -> u32 {
        let event = match command {
            Command::GrayBase(_) => Event::Base,
            Command::SetCounter(n) => Event::Counter(n),
            Command::Allocate {
                buffer: Buffer::Scratch,
                bytes: 7920,
            } => Event::Allocate,
            Command::BorrowScratch => Event::Borrow,
            Command::Log(Log::ScratchOom) => Event::Skip,
            Command::WritePlane { .. } => Event::Plane,
            Command::GrayDisplay => Event::GrayDisplay,
            Command::Cleanup => Event::Cleanup,
            _ => return 0,
        };
        self.events.borrow_mut().push(event);
        0
    }
}

#[test]
fn missing_gray_scratch_finishes_the_same_bw_turn_after_admission_or_rejection() {
    for admitted in [false, true] {
        let page = NoGray {
            events: Default::default(),
        };
        if admitted {
            render::render_resident(&page, false);
        } else {
            render::render_buffered(&page, false);
        }
        assert_eq!(
            page.events.into_inner(),
            [
                Event::Base,
                Event::Counter(3),
                if admitted {
                    Event::Borrow
                } else {
                    Event::Allocate
                },
                Event::Skip
            ]
        );
    }
}
