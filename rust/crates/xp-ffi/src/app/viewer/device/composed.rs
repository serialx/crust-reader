//! One native list frame that the viewer composes for a visitor, a capture or the panel.
//!
//! `ListBandPresentation` keeps popup text, plans and refresh until rows 39 to 41. This
//! owner decides what is below the popups and when the frame dies.
use super::{
    bands::{prepare, raw, Loan, Popup, Prepare},
    pages, physical,
};
use core::{ffi::c_void, mem, ptr, ptr::NonNull};

type Raw = *mut c_void;

/// At most one of `image` and `scene` is set. Neither asks for a white page.
#[repr(C)]
struct Compose {
    image: Raw,
    paint_image: unsafe extern "C" fn(Raw, &physical::GlyphTarget) -> bool,
    release_image: unsafe extern "C" fn(Raw),
    scene: *const xp_ui::ffi::SceneView,
    paint: *const xp_ui::ffi::Paint,
    frame: Raw,
}
#[repr(C)]
struct Lend {
    loan: Loan,
    frame: Raw,
    popups: *mut [Popup; 2],
}

pub(super) struct Composed(NonNull<c_void>);
impl Drop for Composed {
    fn drop(&mut self) {
        unsafe { prepare(Prepare::Drop, self.0.as_ptr()) };
    }
}
impl Composed {
    /// # Safety
    /// `frame` is null or a frame that nobody else owns.
    pub(super) unsafe fn adopt(frame: Raw) -> Option<Self> {
        NonNull::new(frame).map(Self)
    }
    unsafe fn compose(mut request: Compose) -> Option<Self> {
        if !prepare(Prepare::Compose, raw(&mut request)) {
            return None;
        }
        Self::adopt(request.frame)
    }
    /// Takes `image` in every case. Null composes white.
    pub(super) unsafe fn over(image: Raw) -> Option<Self> {
        Self::compose(Compose {
            image,
            paint_image: pages::logical,
            release_image: pages::release,
            scene: ptr::null(),
            paint: ptr::null(),
            frame: ptr::null_mut(),
        })
    }
    /// The scene and its bindings are borrowed for this call only.
    pub(super) unsafe fn scene(
        scene: &xp_ui::ffi::SceneView,
        paint: &xp_ui::ffi::Paint,
    ) -> Option<Self> {
        Self::compose(Compose {
            image: ptr::null_mut(),
            paint_image: pages::logical,
            release_image: pages::release,
            scene,
            paint,
            frame: ptr::null_mut(),
        })
    }
    /// Consume the frame. `popups` are the layers above it. The native frame changes them
    /// when a visitor completes a popup, also if the loan then reports a refusal.
    /// Without layers the frame refuses every popup.
    pub(super) unsafe fn lend(self, popups: Option<&mut [Popup; 2]>, loan: Loan) -> bool {
        let mut request = Lend {
            loan,
            frame: self.0.as_ptr(),
            popups: popups.map_or(ptr::null_mut(), ptr::from_mut),
        };
        // The native call owns the frame from here.
        mem::forget(self);
        prepare(Prepare::Lend, raw(&mut request))
    }
    /// Give the frame to the display. The caller refreshes, then drops it.
    pub(super) unsafe fn show(&self) -> bool {
        prepare(Prepare::Show, self.0.as_ptr())
    }
}
