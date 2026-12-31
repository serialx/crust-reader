use super::{abi::XpEpubLeaves, EpubSession};
use xp_ui::reader::input::Services;

#[cfg(not(feature = "app-test"))]
#[repr(C)]
struct QueryContext {
    mapped: *const core::ffi::c_void,
    tilt: *mut crate::hal::tilt::Tilt,
    home: u8,
}

impl EpubSession {
    // Cache only the boot-lifetime table address. Every probe reads live input.
    // Keep the button target visible in the audited bookmark input route.
    #[inline(always)]
    pub(super) fn input_services(&self) -> Services {
        #[cfg(feature = "app-test")]
        return **self
            .input_services
            .get_or_init(|| unsafe { &*(self.leaves.input_services)() });
        #[cfg(not(feature = "app-test"))]
        {
            // Only EPUB substitutes the driver’s single-click decision for a
            // Power release. XTC uses the mapped release and its suppression.
            Services {
                button: Some(button),
                ..mapped(self.input_sources())
            }
        }
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(always)]
    fn input_sources(&self) -> &'static Services {
        // Every button probe uses the cached address. Share the one-time setup.
        self.input_services
            .get()
            .copied()
            .unwrap_or_else(|| self.load_input_sources())
    }

    #[cfg(not(feature = "app-test"))]
    #[cold]
    #[inline(never)]
    fn load_input_sources(&self) -> &'static Services {
        self.input_services
            .get_or_init(|| unsafe { &*(self.leaves.input_sources)() })
    }
}

// Both readers borrow the same boot-lifetime mapped input table. Its callbacks
// expect QueryContext, never the bare mapped-input pointer.
#[cfg(not(feature = "app-test"))]
#[inline(always)]
pub(crate) fn mapped(sources: &'static Services) -> Services {
    Services {
        context: core::ptr::from_ref(sources).cast_mut().cast(),
        button: Some(mapped_button),
        read: Some(read),
        tap: Some(tap),
    }
}

#[cfg(not(feature = "app-test"))]
#[optimize(speed)]
unsafe fn query(context: *mut core::ffi::c_void) -> (&'static Services, QueryContext) {
    let sources = &*context.cast::<Services>();
    (
        sources,
        QueryContext {
            mapped: sources.context,
            tilt: core::ptr::null_mut(),
            home: crate::app::home_action(),
        },
    )
}

#[cfg(not(feature = "app-test"))]
#[optimize(speed)]
unsafe extern "C" fn button(
    context: *mut core::ffi::c_void,
    mask: u32,
    kind: u8,
    threshold: u32,
) -> u8 {
    if mask == xp_ui::model::POWER && kind == xp_ui::reader::input::ButtonQuery::Release as u8 {
        return u8::from(
            crate::app::app().is_some_and(|app| app.input.borrow().power.frame.single),
        );
    }
    mapped_button(context, mask, kind, threshold)
}

#[cfg(not(feature = "app-test"))]
#[inline(always)]
unsafe extern "C" fn mapped_button(
    context: *mut core::ffi::c_void,
    mask: u32,
    kind: u8,
    threshold: u32,
) -> u8 {
    let (sources, query) = query(context);
    use xp_ui::reader::input::{ButtonQuery, Query};
    if mask == xp_ui::model::BACK && super::readings::shared_back() {
        if kind == ButtonQuery::Long as u8 {
            return 0;
        }
        if kind == ButtonQuery::Release as u8 {
            // Ignore the Home mapping for the shared Power hold only.
            let mut hold = QueryContext { home: 1, ..query };
            let elapsed = (sources.read.unwrap())(
                (&mut hold as *mut QueryContext).cast(),
                Query::HeldMs as u8,
            );
            if elapsed >= xp_ui::reader::GO_HOME_MS {
                return 0;
            }
        }
    }
    crate::app::buttons::reader(mask, kind, threshold, query.home)
}

#[cfg(not(feature = "app-test"))]
#[optimize(speed)]
unsafe extern "C" fn read(context: *mut core::ffi::c_void, kind: u8) -> u32 {
    use xp_ui::reader::input::Query;
    let (sources, mut query) = query(context);
    let value = (sources.read.unwrap())((&mut query as *mut QueryContext).cast(), kind);
    match kind {
        x if x == Query::TiltNext as u8 || x == Query::TiltPrev as u8 => u32::from(
            crate::hal::tilt::xp_hal_tilt_take(query.tilt, u8::from(x == Query::TiltPrev as u8)),
        ),
        _ => value,
    }
}

