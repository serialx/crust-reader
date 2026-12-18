use super::SimpleScreen;
use crate::page_render::direct::Target;
use core::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Command, Rect},
};

#[repr(C)]
struct Chrome {
    header: u32,
    footer: u32,
    target: *mut Target,
}

impl Chrome {
    unsafe fn render(&self, scene: &SceneView, bindings: &Paint) -> u8 {
        unsafe { super::render(self.target, scene, bindings) }
    }
}
extern "C" {
    fn xp_native_simple_screen(
        screen: SimpleScreen,
        keyboard_title: *const u8,
        scene: *const SceneView,
        out: *mut Chrome,
    ) -> *mut c_void;
    fn xp_native_simple_chrome(context: *mut c_void, command: *const Command, clip: Rect);
    fn xp_native_simple_release(context: *mut c_void);
    fn xp_native_simple_next_band(context: *mut c_void, prepare_text: bool) -> u8;
}

struct Loan(NonNull<c_void>);
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe { xp_native_simple_release(self.0.as_ptr()) }
    }
}

struct Bindings<'a> {
    source: &'a Paint,
    chrome: Chrome,
    owner: NonNull<c_void>,
}
unsafe extern "C" fn valid(context: *mut c_void, id: u32, generation: u32) -> u8 {
    let frame = unsafe { &*context.cast::<Bindings<'_>>() };
    frame.source.resource_valid.map_or(0, |valid| unsafe {
        valid(frame.source.context, id, generation)
    })
}
unsafe extern "C" fn resource(
    context: *mut c_void,
    target: *const GlyphTarget,
    command: *const Command,
    clip: Rect,
) {
    let frame = unsafe { &*context.cast::<Bindings<'_>>() };
    let id = unsafe { (*command).resource };
    if id == frame.chrome.header || id == frame.chrome.footer {
        unsafe { xp_native_simple_chrome(frame.owner.as_ptr(), command, clip) };
    } else if let Some(paint) = frame.source.resource {
        unsafe { paint(frame.source.context, target, command, clip) };
    }
}

// A declined capture must unwind this frame before the caller enters the buffered painter.
#[inline(never)]
pub(super) unsafe fn try_paint(
    screen: SimpleScreen,
    keyboard_title: *const u8,
    scene: &SceneView,
    source: &Paint,
) -> Option<u8> {
    let mut chrome = MaybeUninit::uninit();
    let loan = Loan(NonNull::new(unsafe {
        xp_native_simple_screen(screen, keyboard_title, scene, chrome.as_mut_ptr())
    })?);
    let mut frame = Bindings {
        source,
        owner: loan.0,
        chrome: unsafe { chrome.assume_init() },
    };
    let bindings = Paint {
        context: (&mut frame as *mut Bindings<'_>).cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid),
        resource: Some(resource),
    };
    let result = unsafe { frame.chrome.render(scene, &bindings) };
    if result != 0
        && unsafe { xp_native_simple_next_band(loan.0.as_ptr(), true) } != 0
        && unsafe { frame.chrome.render(scene, &bindings) } != 0
    {
        while unsafe { xp_native_simple_next_band(loan.0.as_ptr(), false) } != 0 {
            if unsafe { frame.chrome.render(scene, &bindings) } == 0 {
                break;
            }
        }
    }
    Some(result)
}
