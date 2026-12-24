use super::abi;
use xp_ui::ffi::{Paint, SceneView};

/// The render lock keeps the current target and resource bindings live for this call.
pub(super) unsafe fn paint(
    _services: &abi::Resources,
    scene: *const SceneView,
    resources: *const Paint,
) -> u8 {
    // Historical owner fixtures observe scene publication through their frozen adapter.
    #[cfg(any(test, feature = "app-test"))]
    return unsafe { (_services.paint_scene)(scene, resources) };
    #[cfg(not(any(test, feature = "app-test")))]
    unsafe {
        paint_current(scene, resources)
    }
}

// Each shape borrows just the current strip. Release it before the next font call.
#[inline(never)]
pub(super) unsafe fn shape(cmd: &xp_ui::scene::Command) {
    use core::mem::MaybeUninit;
    let mut target = MaybeUninit::uninit();
    let cache = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_ref();
    let g = &target.glyphs;
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    if let Some(plan) = (crate::app::text_paint::XP_APP_TEXT_FACTS.plan)(target.native)
        .cast::<crate::ui_plan::Plan>()
        .as_mut()
    {
        crate::ui_plan::xp_ui_plan_shape(plan, cmd, g.clip, g.orientation);
        return;
    }
    if g.buffer.is_null()
        || (cfg!(feature = "band-only") && g.strip == 0)
        || (cache && crate::font_runtime::scanning(target.fonts) != 0)
    {
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    if let Some(mut strip) = xp_core::strip::Strip::new(core::ptr::read(g), bytes) {
        xp_ui::draw::geometry(&mut strip, cmd);
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum SimpleScreen {
    Keyboard,
    SettingsRoot,
    NetworkModes,
    Dialog,
    Wifi,
    Qr,
    Percent,
    ReaderList,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    Message,
    Splash = 9,
    Crash,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    KoReader,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    TextSettings,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    Viewer = 13,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    PaintedList = 14,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    XtcError,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    XtcChapters,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    Details,
    Transfer = 18,
    Update = 19,
}
pub(super) struct Painted<'a> {
    _scene: core::marker::PhantomData<&'a xp_ui::scene::Scene<'a>>,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    native: Option<core::ptr::NonNull<core::ffi::c_void>>,
}

// Files and Text Settings also record resident lists in the comparison build.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
extern "C" {
    pub(super) fn xp_native_simple_band_prepare(
        screen: SimpleScreen,
        value: *const u8,
        length: usize,
        view: *const SceneView,
        resources: *const Paint,
        keyboard: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    pub(super) fn xp_native_simple_band_release(owner: *mut core::ffi::c_void);
}

impl Painted<'_> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    pub(super) fn uses_bands(&self) -> bool {
        self.native.is_some()
    }
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(super) fn forget_command_source((commands, count): (*const xp_ui::scene::Command, usize)) {
    extern "C" {
        fn xp_native_menu_forget(commands: *const xp_ui::scene::Command, count: usize);
    }
    unsafe { xp_native_menu_forget(commands, count) };
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl Drop for Painted<'_> {
    fn drop(&mut self) {
        if let Some(native) = self.native {
            unsafe { xp_native_simple_band_release(native.as_ptr()) }
        }
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline(always)]
pub(super) unsafe fn try_bands<'a>(
    _scene: &xp_ui::scene::Scene<'a>,
    screen: SimpleScreen,
    value: *const u8,
    length: usize,
    view: &SceneView,
    resources: &Paint,
) -> Option<Painted<'a>> {
    unsafe {
        try_bands_with_owner(
            _scene,
            screen,
            value,
            length,
            view,
            resources,
            core::ptr::null_mut(),
        )
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline(always)]
pub(super) unsafe fn try_bands_with_owner<'a>(
    _scene: &xp_ui::scene::Scene<'a>,
    screen: SimpleScreen,
    value: *const u8,
    length: usize,
    view: &SceneView,
    resources: &Paint,
    owner: *mut core::ffi::c_void,
) -> Option<Painted<'a>> {
    let native = core::ptr::NonNull::new(unsafe {
        xp_native_simple_band_prepare(screen, value, length, view, resources, owner)
    })?;
    Some(Painted {
        _scene: core::marker::PhantomData,
        native: Some(native),
    })
}

