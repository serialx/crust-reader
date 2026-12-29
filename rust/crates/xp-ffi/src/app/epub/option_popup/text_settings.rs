//! Text Settings also opens outside the reader, without an EpubSession.
//! Borrow the same live option widget and published row source in either case.
use super::*;
#[cfg(not(feature = "band-only"))]
use xp_ui::scene::Refresh;

pub(in crate::app) unsafe fn popup(services: &Resources, live: *mut c_void, source: *const c_void) {
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    let _ = source;
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    {
        let rows = &XP_EPUB_OPTIONS.rows;
        if !source.is_null() && (rows.source)() == source {
            let mut font = 0;
            let count = (rows.unprepared)(live, &mut font);
            if count != 0 {
                prewarm(services, live, font, count);
            }
            if super::rows::submit(source, live) {
                return;
            }
        }
    }
    // A refused resident overlay leaves the previous picture on the panel.
    #[cfg(not(feature = "band-only"))]
    {
        hints(services);
        compose(
            services,
            &Source {
                live,
                saved: core::ptr::null(),
                selection: LIVE_TITLE,
                title: true,
            },
            &XP_EPUB_OPTIONS,
        );
        (services.refresh)(Refresh::Fast as u8);
    }
}

/// The preview of the screen as a page below its caption.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
pub(in crate::app::epub) mod preview {
    extern crate alloc;
    use super::*;
    use crate::{
        app::{
            epub::text_preview::{xp_ui_text_preview_geometry, xp_ui_text_preview_pack},
            preview_page::xp_ui_plan_page_source,
            scene::list::target,
        },
        ui_plan::Plan,
    };
    use alloc::vec::Vec;
    use core::{ffi::c_char, mem::MaybeUninit, ptr, slice};
    use xp_core::{glyph::Clip, i18n::ids};
    use xp_layout::para::Allocator;
    use xp_ui::text_settings::preview::{Geometry, Key};

    type Raw = *mut c_void;

    /// UI_10_FONT_ID in BuiltinFontIds.h.
    const LABEL_FONT: i32 = 1322569422;

    /// XpUiTextSample. The arena, its size and its key belong to the visit.
    #[repr(C)]
    struct Sample {
        arena: *mut *mut u8,
        size: *mut usize,
        cached: *mut Key,
        allocator: *const Allocator,
        language: i32,
        spacing: u8,
        sd: bool,
        prewarm: bool,
    }
    const _: () = {
        assert!(size_of::<Sample>() == 4 * size_of::<usize>() + 8);
        assert!(align_of::<Sample>() == align_of::<usize>());
        assert!(core::mem::offset_of!(Sample, language) == 4 * size_of::<usize>());
    };

    extern "C" {
        /// Read the settings of the preview. `storage` is the native part of the visit.
        fn xp_native_text_preview(storage: Raw, font: i32, key: *mut Key, out: *mut Sample);
    }

    /// The laid-out page. The visit keeps its bytes.
    pub(in crate::app::epub) struct Preview {
        key: Key,
        geometry: Geometry,
        page: *const [u8],
    }

    unsafe fn sample() -> *const c_char {
        crate::app::app()
            .unwrap()
            .resources
            .translate_terminated(ids::STR_FONT_PREVIEW_TEXT)
            .text()
            .data
            .cast()
    }

    impl Preview {
        /// Lay the page out before the list is recorded. An unchanged page stays.
        #[inline(never)]
        pub(in crate::app::epub) unsafe fn layout(
            storage: Raw,
            font: i32,
            bounds: Rect,
            padding: i16,
            gap: i16,
        ) -> Option<Self> {
            let mut key = Key::default();
            let mut s = MaybeUninit::uninit();
            xp_native_text_preview(storage, font, &mut key, s.as_mut_ptr());
            let s: Sample = s.assume_init();
            let fonts = target().fonts;
            let mut geometry = Geometry::default();
            let height = xp_ui_text_preview_geometry(
                bounds,
                padding,
                gap,
                LABEL_FONT,
                fonts,
                s.spacing,
                s.sd,
                &mut key,
                &mut geometry,
            );
            if geometry.text_visible != 0 {
                let previous = s.arena.replace(ptr::null_mut());
                let arena = xp_ui_text_preview_pack(
                    &key,
                    &geometry,
                    height,
                    fonts,
                    &*s.allocator,
                    sample(),
                    s.language,
                    s.prewarm,
                    &*s.cached,
                    previous,
                    &mut *s.size,
                );
                s.arena.write(arena);
                if arena.is_null() {
                    return None;
                }
                s.cached.write(key);
            }
            Some(Self {
                key,
                geometry,
                page: ptr::slice_from_raw_parts(*s.arena, *s.size),
            })
        }

