//! The activity lends its snapshot and command arena under RenderLock. Only
//! the native list receipt and the published hit bank survive this call.
use core::ffi::{c_char, c_void};
use xp_ui::{
    ffi::{Buffer, SceneView},
    koreader::{abi, Layout, State},
};

#[cfg(not(feature = "app-test"))]
pub(in crate::app) mod replay;

#[repr(C)]
pub(in crate::app) struct View {
    pub(in crate::app) owner: *mut c_void,
    pub(in crate::app) text: unsafe extern "C" fn(*mut c_void, u32) -> *const c_char,
    pub(in crate::app) publish: unsafe extern "C" fn(*mut c_void, *const SceneView),
    pub(in crate::app) icons: [*const u8; 2],
    pub(in crate::app) bands: *mut c_void,
    pub(in crate::app) language: u8,
}

#[no_mangle]
#[inline(never)]
pub(super) unsafe extern "C" fn xp_ui_koreader_view(
    state: *const State,
    layout: *const Layout,
    buffer: *const Buffer,
    scene: *mut SceneView,
    view: *const View,
) -> u8 {
    let replay = state.is_null();
    if !replay && abi::view(state, layout, buffer, scene) == 0 {
        return 0;
    }
    #[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
    if let (Some(scene), Some(view)) = (scene.as_ref(), view.as_ref()) {
        #[cfg(not(feature = "app-test"))]
        if !replay && !view.bands.is_null() {
            replay::Bands::record(view.bands, scene, (*buffer).command_capacity);
        }
        return u8::from(paint::present(view, scene, replay));
    }
    0
}

#[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
pub(super) mod paint {
    use super::{c_char, c_void, SceneView, View};
    #[cfg(not(feature = "app-test"))]
    use crate::app::abi::TerminatedText;
    use crate::app::scene;
    use xp_core::i18n::ids::*;
    use xp_ui::ffi::Paint;

    unsafe extern "C" fn text(view: &View, id: u32) -> *const c_char {
        const KEYS: [u16; 20] = [
            STR_REMOTE_LABEL,
            STR_LOCAL_LABEL,
            STR_APPLY_REMOTE,
            STR_UPLOAD_LOCAL,
            STR_NO_REMOTE_MSG,
            STR_UPLOAD_PROMPT,
            STR_NO_CREDENTIALS_MSG,
            STR_KOREADER_SETUP_HINT,
            STR_UPLOAD_SUCCESS,
            STR_ALREADY_SYNCED,
            STR_SYNC_FAILED_MSG,
            STR_AUTH_SUCCESS,
            STR_ACCOUNT_CREATED,
            STR_SYNC_READY,
            STR_AUTH_FAILED,
            STR_SIGNUP_FAILED,
            STR_KOREADER_SYNC,
            STR_PROGRESS_FOUND,
            STR_KOREADER_AUTH,
            STR_SIGN_UP,
        ];
        match id {
            128..=179 => (view.text)(view.owner, id - 128),
            3..=8 => (view.text)(view.owner, id),
            64..=83 => super::abi::text(view.language, KEYS[(id - 64) as usize].into()),
            _ => core::ptr::null(),
        }
    }

    #[cfg(not(feature = "app-test"))]
    unsafe fn footer(kind: i32) -> [TerminatedText; 4] {
        let resources = crate::app::app().unwrap().resources;
        let mut labels = [TerminatedText::from_cstr(c""); 4];
        labels[0] = resources.translate_terminated(STR_BACK);
        match kind {
            1 | 4 => {
                labels[1] = resources.translate_terminated(STR_SELECT);
                labels[2] = resources.translate_terminated(STR_DIR_UP);
                labels[3] = resources.translate_terminated(STR_DIR_DOWN);
            }
            2 => labels[1] = resources.translate_terminated(STR_UPLOAD),
            3 => labels[1] = resources.translate_terminated(STR_DONE),
            _ => {}
        }
        labels
    }

    unsafe extern "C" fn valid(raw: *mut c_void, id: u32, generation: u32) -> u8 {
        u8::from(
            generation == 1 && (matches!(id, 1 | 2 | 9 | 10) || !text(&*raw.cast(), id).is_null()),
        )
    }

