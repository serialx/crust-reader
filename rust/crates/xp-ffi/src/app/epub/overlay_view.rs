use super::session_section::Section as ReaderSection;
use super::{abi, app_abi, state::Overlay, EpubSession, ResourceAccess};
#[cfg(feature = "app-test")]
use core::ffi::c_void;
use xp_core::i18n::ids;

use super::children::ToolbarPaint;

#[cfg(feature = "app-test")]
#[derive(Clone, Copy)]
enum RowPart {
    TextName,
    TextValue,
    MoreName,
    MoreValue,
}
#[cfg(feature = "app-test")]
struct Rows<'a, 'b> {
    access: &'a ResourceAccess<'b>,
    mode: Overlay,
}

fn number(out: &mut [u8], value: i32) -> usize {
    let mut digits = [0u8; 10];
    let mut remaining = value.unsigned_abs();
    let mut count = 0;
    loop {
        digits[count] = b'0' + (remaining % 10) as u8;
        count += 1;
        remaining /= 10;
        if remaining == 0 {
            break;
        }
    }
    let mut used = 0;
    if value < 0 {
        out[0] = b'-';
        used = 1;
    }
    for digit in digits[..count].iter().rev() {
        out[used] = *digit;
        used += 1;
    }
    used
}

#[cfg(feature = "app-test")]
unsafe extern "C" fn row(
    context: *mut c_void,
    index: i32,
    sink: abi::XpEpubToolbarRowSink,
    sink_context: *mut c_void,
) -> u8 {
    let rows = &*context.cast::<Rows<'_, '_>>();
    rows.access
        .owner
        .fill_overlay_row(rows.access, rows.mode, index, sink, sink_context)
}

impl EpubSession {
    pub(super) fn publish_reader_scene(&self) {
        self.model(|state| state.scene_gate.failed = false);
    }

    pub(super) fn reject_reader_scene(&self) {
        self.model(|state| {
            state.scene_gate.failed = true;
            state.scene_gate.suppress_buttons = u16::MAX;
            state.scene_gate.suppress_contact = true;
            state.panel_hold_jumped = false;
        });
    }

    fn overlay_chapter_title(
        &self,
        access: &ResourceAccess<'_>,
        mut consume: impl FnMut(app_abi::Text),
    ) {
        #[cfg(feature = "app-test")]
        let result = if let Some(hook) = self.overlay_view_hooks {
            super::book::with_text(
                |sink, context| unsafe { (hook.chapter)(hook.context, sink, context) },
                &mut consume,
            )
        } else {
            self.current_chapter_title(access, &mut consume)
        };
        #[cfg(not(feature = "app-test"))]
        let result = self.current_chapter_title(access, &mut consume);
        if result.is_none() {
            // Chapter text is cosmetic; keep the toolbar controls and hit geometry.
            consume(app_abi::Text::from_terminated(b"\0"));
        }
    }

    #[cfg(feature = "app-test")]
    fn overlay_row_text<R>(
        &self,
        access: &ResourceAccess<'_>,
        part: RowPart,
        index: i32,
        consume: impl FnOnce(app_abi::Text) -> R,
    ) -> Option<R> {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.overlay_view_hooks {
            let read = match part {
                RowPart::TextName => hook.text_name,
                RowPart::TextValue => hook.text_value,
                RowPart::MoreName => hook.more_name,
                RowPart::MoreValue => hook.more_value,
            };
            return super::book::with_text(
                |sink, context| unsafe { read(hook.context, index, sink, context) },
                consume,
            );
        }
        let value = match part {
            RowPart::TextName => self.text_row_name(access, index),
            RowPart::TextValue => self.text_row_value(access, index),
            RowPart::MoreName => self.more_row_name(access, index),
            RowPart::MoreValue => self.more_row_value(access, index),
        };
        Some(consume(value.wire()))
    }

    #[cfg(feature = "app-test")]
    fn overlay_checkbox(&self, access: &ResourceAccess<'_>, mode: Overlay, index: i32) -> (u8, u8) {
        match mode {
            Overlay::Text if index == 4 => (1, u8::from(self.settings(false).focus_reading != 0)),
            Overlay::More | Overlay::Page => {
                let Some(action) = self.more_action(access, index) else {
                    return (0, 0);
                };
                match action {
                    3 => (1, u8::from(self.settings(false).screen_inverted != 0)),
                    5 => (1, u8::from(self.settings(false).ble_enabled != 0)),
                    4 => (1, u8::from(unsafe { self.runtime.frontlight_state() } != 0)),
                    _ => (0, 0),
                }
            }
            _ => (0, 0),
        }
    }

    #[cfg(feature = "app-test")]
    fn fill_overlay_row(
        &self,
        access: &ResourceAccess<'_>,
        mode: Overlay,
        index: i32,
        sink: abi::XpEpubToolbarRowSink,
        context: *mut c_void,
    ) -> u8 {
        if matches!(mode, Overlay::Contents) {
            struct TocRow {
                sink: abi::XpEpubToolbarRowSink,
                context: *mut c_void,
            }
            unsafe extern "C" fn fill(raw: *mut c_void, item: *const abi::XpEpubToc) -> u8 {
                let call = &*raw.cast::<TocRow>();
                let item = &*item;
                let row = abi::XpEpubToolbarRow {
                    label: item.title,
                    value: app_abi::Text::from_bytes(&[]),
                    label_spaces: if item.level > 1 {
                        (item.level - 1) as u32 * 2
                    } else {
                        0
                    },
                    toggle: 0,
                    checked: 0,
                };
                (call.sink)(call.context, &row)
            }
            let Some(book) = self.book(access) else {
                return 0;
            };
            let mut call = TocRow { sink, context };
            return unsafe {
                (super::session_book::toc)(
                    book.as_ptr(),
                    index,
                    fill,
                    (&mut call as *mut TocRow).cast(),
                )
            };
        }
        let (name, value) = if matches!(mode, Overlay::Text) {
            (RowPart::TextName, RowPart::TextValue)
        } else {
            (RowPart::MoreName, RowPart::MoreValue)
        };
        let (toggle, checked) = self.overlay_checkbox(access, mode, index);
        self.overlay_row_text(access, name, index, |label| {
            self.overlay_row_text(access, value, index, |value| {
                let row = abi::XpEpubToolbarRow {
                    label,
                    value,
                    label_spaces: 0,
                    toggle,
                    checked,
                };
                unsafe { sink(context, &row) }
            })
            .unwrap_or(0)
        })
        .unwrap_or(0)
    }