        pub(in crate::app::epub) fn visible_font(&self) -> Option<i32> {
            (self.geometry.text_visible != 0).then_some(self.key.font_id)
        }

        /// Save only the inputs of record. Keep the page at a four-byte offset.
        /// The arena can be absent when there is only room for the caption.
        pub(in crate::app::epub) unsafe fn save(
            &self,
            caption: &[u8],
            bytes: &mut Vec<u8>,
        ) -> Option<[u32; 2]> {
            let g = &self.geometry;
            let page = if g.text_visible != 0 {
                slice::from_raw_parts(self.page.cast::<u8>(), self.page.len())
            } else {
                &[]
            };
            let len = u8::try_from(caption.len()).ok()?;
            bytes.clear();
            bytes
                .try_reserve_exact(8 + page.len() + caption.len())
                .ok()?;
            for v in [g.caption.x, g.caption.y, g.text.x, g.text.y] {
                bytes.extend_from_slice(&v.to_ne_bytes());
            }
            bytes.extend_from_slice(page);
            bytes.extend_from_slice(caption);
            Some([
                self.key.font_id as u32,
                u32::from_ne_bytes([len, self.key.focus, g.caption_visible, g.text_visible]),
            ])
        }

        /// Borrow the copy for one recording. No pointer to the visit is stored.
        pub(in crate::app::epub) fn saved(words: [u32; 2], bytes: &[u8]) -> Option<(Self, &[u8])> {
            let [len, focus, caption_visible, text_visible] = words[1].to_ne_bytes();
            let (at, content) = bytes.split_at_checked(8)?;
            let (page, caption) = content.split_at(content.len().checked_sub(usize::from(len))?);
            let mut geometry = Geometry {
                caption_visible,
                text_visible,
                ..Geometry::default()
            };
            geometry.caption.x = i16::from_ne_bytes([at[0], at[1]]);
            geometry.caption.y = i16::from_ne_bytes([at[2], at[3]]);
            geometry.text.x = i16::from_ne_bytes([at[4], at[5]]);
            geometry.text.y = i16::from_ne_bytes([at[6], at[7]]);
            let key = Key {
                font_id: words[0] as i32,
                focus,
                ..Key::default()
            };
            Some((
                Self {
                    key,
                    geometry,
                    page,
                },
                caption,
            ))
        }

        /// The place of the caption, if there is room for it.
        fn caption(&self) -> Option<(i16, i16)> {
            let at = &self.geometry.caption;
            (self.geometry.caption_visible != 0).then_some((at.x, at.y))
        }

        /// Record the page below the caption that `caption` draws at its place.
        pub(in crate::app::epub) unsafe fn record(
            &self,
            plan: *mut Plan,
            clip: Rect,
            caption: impl FnOnce((i16, i16)) -> bool,
        ) -> bool {
            let (key, geometry) = (&self.key, &self.geometry);
            let page = target();
            if geometry.text_visible != 0
                && crate::font_sd::control(page.fonts)
                    .face(key.font_id)
                    .is_some()
                && !crate::font_runtime::screen::xp_font_screen_page_pixels(
                    page.fonts,
                    key.font_id,
                    sample(),
                    if key.focus != 0 { 3 } else { 1 },
                )
            {
                // The second capture follows the shallow SD glyph load.
                return true;
            }
            if self.caption().is_some_and(|at| !caption(at)) {
                return false;
            }
            if geometry.text_visible == 0 {
                return true;
            }
            let bytes = slice::from_raw_parts(self.page.cast::<u8>(), self.page.len());
            let left = i32::from(clip.x);
            let top = i32::from(clip.y);
            xp_ui_plan_page_source(
                &mut *plan,
                bytes.as_ptr(),
                bytes.len(),
                key.font_id,
                geometry.text.x.into(),
                geometry.text.y.into(),
                clip,
                Clip {
                    left,
                    top,
                    right: left + i32::from(clip.w),
                    bottom: top + i32::from(clip.h),
                },
                page.glyphs.orientation,
            )
        }
    }
}