    #[cfg(any(not(feature = "band-only"), feature = "simple-band-compare"))]
    unsafe extern "C" fn draw(
        raw: *mut c_void,
        target: *const xp_core::glyph::GlyphTarget,
        command: *const xp_ui::scene::Command,
        clip: xp_ui::scene::Rect,
    ) {
        use crate::app::{abi::Text, icons, text_paint};
        let c = &*command;
        let view = &*raw.cast::<View>();
        let label = |id| {
            Text::from_terminated(core::ffi::CStr::from_ptr(text(view, id)).to_bytes_with_nul())
        };
        match c.resource {
            // The comparison host captures the header. The pixel oracle omits chrome.
            #[cfg(any(feature = "app-test", feature = "band-only"))]
            1 => {}
            #[cfg(feature = "app-test")]
            2 => {}
            #[cfg(not(any(feature = "app-test", feature = "band-only")))]
            1 => crate::app::header::reader(c.rect, label(c.font as u32), false),
            #[cfg(not(feature = "app-test"))]
            2 => crate::app::app()
                .unwrap()
                .resources
                .draw_footer(&footer(c.font)),
            9 | 10 => {
                let mut g = core::ptr::read(target);
                g.clip = xp_core::glyph::Clip {
                    left: clip.x.into(),
                    top: clip.y.into(),
                    right: i32::from(clip.x) + i32::from(clip.w),
                    bottom: i32::from(clip.y) + i32::from(clip.h),
                };
                icons::key(
                    &mut g,
                    view.icons[(c.resource - 9) as usize],
                    24,
                    c.rect,
                    c.paint != 1,
                );
            }
            id => {
                let value = label(id);
                let mut placed = *c;
                if c.max_lines == 0 && c.align == 1 {
                    let mut page = core::mem::MaybeUninit::uninit();
                    let cache =
                        crate::page_render::direct::xp_native_render_target(page.as_mut_ptr()) != 0;
                    let run = crate::text_run::Run::new(page.assume_init_ref(), cache);
                    let width =
                        run.width_styled(c.font, value.bytes().unwrap_or_default(), c.style);
                    placed.rect.x += ((i32::from(c.rect.w) - width) / 2) as i16;
                }
                text_paint::paint(&placed, clip, value);
            }
        }
    }

    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    mod bands {
        use super::*;
        use xp_ui::scene::Command;

        #[repr(C)]
        pub(super) enum Leaf {
            Title,
            Hints,
            Icon,
            Label,
            Centered,
        }

        #[repr(C)]
        pub(super) struct Labels {
            pub(super) resolve:
                unsafe extern "C" fn(&View, &Command, *mut *const c_char, *mut *const u8) -> Leaf,
            pub(super) delivered: *mut bool,
            pub(super) name: *const c_char,
            pub(super) window: xp_ui::scene::Rect,
            pub(super) previous: u32,
            pub(super) windowed: *mut bool,
            pub(super) header: *const core::ffi::c_void,
        }

        // The list copies non-flash labels before a repeated row loan leaves RenderLock.
        pub(super) unsafe extern "C" fn resolve(
            view: &View,
            c: &Command,
            labels: *mut *const c_char,
            mask: *mut *const u8,
        ) -> Leaf {
            match c.resource {
                1 => {
                    labels.write(text(view, c.font as u32));
                    Leaf::Title
                }
                2 => {
                    labels
                        .cast::<[*const c_char; 4]>()
                        .write(footer(c.font).map(|t| t.text().data.cast()));
                    Leaf::Hints
                }
                9 | 10 => {
                    mask.write(view.icons[(c.resource - 9) as usize]);
                    Leaf::Icon
                }
                id => {
                    labels.write(text(view, id));
                    if c.max_lines == 0 && c.align == 1 {
                        Leaf::Centered
                    } else {
                        Leaf::Label
                    }
                }
            }
        }
    }

    pub(in crate::app) unsafe fn present(view: &View, scene: &SceneView, replay: bool) -> bool {
        #[cfg(not(feature = "app-test"))]
        let Some(app) = crate::app::app() else {
            return false;
        };
        let paint = Paint {
            context: core::ptr::from_ref(view).cast_mut().cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            #[cfg(all(feature = "band-only", not(feature = "simple-band-compare")))]
            resource: None,
            #[cfg(any(not(feature = "band-only"), feature = "simple-band-compare"))]
            resource: Some(draw),
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if !view.bands.is_null() {
            let mut delivered = false;
            let labels = bands::Labels {
                resolve: bands::resolve,
                delivered: if replay {
                    &mut delivered
                } else {
                    core::ptr::null_mut()
                },
                name: core::ptr::null(),
                window: xp_ui::scene::Rect::default(),
                previous: 0,
                windowed: core::ptr::null_mut(),
                header: core::ptr::null(),
            };
            let frame = scene::xp_native_simple_band_prepare(
                scene::SimpleScreen::KoReader,
                core::ptr::from_ref(&labels).cast(),
                core::mem::size_of::<bands::Labels>(),
                scene,
                &paint,
                view.bands,
            );
            if frame.is_null() {
                return delivered;
            }
            (view.publish)(view.owner, scene);
            (app.resources.refresh)(scene.refresh);
            scene::xp_native_simple_band_release(frame);
            return true;
        }
        if replay
            || cfg!(all(
                feature = "band-only",
                not(feature = "simple-band-compare")
            ))
        {
            return false;
        }
        #[cfg(all(feature = "simple-band-compare", target_os = "none"))]
        let painted = {
            // Only the diagnostic presentation borrows a separate header title.
            let header = &*scene.commands.add(1);
            scene::simple_screen(
                app.resources,
                scene::SimpleScreen::KoReader,
                text(view, header.font as u32).cast(),
                scene,
                &paint,
            )
        };
        #[cfg(not(all(feature = "simple-band-compare", target_os = "none")))]
        let painted = scene::paint_current(scene, &paint);
        if painted != 0 {
            (view.publish)(view.owner, scene);
            #[cfg(not(feature = "app-test"))]
            (app.resources.refresh)(scene.refresh);
            return true;
        }
        false
    }
}
