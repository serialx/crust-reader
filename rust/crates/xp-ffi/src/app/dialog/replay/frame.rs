//! The viewer keeps the native presentation but only borrows its source scene.
use super::{app, Fonts, Labels};
use core::{
    ffi::{c_char, c_void, CStr},
    ptr,
};
use xp_core::i18n::ids::{STR_CANCEL, STR_CONFIRM};
use xp_ui::{
    ffi::SceneView,
    scene::{Arena, Command, Interaction, Scene},
    utility::{view, Feedback, Layout, Screen, State},
};

pub(super) struct Storage {
    commands: [Command; 10],
    hits: [Interaction; 3],
}

impl Storage {
    // The kept delete question stores the layout alongside this arena.
    // The viewer allocates just the arena, matching the native allocation.
    pub(super) fn scene(
        &mut self,
        layout: &Layout,
        labels: &Labels<'_>,
        selected: u8,
    ) -> Option<Scene<'_>> {
        let mut arena = Arena::new(&mut self.commands, &mut [], &mut self.hits).ok()?;
        let state = State {
            kind: Screen::Confirmation as u8,
            selected,
            ..State::default()
        };
        let (_, refresh) = view(
            &mut arena,
            &state,
            layout,
            &mut Fonts(labels.fonts),
            labels,
            Feedback::default(),
        )
        .ok()?;
        arena.finish(refresh, 1).ok()
    }
}

#[cfg(not(test))]
extern "C" {
    fn xp_confirmation_freeze(scene: &SceneView, labels: &[*const c_char; 4]) -> *mut c_void;
}

pub(in crate::app) fn with_frame<R>(
    heading: &CStr,
    body: &CStr,
    selected: u8,
    consume: impl FnOnce(&xp_ui::scene::Scene<'_>, &[*const c_char; 4]) -> R,
) -> Option<R> {
    let app = app()?;
    let resources = app.resources;
    // SAFETY: the viewer holds the render lock. Translations are terminated
    // and remain live until the synchronous presentation has copied them.
    let values = unsafe {
        [
            heading.as_ptr(),
            body.as_ptr(),
            resources.translate(STR_CANCEL).data.cast(),
            resources.translate(STR_CONFIRM).data.cast(),
        ]
    };
    let labels = Labels {
        fonts: resources,
        values: &values,
    };
    // SAFETY: all command and interaction fields admit zero. Only the arena
    // can lend them, and the storage lives through the freeze call.
    let mut storage =
        unsafe { crate::app::stable_owner::allocate(|p: *mut Storage| p.write_bytes(0, 1))? };
    let mut layout = Layout::default();
    // SAFETY: the render lock pins the input, theme and font owners.
    unsafe { resources.sample_utility(&mut layout) };
    let scene = storage.scene(&layout, &labels, selected)?;
    Some(consume(&scene, &values))
}

#[cfg(not(test))]
/// # Safety
/// The caller holds the render lock and supplies terminated strings. It
/// adopts the returned ListBandPresentation once, unless the result is null.
pub(in crate::app) unsafe fn viewer(
    heading: *const u8,
    body: *const u8,
    selected: u8,
) -> *mut c_void {
    if heading.is_null() || body.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: both labels are terminated for the duration of the viewer loan.
    let (heading, body) = unsafe { (CStr::from_ptr(heading.cast()), CStr::from_ptr(body.cast())) };
    with_frame(heading, body, selected, |scene, labels| {
        let borrowed = SceneView {
            commands: scene.commands.as_ptr(),
            text: ptr::null(),
            interactions: scene.interactions.as_ptr(),
            generation: scene.generation,
            command_count: scene.commands.len() as u16,
            text_len: 0,
            interaction_count: scene.interactions.len() as u16,
            refresh: scene.refresh as u8,
            reserved: 0,
        };
        // SAFETY: the drawing adapter borrows only initialized prefixes and
        // copies labels and commands before returning the owner.
        unsafe { xp_confirmation_freeze(&borrowed, labels) }
    })
    .unwrap_or(ptr::null_mut())
}

/// Compatibility for SimpleScreenPresentation.cpp's heading branch.
///
/// # Safety
/// Same render token, label lifetime and single-owner contract as viewer.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn xp_app_confirmation_frame(
    heading: *const u8,
    body: *const u8,
    selected: u8,
) -> *mut c_void {
    // SAFETY: the native adapter forwards the same two labels under the lock.
    unsafe { viewer(heading, body, selected) }
}
