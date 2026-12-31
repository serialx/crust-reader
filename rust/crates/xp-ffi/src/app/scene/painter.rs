// SAFETY(unsafe_code): Each table borrows one matching Resources implementation until synchronous submission ends.
//! Erase a painter only until synchronous submission returns.
// Keep the Settings binding and the target-aware binding at one ABI boundary.
// The Reader host mounts the same loan without a Settings application.
include!("loan.rs");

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
