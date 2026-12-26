// SAFETY(unsafe_code): The render lock protects borrowed C strings until scene recording completes.
//! The viewer records a presentation before releasing the borrowed scene.
use super::{app, Fonts, Labels};
use core::ffi::{c_char, CStr};
use xp_core::i18n::ids::{STR_CANCEL, STR_CONFIRM};
use xp_ui::{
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
    #[inline(never)]
    fn sampled(&mut self, labels: &Labels<'_>, selected: u8) -> Option<Scene<'_>> {
        let mut layout = Layout::default();
        // SAFETY: the render lock pins the input, theme and font owners.
        unsafe { labels.fonts.sample_utility(&mut layout) };
        self.scene(&layout, labels, selected)
    }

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
    let scene = storage.sampled(&labels, selected)?;
    Some(consume(&scene, &values))
}
