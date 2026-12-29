// SAFETY(unsafe_code): Each table borrows one matching Resources implementation until synchronous submission ends.
//! Erase a painter only until synchronous submission returns.
use core::{ffi::c_void, marker::PhantomData};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::Paint,
    scene::{Command, Rect},
    settings::root::Resources,
};

pub(in crate::app) struct Binding<'a> {
    table: Paint,
    loan: PhantomData<&'a mut ()>,
}

impl<'a> Binding<'a> {
    pub(in crate::app) fn new<R: Resources>(painter: &'a mut R) -> Self {
        // SAFETY: the table and its context are created together. Submission
        // calls the same R on this thread, sequentially, with a live command.
        unsafe extern "C" fn valid<R: Resources>(p: *mut c_void, h: u32, g: u32) -> u8 {
            // SAFETY: The binding keeps the same R live through this call.
            unsafe { &*p.cast::<R>() }.valid(h, g).into()
        }
        unsafe extern "C" fn paint<R: Resources>(
            p: *mut c_void,
            _: *const GlyphTarget,
            c: *const Command,
            clip: Rect,
        ) {
            // SAFETY: Submission lends a live command to the matching exclusive R.
            unsafe { (&mut *p.cast::<R>()).paint(&*c, clip) };
        }
        Self {
            table: Paint {
                context: core::ptr::from_mut(painter).cast(),
                clear: None,
                text: None,
                resource_valid: Some(valid::<R>),
                resource: Some(paint::<R>),
            },
            loan: PhantomData,
        }
    }
}

use crate::app::{
    settings::{NativeHost, NativeMemory},
    App,
};
use core::ffi::CStr;
use xp_ui::{
    scene::Scene,
    settings::root::{Commands, Host},
};

impl Binding<'_> {
    #[inline(always)]
    pub(in crate::app) fn root<'a>(
        self,
        app: &'static App,
        scene: &'a Scene<'_>,
        arena: &'a Commands<NativeMemory>,
        labels: &[&'static CStr; 6],
    ) -> Option<<NativeHost as Host>::Painted<'a>> {
        let used = scene.commands.len();
        let start = arena.pointer();
        let left = usize::from(arena.capacity()).checked_sub(used)?;
        if start.is_null() || scene.commands.as_ptr() != start.cast_const() {
            return None;
        }
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        {
            use crate::app::{settings::painted::recorded::Recorded, startup::replay::menu};
            let spare = (start.wrapping_add(used), menu::root_spare::<Recorded>(left));
            let operands = menu::Operands {
                network: None,
                labels: labels.map(CStr::as_ptr),
            };
            // SAFETY: The checked prefix leaves disjoint spare. The root keeps the
            // arena until withdrawal. Labels are static and callbacks return here.
            unsafe { menu::present(app, scene, operands, spare, &self.table) }
        }
        #[cfg(not(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        )))]
        {
            let _ = (labels, left);
            // SAFETY: The locked root lends its scene and painter only for this call.
            unsafe {
                super::present(
                    app.resources,
                    super::SimpleScreen::SettingsRoot,
                    core::ptr::null(),
                    scene,
                    &self.table,
                    scene.refresh,
                )
            }
        }
    }
}
