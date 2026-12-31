use super::session_section::Section as ReaderSection;
use super::{
    abi, app_abi,
    book::{with_book_text, with_text},
    EpubSession, ResourceAccess, Text,
};
use core::{ffi::c_void, mem::MaybeUninit};
use xp_core::i18n::ids;
use xp_ui::reader::status::Facts;

#[derive(Clone, Copy)]
pub(super) enum StatusTitle<'a> {
    Live,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    Capture(&'a core::cell::Cell<[u8; 32]>),
    Committed {
        rate: u8,
        note: u8,
        peer: &'a [u8; 32],
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct StatusPublication {
    pub(super) progress: Option<i32>,
    pub(super) shown: bool,
    pub(super) note: u8,
    pub(super) rate: u8,
}

const TEXT_NAMES: [u16; 5] = [
    ids::STR_FONT,
    ids::STR_FONT_SIZE,
    ids::STR_LINE_SPACING,
    ids::STR_PARA_ALIGNMENT,
    ids::STR_FOCUS_READING,
];
use xp_ui::text_settings::LINE_SPACING_LABELS as SPACING;
const ALIGNMENT: [u16; 5] = [
    ids::STR_JUSTIFY,
    ids::STR_ALIGN_LEFT,
    ids::STR_CENTER,
    ids::STR_ALIGN_RIGHT,
    ids::STR_BOOK_S_STYLE,
];
const ORIENTATION: [u16; 4] = [
    ids::STR_PORTRAIT,
    ids::STR_LANDSCAPE_CW,
    ids::STR_ORIENTATION_INVERTED,
    ids::STR_LANDSCAPE_CCW,
];
const MORE_LABELS: [u16; 19] = [
    ids::STR_SELECT_CHAPTER,
    ids::STR_FOOTNOTES,
    ids::STR_TEXT_SETTINGS,
    ids::STR_NIGHT_MODE,
    ids::STR_FRONTLIGHT,
    ids::STR_BT_PAGE_TURNER,
    ids::STR_GO_TO_PERCENT,
    ids::STR_AUTO_TURN_PAGES_PER_MIN,
    ids::STR_ORIENTATION,
    ids::STR_BOOKMARKS,
    ids::STR_SAVE_CLIPPING,
    ids::STR_VIEW_CLIPPINGS,
    ids::STR_TOGGLE_BOOKMARK,
    ids::STR_SCREENSHOT_BUTTON,
    ids::STR_DISPLAY_QR,
    ids::STR_GO_HOME_BUTTON,
    ids::STR_SYNC_PROGRESS,
    ids::STR_DELETE_CACHE,
    ids::STR_LOOKUP,
];

pub(super) fn more_action_label(action: u8) -> u16 {
    MORE_LABELS[usize::from(action)]
}

// Labels and font family borrow immutable/current settings storage. Numbers fit
// locally, so filling a retained native toolbar row needs no Rust allocation.
pub(super) enum RowText<'a> {
    Borrowed(&'a [u8]),
    Number { bytes: [u8; 16], len: usize },
}
impl RowText<'_> {
    fn number(mut value: u32, suffix: &[u8]) -> Self {
        let mut bytes = [0; 16];
        let mut len = 0;
        loop {
            bytes[len] = b'0' + (value % 10) as u8;
            len += 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        bytes[..len].reverse();
        bytes[len..len + suffix.len()].copy_from_slice(suffix);
        len += suffix.len();
        Self::Number { bytes, len }
    }
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Self::Borrowed(bytes) => bytes,
            Self::Number { bytes, len } => &bytes[..*len],
        }
    }
    #[cfg(feature = "app-test")]
    pub(super) fn wire(&self) -> app_abi::Text {
        app_abi::Text::from_bytes(self.bytes())
    }
}

impl EpubSession {
    fn value_label(&self, id: u16) -> app_abi::Text {
        unsafe { self.resources.translate(id) }
    }