#[cfg(not(feature = "app-test"))]
unsafe extern "C" fn tap(context: *mut core::ffi::c_void, x: *mut i32, y: *mut i32) -> u8 {
    let (sources, mut query) = query(context);
    (sources.tap.unwrap())((&mut query as *mut QueryContext).cast(), x, y)
}

impl XpEpubLeaves {
    pub(crate) unsafe fn held_index(&self, index: u32) -> bool {
        #[cfg(not(feature = "app-test"))]
        let index = crate::app::buttons::slot(index);
        (self.input_pressed)(index) != 0
    }

    // Touch and swipe have priority. Do not probe buttons after either.
    #[inline(never)]
    pub(crate) unsafe fn popup_input(
        &self,
        popup: core::ptr::NonNull<core::ffi::c_void>,
    ) -> super::abi::XpEpubPopupInput {
        let mut input = core::mem::MaybeUninit::uninit();
        let home = crate::app::home_action();
        (self.popup_input)(popup.as_ptr(), home, input.as_mut_ptr());
        #[cfg(not(feature = "app-test"))]
        if input.assume_init_ref().active != 0 && input.assume_init_ref().consumed == 0 {
            // The high bit marks a complete set of button edges, even
            // when no button fired. The active popup then consumes the frame.
            (self.popup_input)(
                popup.as_ptr(),
                0x80 | crate::app::buttons::popup(home),
                input.as_mut_ptr(),
            );
        }
        input.assume_init()
    }

    #[cfg(not(feature = "app-test"))]
    pub(crate) fn back_pressed(&self) -> bool {
        // SAFETY: The boot owner, if installed, is live on the loop task.
        let home = unsafe { crate::app::home_action() };
        crate::app::buttons::reader(xp_ui::model::BACK, 0, 0, home) != 0
    }

    #[cfg(all(not(test), any(not(feature = "app-test"), feature = "chapter-test")))]
    pub(crate) unsafe fn mapping_clear_pressed(&self) -> bool {
        #[cfg(feature = "app-test")]
        let input = *(self.input_services)();
        #[cfg(not(feature = "app-test"))]
        let input = mapped(&*(self.input_sources)());
        input.button.is_some_and(|button| {
            button(
                input.context,
                xp_ui::model::CONFIRM,
                xp_ui::reader::input::ButtonQuery::Long as u8,
                700,
            ) != 0
        })
    }

    #[cfg(not(feature = "app-test"))]
    pub(super) fn nav_swapped(&self) -> bool {
        crate::app::buttons::nav_swapped()
    }

    #[cfg(not(feature = "app-test"))]
    pub(crate) unsafe fn sample_buttons(&self, home: u8, out: &mut xp_ui::model::Input) {
        crate::app::buttons::sample(home, out);
        (self.input_snapshot)(home, out);
    }

    pub(crate) unsafe fn input_facts(&self, out: *mut super::abi::XpEpubInputFacts) {
        #[cfg(feature = "app-test")]
        (self.input_facts)(out);
        #[cfg(not(feature = "app-test"))]
        (self.input_facts)(crate::app::home_action(), out);
    }
    pub(crate) unsafe fn input_snapshot(&self, out: *mut xp_ui::model::Input) {
        #[cfg(feature = "app-test")]
        (self.input_snapshot)(out);
        #[cfg(not(feature = "app-test"))]
        {
            out.write(xp_ui::model::Input::default());
            self.sample_buttons(crate::app::home_action(), &mut *out);
        }
    }
}

impl EpubSession {
    pub(super) fn consume_rejected_input(&self) -> bool {
        if !self.model(|state| state.scene_gate.needs_input()) {
            return false;
        }
        let mut input = xp_ui::model::Input::default();
        // SAFETY: The loop samples the installed input owner outside the model
        // lock. The synchronous call borrows only this initialized output.
        unsafe { self.leaves.input_snapshot(&mut input) };
        let (failed, consume) = self.model(|state| state.scene_gate.consume(&input));
        if failed {
            self.request_update();
            self.cancel_rejected_input(&input);
        }
        consume
    }
}
