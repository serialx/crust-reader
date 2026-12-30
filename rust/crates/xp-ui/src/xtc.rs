#![forbid(unsafe_code)]
use crate::{
    list,
    model::{ListState, Metrics},
    scene::{Arena, Command, Error, Kind, Rect},
};

/// Input can advance while an earlier paint is in flight. Publication commits
/// the live request, including any queued turns. A failed admission rolls it
/// back and gives that request priority over the next turn or menu action.
#[derive(Default)]
pub struct Pages {
    pub current: crate::boot::XtcState,
    committed: u32,
    progress_known: bool,
    deferred: Option<u32>,
}

impl Pages {
    pub fn restored(saved: Option<u32>, count: u32) -> Self {
        let mut current = crate::boot::XtcState {
            page: saved.unwrap_or_default(),
        };
        current.restore(count, false);
        Self {
            committed: current.page,
            progress_known: saved.is_some(),
            current,
            deferred: None,
        }
    }

    pub fn needs_progress_lookup(&self, page: u32) -> bool {
        page == 0 && !self.progress_known
    }

    pub fn progress_saved(&mut self) {
        self.progress_known = true;
    }

    pub fn retry(&mut self) -> bool {
        let Some(page) = self.deferred.take() else {
            return false;
        };
        self.current.page = page;
        true
    }

    pub fn turn(&mut self, count: u32, amount: i32, skip: bool) -> bool {
        self.retry() || self.current.turn(count, amount, skip)
    }

    pub fn complete(&mut self, admitted: bool) -> Option<u32> {
        if !admitted {
            self.deferred = Some(self.current.page);
            self.current.page = self.committed;
            return None;
        }
        self.committed = self.current.page;
        Some(self.committed)
    }
}

pub fn chapter_selection(
    rows: &[xp_core::book_io::xtc_reader::XpXtcChapterRow],
    page: u32,
) -> ListState {
    let selected = rows
        .iter()
        .position(|row| (u32::from(row.start_page)..=u32::from(row.end_page)).contains(&page));
    ListState::new(selected.unwrap_or(0) as i32)
}

pub const TITLE: u32 = 0x8000_0001;
pub const EMPTY: u32 = 0x8000_0002;
pub const FOOTER: u32 = 0x8000_0010;
pub trait Texts {
    fn text(&self, handle: u32) -> &[u8];
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub screen: Rect,
    pub safe: Rect,
    pub list: list::Style,
    pub title_font: i32,
    pub hint_font: i32,
    pub top_padding: i16,
    pub header_height: i16,
    pub spacing: i16,
    pub footer_style: u8,
    pub touch: u8,
}
fn text(
    arena: &mut Arena<'_>,
    resource: u32,
    generation: u32,
    rect: Rect,
    font: i32,
    style: u8,
) -> Result<(), Error> {
    arena.push(Command {
        kind: Kind::TextHandle as u8,
        resource,
        generation,
        rect,
        font,
        style,
        ..Command::default()
    })
}

pub struct Book {
    pub count: u16,
    pub present: bool,
    pub generation: u32,
}

