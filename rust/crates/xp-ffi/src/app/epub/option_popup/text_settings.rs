//! Text Settings also opens outside the reader, without an EpubSession.
//! Borrow the same live option widget and published row source in either case.
use super::*;
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::Refresh,
};

unsafe fn popup(services: &Resources, live: *mut c_void, source: *const c_void) {
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    let _ = source;
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    {
        let rows = &XP_EPUB_OPTIONS.rows;
        if !source.is_null() && (rows.source)() == source {
            let mut font = 0;
            let count = (rows.unprepared)(live, &mut font);
            if count != 0 {
                prewarm(services, live, font, count);
            }
            unsafe extern "C" fn refresh(_: *const c_void) {
                (crate::app::app().unwrap().resources.refresh)(Refresh::Fast as u8);
            }
            if (rows.submit)(source, live, (rows.selection)(live), refresh) {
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
            },
            &XP_EPUB_OPTIONS,
        );
        (services.refresh)(Refresh::Fast as u8);
    }
}

/// # Safety
/// The render lock pins the live popup or scene, command arena, preview and
/// receipt. The caller owns the installed frame through the synchronous refresh.
/// A replay delivers rows to its consumer without publishing another scene.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_text_present(
    live: *mut c_void,
    source: *const c_void,
    view: *const SceneView,
    paint: *const Paint,
    bands: *mut c_void,
    publish: Option<unsafe extern "C" fn(*mut c_void, *const SceneView)>,
) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    if !live.is_null() {
        popup(app.resources, live, source);
        return true;
    }
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    {
        use crate::app::scene::{xp_native_simple_band_prepare, SimpleScreen};
        let ops = preview::Ops {
            layout: preview::layout,
            record: preview::record,
        };
        if xp_native_simple_band_prepare(
            SimpleScreen::TextSettings,
            core::ptr::from_ref(&ops).cast(),
            core::mem::size_of_val(&ops),
            view,
            paint,
            bands,
        )
        .is_null()
        {
            return false;
        }
        if let Some(publish) = publish {
            publish((*paint).context, view);
            (app.resources.refresh)((*view).refresh);
        }
        return true;
    }
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    {
        let _ = (view, paint, bands, publish);
        false
    }
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod preview {
    use super::*;
    use crate::{
        app::{
            epub::text_preview::{xp_ui_text_preview_geometry, xp_ui_text_preview_pack},
            preview_page::xp_ui_plan_page_source,
        },
        font_registry::Owner,
        ui_plan::Plan,
    };
    use xp_core::{glyph::Clip, i18n::ids};
    use xp_layout::para::Allocator;
    use xp_ui::text_settings::preview::{Geometry, Key};

    #[repr(C)]
    pub(super) struct Sample {
        key: *mut Key,
        geometry: *mut Geometry,
        cached: *mut Key,
        arena: *mut u8,
        size: *mut usize,
        fonts: *const Owner,
        allocator: *const Allocator,
        language: i32,
        label_font: i32,
        padding: i16,
        gap: i16,
        spacing: u8,
        sd: bool,
        prewarm: bool,
    }
    #[repr(C)]
    pub(super) struct Ops {
        pub layout: unsafe extern "C" fn(&mut Sample, Rect) -> *mut u8,
        pub record: unsafe extern "C" fn(
            &Key,
            &Geometry,
            *const u8,
            usize,
            *mut Plan,
            Rect,
            u8,
            *mut c_void,
            unsafe extern "C" fn(*mut c_void) -> bool,
        ) -> bool,
    }

    const _: () = {
        use core::mem::{offset_of, size_of};
        let fields = 7 * size_of::<usize>();
        assert!(size_of::<Sample>() == fields + 16);
        assert!(offset_of!(Sample, language) == fields);
        assert!(offset_of!(Sample, padding) == fields + 8);
        assert!(offset_of!(Sample, prewarm) == fields + 14);
        assert!(size_of::<Ops>() == 2 * size_of::<usize>());
    };

    unsafe fn sample() -> *const core::ffi::c_char {
        crate::app::app()
            .unwrap()
            .resources
            .translate_terminated(ids::STR_FONT_PREVIEW_TEXT)
            .text()
            .data
            .cast()
    }

    pub(super) unsafe extern "C" fn layout(s: &mut Sample, bounds: Rect) -> *mut u8 {
        let height = xp_ui_text_preview_geometry(
            bounds,
            s.padding,
            s.gap,
            s.label_font,
            s.fonts,
            s.spacing,
            s.sd,
            &mut *s.key,
            &mut *s.geometry,
        );
        if (*s.geometry).text_visible == 0 {
            return s.arena;
        }
        let arena = xp_ui_text_preview_pack(
            &*s.key,
            &*s.geometry,
            height,
            s.fonts,
            &*s.allocator,
            sample(),
            s.language,
            s.prewarm,
            &*s.cached,
            s.arena,
            &mut *s.size,
        );
        if !arena.is_null() {
            *s.cached = *s.key;
        }
        arena
    }

    pub(super) unsafe extern "C" fn record(
        key: &Key,
        geometry: &Geometry,
        data: *const u8,
        size: usize,
        plan: *mut Plan,
        clip: Rect,
        orientation: u8,
        ctx: *mut c_void,
        caption: unsafe extern "C" fn(*mut c_void) -> bool,
    ) -> bool {
        if geometry.text_visible != 0 {
            let fonts = crate::app::app()
                .unwrap()
                .resources
                .font_owner
                .get()
                .cast::<Owner>();
            if crate::font_sd::control(fonts).face(key.font_id).is_some()
                && !crate::font_runtime::screen::xp_font_screen_page_pixels(
                    fonts,
                    key.font_id,
                    sample(),
                    if key.focus != 0 { 3 } else { 1 },
                )
            {
                // The second capture follows the shallow SD glyph load.
                return true;
            }
        }
        if !caption(ctx) {
            return false;
        }
        if geometry.text_visible == 0 {
            return true;
        }
        let left = i32::from(clip.x);
        let top = i32::from(clip.y);
        xp_ui_plan_page_source(
            &mut *plan,
            data,
            size,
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
            orientation,
        )
    }
}
