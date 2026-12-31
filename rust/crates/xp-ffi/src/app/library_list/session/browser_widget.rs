// SAFETY(unsafe_code): Both browser owners construct the popup once in its final slot.
//! The loop handles input. Rendering borrows the same pinned widget until exit.
use crate::app::{self, buttons, epub::abi::XpEpubPopupInput, App};
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    marker::PhantomPinned,
    mem::MaybeUninit,
    ptr::NonNull,
};

#[repr(C)]
pub(in crate::app) struct Gesture {
    pub x: i16,
    pub y: i16,
    pub touch: bool,
    pub held: bool,
    pub contact: bool,
}

extern "C" {
    fn xp_browser_popup_init(widget: *mut c_void);
    fn xp_browser_popup_destroy(widget: *mut c_void);
    fn xp_browser_popup_show(
        widget: *mut c_void,
        subject: *const u8,
        options: *const *const u8,
        count: i32,
        selected: *mut i32,
    );
    fn xp_browser_gesture() -> Gesture;
    #[cfg(any(
        not(feature = "band-only"),
        all(feature = "display-uc8253", crust_shipping)
    ))]
    fn xp_browser_mask(id: u8, size: u16) -> *const u8;
}

#[repr(transparent)]
pub(in crate::app) struct Widget {
    slot: UnsafeCell<MaybeUninit<[usize; 180]>>,
    _pin: PhantomPinned,
}

impl Widget {
    /// # Safety
    /// Supply a fresh aligned slot in the stationary session. Never move it after init.
    pub(in crate::app) unsafe fn init(slot: *mut Self) {
        // SAFETY: The transparent slot has the size and alignment checked in FilesPhysical.cpp.
        unsafe { xp_browser_popup_init(slot.cast()) }
    }

    pub(in crate::app) fn raw(&self) -> *mut c_void {
        self.slot.get().cast()
    }

    pub(in crate::app) fn active(&self) -> bool {
        let app = app::app().unwrap_or_else(|| crate::abort());
        // SAFETY: The widget is live for this borrow and active is an atomic load.
        unsafe { (app.epub.popup_active)(self.raw()) != 0 }
    }

    /// # Safety
    /// Only the loop task may dispatch this frame, once, to the current widget.
    pub(in crate::app) unsafe fn input<'a>(
        &self,
        app: &'a App,
    ) -> Result<InputFrame<'a>, XpEpubPopupInput> {
        let widget = NonNull::from(&self.slot).cast();
        // SAFETY: The session pins the live popup and its selection cell through dispatch.
        let response = unsafe { app.epub.popup_input(widget) };
        if response.consumed != 0 {
            Err(response)
        } else {
            Ok(InputFrame(app))
        }
    }

    /// # Safety
    /// The loop holds the render lock. Strings have trailing NULs and chosen
    /// remains stationary in this session until the popup is destroyed.
    pub(in crate::app) unsafe fn show(
        &self,
        headline: &[u8],
        options: &[*const u8],
        chosen: &Cell<i32>,
    ) {
        let Ok(count @ 2..=3) = i32::try_from(options.len()) else {
            return;
        };
        // SAFETY: show copies the counted strings and retains only the pinned result cell.
        unsafe {
            xp_browser_popup_show(
                self.raw(),
                headline.as_ptr(),
                options.as_ptr(),
                count,
                chosen.as_ptr(),
            )
        }
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        // SAFETY: Only the initialized owner drops this slot, after both tasks release it.
        unsafe { xp_browser_popup_destroy(self.raw()) }
    }
}

/// A frame left to the list by the popup. Only the loop can obtain one.
pub(in crate::app) struct InputFrame<'a>(&'a App);
impl InputFrame<'_> {
    pub(in crate::app) fn gesture(self, books: bool, ready: bool) -> Gesture {
        let app = self.0;
        let home = app.input.borrow().action() as u8;
        // SAFETY: The loop samples the current swipe by value without advancing input.
        let mut g = unsafe { xp_browser_gesture() };
        g.held = books && buttons::long(buttons::CONFIRM, 1000, home);
        if ready {
            let (mut x, mut y) = (0, 0);
            // SAFETY: The synchronous point probe writes only these two local outputs.
            if unsafe { (app.epub.input_screen_point)(0, &mut x, &mut y) } != 0 {
                g.contact = true;
                g.x = x as i16;
                g.y = y as i16;
            }
        }
        g
    }
}

#[cfg(any(
    not(feature = "band-only"),
    all(feature = "display-uc8253", crust_shipping)
))]
pub(in crate::app) fn numbered_icon(id: u8, size: u16) -> *const u8 {
    // SAFETY: Native code checks both dimensions and returns a static mask or null.
    unsafe { xp_browser_mask(id, size) }
}