    fn paint_overlay_model(
        &self,
        access: &ResourceAccess<'_>,
        mode: Overlay,
        model: &abi::XpEpubToolbarModel,
        paint: &mut ToolbarPaint<'_>,
    ) {
        let toolbar = self.toolbar(access).expect("overlay toolbar");
        #[cfg(feature = "app-test")]
        let mut rows = Rows { access, mode };
        let painted = match toolbar {
            #[cfg(feature = "app-test")]
            super::children::ToolbarTarget::Legacy(toolbar) => unsafe {
                (self
                    .legacy_children
                    .get()
                    .expect("legacy toolbar fixture")
                    .toolbar_paint)(
                    toolbar.as_ptr(),
                    model,
                    row,
                    (&mut rows as *mut Rows<'_, '_>).cast(),
                ) != 0
            },
            super::children::ToolbarTarget::Owned(toolbar) => unsafe {
                self.paint_toolbar_target(access, toolbar, mode, model, paint)
            },
        };
        if painted {
            self.publish_reader_scene();
        } else {
            self.reject_reader_scene();
            unsafe {
                self.leaves.log_line(
                    1,
                    app_abi::Text::from_bytes(b"RUI"),
                    app_abi::Text::from_bytes(b"Cannot build reader toolbar"),
                )
            };
        }
    }

    pub(super) fn render_overlay(&self, access: &ResourceAccess<'_>) {
        self.render_overlay_to(access, &mut |view, paint| unsafe {
            crate::app::scene::paint(self.resources, view, paint) != 0
        })
    }

    pub(super) fn render_overlay_to(
        &self,
        access: &ResourceAccess<'_>,
        paint: &mut ToolbarPaint<'_>,
    ) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            unsafe { (hooks.paint)(hooks.context) };
            return;
        }
        let Some(book) = self.book(access) else {
            return;
        };
        let Some(section) = self.section(access) else {
            return;
        };
        if self.toolbar(access).is_none() {
            return;
        }
        let (mode, cursor, focus, dense) = self.model(|state| {
            (
                state.overlay,
                state.panel_cursor,
                state.focused_tool,
                state.panel_dense,
            )
        });
        let empty = app_abi::Text {
            data: core::ptr::null(),
            len: 0,
        };
        let mut model = abi::XpEpubToolbarModel {
            chapter: empty,
            page_info: empty,
            panel_title: empty,
            progress_permille: 0,
            item_count: 0,
            selected: -1,
            active_tool: if matches!(mode, Overlay::Toolbar) && !cursor {
                -1
            } else {
                focus
            },
            panel: u8::from(!matches!(mode, Overlay::Toolbar)),
            dense: 0,
        };
        if matches!(mode, Overlay::Toolbar) {
            let mut failed = false;
            self.overlay_chapter_title(access, |chapter| {
                let count = unsafe { ReaderSection::estimated_pages(section) };
                let (page, spine) =
                    self.model(|state| (state.current.page.wrapping_add(1), state.current.spine));
                let fraction = if count > 0 {
                    page as f32 / count as f32
                } else {
                    0.0
                };
                let Some(progress) =
                    (unsafe { (super::session_book::progress)(book.as_ptr(), spine, fraction) })
                else {
                    failed = true;
                    return;
                };
                self.export_percent(Some((progress * 100.0 + 0.5) as i32));
                let mut info = [0; 40];
                let mut used = number(&mut info, page);
                info[used] = b'/';
                used += 1;
                used += number(&mut info[used..], count);
                info[used..used + 3].copy_from_slice(b"   ");
                used += 3;
                used += number(
                    &mut info[used..],
                    ((progress * 100.0 + 0.5) as i32).clamp(0, 100),
                );
                info[used] = b'%';
                used += 1;
                model.chapter = chapter;
                model.page_info = app_abi::Text::from_terminated(&info[..=used]);
                model.progress_permille = (progress * 1000.0 + 0.5) as i32;
                self.paint_overlay_model(access, mode, &model, paint);
            });
            if failed {
                self.reject_reader_scene();
            }
            return;
        }
        model.dense = u8::from(dense);
        model.selected = if cursor {
            self.model(|state| state.panel_index)
        } else {
            -1
        };
        let (title, count) = match mode {
            Overlay::Contents => (ids::STR_TOOL_CONTENTS, unsafe {
                (super::session_book::toc_count)(book.as_ptr())
            }),
            Overlay::Text => (ids::STR_TOOL_TEXT, 5),
            Overlay::Page | Overlay::More => {
                (ids::STR_TOOL_MORE, i32::from(self.more_count(access)))
            }
            Overlay::Toolbar => unreachable!(),
        };
        model.item_count = count;
        model.panel_title = unsafe { self.resources.translate(title) };
        self.paint_overlay_model(access, mode, &model, paint);
    }
}