pub fn view(
    arena: &mut Arena<'_>,
    state: ListState,
    mut layout: Layout,
    book: Book,
    metrics: &mut dyn Metrics,
    texts: &dyn Texts,
) -> Result<ListState, Error> {
    let Book {
        count,
        present: has_book,
        generation,
    } = book;
    if layout.screen.x != 0
        || layout.screen.y != 0
        || !(1..=8192).contains(&layout.screen.w)
        || !(1..=8192).contains(&layout.screen.h)
        || layout.safe.x < 0
        || layout.safe.y < 0
        || layout.safe.w <= 0
        || layout.safe.h < 0
        || i32::from(layout.safe.x) + i32::from(layout.safe.w) > i32::from(layout.screen.w)
        || i32::from(layout.safe.y) + i32::from(layout.safe.h) > i32::from(layout.screen.h)
        || layout.top_padding < 0
        || layout.header_height < 0
        || layout.spacing < 0
        || i32::from(layout.top_padding)
            + i32::from(layout.header_height)
            + i32::from(layout.spacing)
            > i32::from(layout.safe.h)
        || layout.footer_style > 2
    {
        return Err(Error::Invalid);
    }
    let line = metrics.line_height(layout.list.font);
    if !(1..=8192).contains(&line) {
        return Err(Error::Invalid);
    }
    layout.list.min_touch = i16::try_from((line + 14).max(44)).map_err(|_| Error::Invalid)?;
    let padding = if layout.touch != 0 { 8 } else { 4 };
    layout.list.row_height = layout.list.row_height.max((line + 2 * padding) as i16);
    if layout.touch != 0 {
        layout.list.row_height = layout.list.row_height.max(layout.list.min_touch).max(56);
        layout.list.row_gap = layout.list.row_gap.max(6);
    }
    arena.push(Command {
        kind: Kind::Clear as u8,
        rect: layout.screen,
        paint: 1,
        ..Command::default()
    })?;
    let title_width = metrics.width(layout.title_font, texts.text(TITLE), 1);
    let title_height = metrics.line_height(layout.title_font);
    let title_x =
        i64::from(layout.safe.x) + (i64::from(layout.safe.w) - i64::from(title_width)) / 2;
    let title_y = i64::from(layout.safe.y)
        + i64::from(layout.top_padding)
        + (i64::from(layout.header_height) - i64::from(title_height)) / 2;
    text(
        arena,
        TITLE,
        generation,
        Rect {
            x: i16::try_from(title_x).map_err(|_| Error::Invalid)?,
            y: i16::try_from(title_y).map_err(|_| Error::Invalid)?,
            w: 0,
            h: 0,
        },
        layout.title_font,
        1,
    )?;
    let band = layout.top_padding + layout.header_height + layout.spacing;
    let area = Rect {
        x: layout.safe.x,
        y: layout.safe.y + band,
        w: layout.safe.w,
        h: (layout.safe.h - band).max(0),
    };
    let mut next = state;
    if has_book {
        if count == 0 {
            arena.push(Command {
                kind: Kind::TextHandle as u8,
                rect: area,
                resource: EMPTY,
                generation,
                font: layout.list.font,
                style: layout.list.bold,
                align: 1,
                max_lines: 1,
                ..Command::default()
            })?;
        } else {
            next = list::view_rows(
                arena,
                state,
                list::Style {
                    area,
                    ..layout.list
                },
                count,
                generation,
                layout.touch != 0,
                &mut list::Labels,
            )?;
        }
    }
    if layout.touch == 0 {
        footer(arena, layout, generation, metrics, texts)?;
    }
    Ok(next)
}
fn footer(
    arena: &mut Arena<'_>,
    layout: Layout,
    generation: u32,
    metrics: &mut dyn Metrics,
    texts: &dyn Texts,
) -> Result<(), Error> {
    let w = layout.screen.w;
    let h = layout.screen.h;
    if layout.footer_style == 2 {
        let group = (w - 50) / 2;
        let y = h - 40;
        for x in [20, 20 + group + 10] {
            let rect = Rect {
                x,
                y,
                w: group,
                h: 30,
            };
            arena.push(Command {
                rect,
                paint: 1,
                ..Command::default()
            })?;
            arena.push(Command {
                kind: Kind::Stroke as u8,
                rect,
                width: 2,
                radius: 15,
                ..Command::default()
            })?;
        }
        let y = i16::try_from(
            i64::from(y) + (30 - i64::from(metrics.line_height(layout.hint_font))) / 2,
        )
        .map_err(|_| Error::Invalid)?;
        for i in 0..4 {
            let group_x = if i < 2 { 20 } else { 20 + group + 10 };
            let width = metrics.width(layout.hint_font, texts.text(FOOTER + i), 0);
            let x = if i % 2 == 0 {
                i64::from(group_x + 16)
            } else {
                i64::from(group_x + group - 16) - i64::from(width)
            };
            text(
                arena,
                FOOTER + i,
                generation,
                Rect {
                    x: i16::try_from(x).map_err(|_| Error::Invalid)?,
                    y,
                    w: 0,
                    h: 0,
                },
                layout.hint_font,
                0,
            )?;
        }
    } else {
        let lyra = layout.footer_style == 1;
        let positions = match (lyra, w >= 528) {
            (false, false) => [25, 130, 245, 350],
            (false, true) => [38, 154, 268, 384],
            (true, false) => [58, 146, 254, 342],
            (true, true) => [65, 157, 291, 383],
        };
        for (i, x) in positions.into_iter().enumerate() {
            let empty = texts.text(FOOTER + i as u32).is_empty();
            if !lyra && empty {
                continue;
            }
            let height = if lyra && empty { 15 } else { 40 };
            let rect = Rect {
                x,
                y: h - height,
                w: if lyra { 80 } else { 106 },
                h: height,
            };
            arena.push(Command {
                rect,
                paint: 1,
                radius: if lyra { 6 } else { 0 },
                ..Command::default()
            })?;
            arena.push(Command {
                kind: Kind::Stroke as u8,
                rect,
                width: 1,
                radius: if lyra { 6 } else { 0 },
                corners: if lyra { 3 } else { 15 },
                ..Command::default()
            })?;
            if !empty {
                arena.push(Command {
                    kind: Kind::HintText as u8,
                    rect,
                    resource: FOOTER + i as u32,
                    generation,
                    font: layout.hint_font,
                    // The label is centered and breaks into two lines, as every button hint.
                    max_lines: 2,
                    ..Command::default()
                })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod page_tests {
    use super::Pages;

    #[test]
    fn unread_progress_needs_a_lookup_only_at_page_zero_until_a_save_succeeds() {
        let mut pages = Pages::restored(None, 3);
        assert_eq!(pages.complete(true), Some(0));
        assert!(pages.needs_progress_lookup(0));
        assert!(pages.turn(3, 1, false));
        assert_eq!(pages.complete(true), Some(1));
        assert!(!pages.needs_progress_lookup(1));
        // Publishing a page whose write failed does not establish a saved position.
        assert!(pages.turn(3, -1, false));
        assert_eq!(pages.complete(true), Some(0));
        assert!(pages.needs_progress_lookup(0));
        pages.progress_saved();
        assert!(!pages.needs_progress_lookup(0));
    }

    #[test]
    fn restored_progress_allows_saving_the_first_page_without_a_lookup() {
        for page in [0, 1] {
            let mut pages = Pages::restored(Some(page), 3);
            if page != 0 {
                assert!(pages.turn(3, -1, false));
            }
            assert_eq!(pages.complete(true), Some(0));
            assert!(!pages.needs_progress_lookup(0));
        }
    }

    #[test]
    fn queued_turns_commit_the_live_page_and_retry_once() {
        let mut pages = Pages::restored(Some(2), 15);
        assert!(pages.turn(15, 1, false));
        assert!(pages.turn(15, 1, false));
        assert_eq!(pages.complete(true), Some(4));
        assert!(pages.turn(15, 10, true));
        assert_eq!(pages.complete(false), None);
        assert_eq!(pages.current.page, 4);
        assert!(pages.turn(15, -1, false));
        assert_eq!(pages.current.page, 14);
        assert!(!pages.retry());
        assert_eq!(pages.complete(true), Some(14));
    }

    #[test]
    fn stale_progress_clamps_and_end_is_one_past_last() {
        let mut pages = Pages::restored(Some(u32::MAX), 3);
        assert_eq!(pages.current.page, 2);
        assert!(pages.turn(3, 10, true));
        assert_eq!(pages.current.page, 3);
        assert!(!pages.turn(3, 1, false));
        pages.current.restore(3, true);
        assert_eq!(pages.current.page, 2);
    }
}

#[cfg(test)]
mod footer_tests {
    use super::*;
    use crate::scene::Refresh;

    struct Labels;
    impl Texts for Labels {
        fn text(&self, _: u32) -> &[u8] {
            b"Label"
        }
    }
    impl Metrics for Labels {
        fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
            40
        }
        fn line_height(&mut self, _: i32) -> i32 {
            20
        }
    }

    // The text painter draws a command without lines at the corner of its box.
    #[test]
    fn button_hints_are_boxes_of_two_lines() {
        for (style, hints) in [(0, 4), (1, 4), (2, 0)] {
            let mut commands = [Command::default(); 32];
            let mut arena = Arena::new(&mut commands, &mut [], &mut []).unwrap();
            let layout = Layout {
                screen: Rect {
                    x: 0,
                    y: 0,
                    w: 528,
                    h: 792,
                },
                footer_style: style,
                ..Layout::default()
            };
            footer(&mut arena, layout, 1, &mut Labels, &Labels).unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            let labels = scene.commands.iter().filter(|c| c.resource >= FOOTER);
            assert_eq!(labels.clone().count(), 4);
            let boxes = labels.filter(|c| c.kind == Kind::HintText as u8);
            assert_eq!(boxes.clone().count(), hints);
            assert!(boxes.clone().all(|c| c.max_lines == 2 && c.rect.w > 0));
        }
    }
}
