// SAFETY(unsafe_code): The firmware caller supplies both initialized repr(C) outputs under the renderer lock.
/// Sample the current renderer and list theme into the caller's frame.
///
/// # Safety
/// The renderer must be live and stable. F and L must be the C utility facts
/// and Settings layout types respectively. The sampler retains neither.
#[inline(always)]
pub unsafe fn sample<F: Copy, L: Copy>(facts: &mut F, layout: &mut L) {
    const {
        assert!(size_of::<F>() == 96 && align_of::<F>() == 4);
        assert!(size_of::<L>() == 80 && align_of::<L>() == 4);
    }
    let facts = core::ptr::from_mut(facts).cast();
    let layout = core::ptr::from_mut(layout).cast();
    // SAFETY: Exclusive, disjoint outputs with the asserted C layouts.
    unsafe { crust_sys::xp_settings_shell_metrics(facts, layout) };
}