impl Painted<'_> {
    pub(super) fn buffered() -> Self {
        Self {
            _scene: core::marker::PhantomData,
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            native: None,
        }
    }
}

/// The prepared native leaves own their pixels. Only the scene arrays are borrowed by the driver.
#[inline(always)]
pub(super) unsafe fn present<'a>(
    services: &abi::Resources,
    screen: SimpleScreen,
    title: *const u8,
    scene: &'a xp_ui::scene::Scene<'_>,
    resources: &Paint,
    _refresh: xp_ui::scene::Refresh,
) -> Option<Painted<'a>> {
    present_with_owner(
        services,
        screen,
        title,
        scene,
        resources,
        _refresh,
        core::ptr::null_mut(),
    )
}

#[inline(always)]
pub(super) unsafe fn present_with_owner<'a>(
    services: &abi::Resources,
    screen: SimpleScreen,
    title: *const u8,
    scene: &'a xp_ui::scene::Scene<'_>,
    resources: &Paint,
    _refresh: xp_ui::scene::Refresh,
    _keyboard: *mut core::ffi::c_void,
) -> Option<Painted<'a>> {
    let view = wire(scene);
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    if _refresh != xp_ui::scene::Refresh::None {
        if let Some(native) = core::ptr::NonNull::new(unsafe {
            if matches!(screen, SimpleScreen::SettingsRoot) {
                prepare_settings(title, &view, resources)
            } else {
                xp_native_simple_band_prepare(screen, title, 0, &view, resources, _keyboard)
            }
        }) {
            return Some(Painted {
                _scene: core::marker::PhantomData,
                native: Some(native),
            });
        }
        #[cfg(feature = "band-only")]
        if matches!(screen, SimpleScreen::Splash | SimpleScreen::Crash) {
            return None;
        }
    }
    (unsafe { simple_screen(services, screen, title, &view, resources) } != 0)
        .then(Painted::buffered)
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline(never)]
unsafe fn prepare_settings(
    title: *const u8,
    view: &SceneView,
    resources: &Paint,
) -> *mut core::ffi::c_void {
    let mut tail = unsafe { super::settings::command_tail(view) };
    let record = tail.as_mut().map_or(core::ptr::null_mut(), |tail| {
        core::ptr::from_mut(tail).cast()
    });
    unsafe {
        xp_native_simple_band_prepare(
            SimpleScreen::SettingsRoot,
            title,
            0,
            view,
            resources,
            record,
        )
    }
}

/// Each owner keeps the scene, text and native resources alive until painting returns.
#[inline(always)]
pub(super) unsafe fn simple_screen(
    services: &abi::Resources,
    screen: SimpleScreen,
    keyboard_title: *const u8,
    scene: &SceneView,
    resources: &Paint,
) -> u8 {
    #[cfg(all(
        feature = "simple-band-compare",
        any(
            all(feature = "display-uc8253", target_os = "none"),
            feature = "app-test"
        )
    ))]
    if let Some(result) = unsafe { simple::try_paint(screen, keyboard_title, scene, resources) } {
        return result;
    }
    #[cfg(not(all(
        feature = "simple-band-compare",
        any(
            all(feature = "display-uc8253", target_os = "none"),
            feature = "app-test"
        )
    )))]
    let _ = (screen, keyboard_title);
    unsafe { paint(services, scene, resources) }
}

/// # Safety
/// The current renderer, scene and resources obey the synchronous scene loan contract.
pub(crate) unsafe fn paint_current(scene: *const SceneView, resources: *const Paint) -> u8 {
    let mut target = core::mem::MaybeUninit::uninit();
    unsafe { render(target.as_mut_ptr(), scene, resources) }
}