    fn row_label(&self, id: u16) -> RowText<'_> {
        RowText::Borrowed(unsafe { self.value_label(id).bytes() }.unwrap_or(&[]))
    }

    pub(super) fn text_row_name<'a>(
        &'a self,
        access: &'a ResourceAccess<'_>,
        row: i32,
    ) -> RowText<'a> {
        self.check_resources(access);
        TEXT_NAMES
            .get(row as usize)
            .map_or(RowText::Borrowed(&[]), |&id| self.row_label(id))
    }

    pub(super) fn text_row_value<'a>(
        &'a self,
        access: &'a ResourceAccess<'_>,
        row: i32,
    ) -> RowText<'a> {
        self.check_resources(access);
        if !(0..4).contains(&row) {
            return RowText::Borrowed(&[]);
        }
        let settings = self.settings(false);
        match row {
            0 => {
                let family = unsafe { settings.font_family.bytes() }.unwrap_or(&[]);
                if family.first().is_some_and(|&byte| byte != 0) {
                    RowText::Borrowed(family)
                } else {
                    self.row_label(ids::STR_NOTO_SANS)
                }
            }
            1 => RowText::number(u32::from(settings.font_size), b" pt"),
            2 => self.row_label(SPACING[usize::from(settings.line_spacing) % SPACING.len()]),
            3 => self.row_label(ALIGNMENT[usize::from(settings.alignment) % 5]),
            _ => unreachable!(),
        }
    }

    pub(super) fn more_row_name<'a>(
        &'a self,
        access: &'a ResourceAccess<'_>,
        row: i32,
    ) -> RowText<'a> {
        let Some(action) = self.more_action(access, row) else {
            return RowText::Borrowed(&[]);
        };
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.view_value_hooks {
            return self.row_label(unsafe { (hook.more_label)(hook.context, row) });
        }
        self.row_label(more_action_label(action))
    }

    pub(super) fn more_row_value<'a>(
        &'a self,
        access: &'a ResourceAccess<'_>,
        row: i32,
    ) -> RowText<'a> {
        match self.more_action(access, row) {
            Some(8) => {
                self.row_label(ORIENTATION[usize::from(self.settings(false).orientation) % 4])
            }
            Some(7) => {
                let option = self.model(|state| state.auto_option);
                match option {
                    1..=4 => RowText::number([1, 1, 3, 6, 12][usize::from(option)], &[]),
                    _ => self.row_label(ids::STR_STATE_OFF),
                }
            }
            _ => RowText::Borrowed(&[]),
        }
    }

    #[inline(always)]
    fn with_chapter_title<R>(
        &self,
        access: &ResourceAccess<'_>,
        empty_without_book: bool,
        chapter_spine: Option<i32>,
        use_text: impl FnOnce(app_abi::Text) -> R,
    ) -> Option<R> {
        let fallback = if empty_without_book {
            app_abi::Text::from_bytes(&[])
        } else {
            self.value_label(ids::STR_UNNAMED)
        };
        let Some(book) = self.book(access) else {
            return Some(use_text(fallback));
        };
        let spine = chapter_spine.unwrap_or_else(|| self.model(|state| state.current.spine));
        let index = unsafe { (super::session_book::toc_for_spine)(book.as_ptr(), spine) }?;
        if index == -1 {
            return Some(use_text(if empty_without_book {
                self.value_label(ids::STR_UNNAMED)
            } else {
                fallback
            }));
        }
        struct TitleSink {
            sink: app_abi::TextSink,
            context: *mut c_void,
        }
        unsafe extern "C" fn title(context: *mut c_void, item: *const abi::XpEpubToc) -> u8 {
            let call = &*context.cast::<TitleSink>();
            (call.sink)(call.context, (*item).title)
        }
        with_text(
            |sink, context| {
                let mut call = TitleSink { sink, context };
                unsafe {
                    (super::session_book::toc)(
                        book.as_ptr(),
                        index,
                        title,
                        (&mut call as *mut TitleSink).cast(),
                    )
                }
            },
            use_text,
        )
    }

    pub(super) fn current_chapter_title<R>(
        &self,
        access: &ResourceAccess<'_>,
        use_text: impl FnOnce(app_abi::Text) -> R,
    ) -> Option<R> {
        self.with_chapter_title(access, true, None, use_text)
    }

    fn paint_status_title(
        &self,
        access: &ResourceAccess<'_>,
        _facts: &Facts,
        status: &abi::XpEpubStatus,
        title: app_abi::Text,
        draw: &mut impl FnMut(&Facts, &abi::XpEpubStatus),
    ) {
        let value = abi::XpEpubStatus {
            title,
            bookmarked: u8::from(self.model(|state| state.bookmarked)),
            building: u8::from(
                self.section(access)
                    .is_some_and(|section| unsafe { ReaderSection::building(section) }),
            ),
            ..*status
        };
        draw(_facts, &value);
    }

    // Keep the peer snapshot and the existing 64-byte snprintf result out of the
    // common status frame. Only a connected note needs these local buffers.
    #[inline(never)]
    fn paint_connected_status(
        &self,
        access: &ResourceAccess<'_>,
        facts: &Facts,
        status: &abi::XpEpubStatus,
        title_source: StatusTitle<'_>,
        draw: &mut impl FnMut(&Facts, &abi::XpEpubStatus),
    ) {
        let mut flags = MaybeUninit::uninit();
        let mut peer = MaybeUninit::<abi::XpEpubPeer>::uninit();
        let bytes = match title_source {
            StatusTitle::Committed { peer, .. } => &peer[..],
            _ => {
                unsafe {
                    self.leaves
                        .radio_status(flags.as_mut_ptr(), peer.as_mut_ptr())
                };
                let live = unsafe { peer.assume_init_ref() };
                if live.name[0] != 0 {
                    &live.name[..]
                } else {
                    &live.addr[..]
                }
            }
        };
        let source = &bytes[..bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len())];
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if let StatusTitle::Capture(slot) = title_source {
            let mut saved = [0; 32];
            let len = source.len().min(saved.len() - 1);
            saved[..len].copy_from_slice(&source[..len]);
            slot.set(saved);
        }
        let format = self.value_label(ids::STR_BT_CONNECTED_TO);
        let format = unsafe { format.bytes() }.unwrap_or(&[]);
        let mut title = [0; 64];
        let mut length = 0;
        let mut at = 0;
        while at < format.len() {
            let (bytes, step) = if format[at..].starts_with(b"%s") {
                (source, 2)
            } else if format[at..].starts_with(b"%%") {
                (&b"%"[..], 2)
            } else {
                (&format[at..at + 1], 1)
            };
            let count = bytes.len().min(title.len() - 1 - length);
            title[length..length + count].copy_from_slice(&bytes[..count]);
            length += count;
            at += step;
        }
        self.paint_status_title(
            access,
            facts,
            status,
            app_abi::Text::from_bytes(&title[..length]),
            draw,
        );
    }

    #[inline(never)]
    fn status_facts(&self, out: &mut MaybeUninit<Facts>, _prepare: bool) {
        #[cfg(feature = "app-test")]
        {
            let geometry = self.overlay_geometry();
            out.write(Facts {
                title_mode: geometry.title_mode,
                status_height: geometry.status_height,
                progress_height: geometry.progress_height,
                status_margin: geometry.status_margin,
                ..Facts::default()
            });
        }
        #[cfg(not(feature = "app-test"))]
        unsafe {
            self.leaves.sample_status_facts(
                out.as_mut_ptr(),
                if _prepare {
                    abi::StatusPhase::Prepare
                } else {
                    abi::StatusPhase::Live
                },
            )
        }
    }

    pub(super) fn render_status_bar(&self, access: &ResourceAccess<'_>) {
        self.with_status(access, &mut |_facts, value| {
            #[cfg(feature = "app-test")]
            unsafe {
                (self.leaves.paint_status)(value)
            };
            #[cfg(not(feature = "app-test"))]
            unsafe {
                super::status_paint::paint(_facts, value)
            };
        });
    }

    pub(super) fn publish_status(&self, progress: Option<i32>, shown: bool, note: u8) {
        self.export_percent(progress);
        self.model(|state| state.link_note_drawn = shown.then_some(note));
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.view_value_hooks {
            unsafe { (hook.link_note_drawn)(hook.context, u8::from(shown), note) };
        }
    }

    pub(super) fn with_status(
        &self,
        access: &ResourceAccess<'_>,
        draw: &mut impl FnMut(&Facts, &abi::XpEpubStatus),
    ) {
        self.sample_status(
            access,
            false,
            None,
            StatusTitle::Live,
            |_, p| self.publish_status(p.progress, p.shown, p.note),
            draw,
        );
    }

    pub(super) fn sample_status(
        &self,
        access: &ResourceAccess<'_>,
        prepare: bool,
        chapter_spine: Option<i32>,
        title_source: StatusTitle<'_>,
        publish: impl FnOnce(&Facts, StatusPublication),
        draw: &mut impl FnMut(&Facts, &abi::XpEpubStatus),
    ) -> bool {
        let section = self.section(access);
        let page = if section.is_some() {
            self.model(|state| state.current.page).wrapping_add(1)
        } else {
            1
        };
        let count = section.map_or(1, |section| unsafe {
            ReaderSection::estimated_pages(section)
        });
        let fraction = if count > 0 {
            page as f32 / count as f32
        } else {
            0.0
        };
        let book = self.book(access);
        let progress = book.map_or(Some(0.0), |book| {
            let spine = self.model(|state| state.current.spine);
            unsafe { (super::session_book::progress)(book.as_ptr(), spine, fraction) }
                .map(|value| value * 100.0)
        });
        let mut facts = MaybeUninit::uninit();
        self.status_facts(&mut facts, prepare);
        let facts = unsafe { facts.assume_init_ref() };
        let raw_note = match title_source {
            StatusTitle::Committed { note, .. } => note,
            _ => self.radio_status().note,
        };
        let shown = facts.title_mode != 2;
        let note = if shown { raw_note } else { 0 };
        let (automatic, rate) = match title_source {
            StatusTitle::Committed { rate, .. } => (rate != 0, Some(u32::from(rate))),
            _ => self.model(|s| (s.auto_turn, 60_000u32.checked_div(s.turn_duration_ms))),
        };
        publish(
            facts,
            StatusPublication {
                progress: progress.map(|value| (value + 0.5) as i32),
                shown,
                note: raw_note,
                rate: if automatic {
                    rate.unwrap_or(0) as u8
                } else {
                    0
                },
            },
        );
        let mut status = abi::XpEpubStatus {
            title: app_abi::Text::from_bytes(&[]),
            book_progress: progress.unwrap_or(-1.0),
            page,
            pages: count,
            y_offset: 0,
            bookmarked: 0,
            building: 0,
        };
        match note {
            3 => self.paint_connected_status(access, facts, &status, title_source, draw),
            4 => self.paint_status_title(
                access,
                facts,
                &status,
                self.value_label(ids::STR_BT_LOW_MEMORY),
                draw,
            ),
            1 => self.paint_status_title(
                access,
                facts,
                &status,
                self.value_label(ids::STR_BT_CONNECTING),
                draw,
            ),
            0 => {
                if automatic {
                    let Some(rate) = rate else { return true };
                    let rate = RowText::number(rate, &[]);
                    let label = self.value_label(ids::STR_AUTO_TURN_ENABLED);
                    // Translated prefixes are unbounded. This one fallible temporary
                    // replaces the former concatenated std::string and dies after paint.
                    let mut title = Text::default();
                    if title
                        .assign_parts(&[unsafe { label.bytes() }.unwrap_or(&[]), rate.bytes()])
                        .is_err()
                    {
                        return false;
                    }
                    if facts.status_height == 0 || facts.status_height == facts.progress_height {
                        status.y_offset = facts.status_margin;
                    }
                    self.paint_status_title(access, facts, &status, title.wire(), draw);
                } else if facts.title_mode == 1 {
                    if self
                        .with_chapter_title(access, false, chapter_spine, |title| {
                            self.paint_status_title(access, facts, &status, title, draw)
                        })
                        .is_none()
                    {
                        if prepare {
                            return false;
                        }
                        self.paint_status_title(access, facts, &status, status.title, draw);
                    }
                } else if facts.title_mode == 0 {
                    if let Some(book) = book {
                        let painted = with_book_text(book, super::session_book::title, |title| {
                            self.paint_status_title(access, facts, &status, title, draw)
                        });
                        if prepare && painted.is_none() {
                            return false;
                        }
                    } else {
                        self.paint_status_title(access, facts, &status, status.title, draw);
                    }
                } else {
                    self.paint_status_title(access, facts, &status, status.title, draw);
                }
            }
            _ => self.paint_status_title(
                access,
                facts,
                &status,
                self.value_label(ids::STR_BT_FAILED),
                draw,
            ),
        }
        true
    }
}