#[inline(always)]
unsafe fn render(
    target: *mut crate::page_render::direct::Target,
    scene: *const SceneView,
    resources: *const Paint,
) -> u8 {
    let cache = crate::page_render::direct::xp_native_render_target(target) != 0;
    let target = &mut *target;
    if cache && !target.fonts.is_null() {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
    }
    let paint = Paint {
        context: target.native,
        clear: Some(clear),
        text: Some(text),
        resource_valid: None,
        resource: None,
    };
    xp_ui::ffi::render(scene, &target.glyphs, &paint, resources)
}

// render validates the writable extent and all scene resources before dispatch.
unsafe extern "C" fn clear(
    _native: *mut core::ffi::c_void,
    target: *const xp_core::glyph::GlyphTarget,
) {
    let t = &*target;
    if t.strip == 0 {
        #[cfg(all(
            feature = "display-uc8253",
            any(target_os = "none", feature = "simple-band-compare")
        ))]
        if let Some(plan) = (super::text_paint::XP_APP_TEXT_FACTS.plan)(_native)
            .cast::<crate::ui_plan::Plan>()
            .as_mut()
        {
            crate::ui_plan::xp_ui_plan_clear(plan, 0xff);
            return;
        }
        #[cfg(target_os = "none")]
        (super::text_paint::XP_APP_TEXT_FACTS.begin_clear)(_native);
    }
    t.buffer.write_bytes(0xff, (t.stride * t.rows) as usize);
}

unsafe extern "C" fn text(
    _: *mut core::ffi::c_void,
    _: *const xp_core::glyph::GlyphTarget,
    _command: *const xp_ui::scene::Command,
    _clip: xp_ui::scene::Rect,
    _label: *const core::ffi::c_char,
) {
    #[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
    super::text_paint::paint(
        &*_command,
        _clip,
        abi::Text {
            data: _label.cast(),
            len: usize::from((*_command).text_len),
        },
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// Same synchronous scene loans as paint_current.
pub unsafe extern "C" fn xp_app_test_scene_paint(
    scene: *const SceneView,
    resources: *const Paint,
) -> u8 {
    unsafe { paint_current(scene, resources) }
}

#[cfg(all(feature = "app-test", feature = "simple-band-compare"))]
#[no_mangle]
/// # Safety
/// All pointers must refer to the same live owner for the entire synchronous paint.
pub unsafe extern "C" fn xp_app_test_simple_screen(
    services: *const abi::Resources,
    screen: u8,
    title: *const u8,
    scene: *const SceneView,
    resources: *const Paint,
) -> u8 {
    let screen = match screen {
        0 => SimpleScreen::Keyboard,
        1 => SimpleScreen::SettingsRoot,
        2 => SimpleScreen::NetworkModes,
        3 => SimpleScreen::Dialog,
        9 => SimpleScreen::Splash,
        10 => SimpleScreen::Crash,
        _ => return 0,
    };
    unsafe { simple_screen(&*services, screen, title, &*scene, &*resources) }
}

#[cfg(all(
    feature = "simple-band-compare",
    any(
        all(feature = "display-uc8253", target_os = "none"),
        feature = "app-test"
    )
))]
mod simple;

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod list;
// The comparison build keeps no screen of these. No owner ends its hold early yet.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
#[allow(dead_code)]
pub(super) mod kept;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
#[cfg_attr(feature = "simple-band-compare", allow(dead_code))]
pub(super) mod kept_list;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod overlay;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod shown;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(super) mod slot;

pub(super) fn wire(scene: &xp_ui::scene::Scene<'_>) -> SceneView {
    SceneView {
        commands: scene.commands.as_ptr(),
        text: scene.text.as_ptr(),
        interactions: scene.interactions.as_ptr(),
        generation: scene.generation,
        command_count: scene.commands.len() as u16,
        text_len: scene.text.len() as u16,
        interaction_count: scene.interactions.len() as u16,
        refresh: scene.refresh as u8,
        reserved: 0,
    }
}

/// The recorder and the layers of the Rust list frame against the native frame.
#[cfg(all(
    feature = "app-test",
    feature = "simple-band-compare",
    feature = "display-uc8253"
))]
#[allow(dead_code)]
mod list {
    #[path = "../../../test_support/list_frame.rs"]
    mod frame;
    pub(in crate::app) mod layers;
    mod record;
}
