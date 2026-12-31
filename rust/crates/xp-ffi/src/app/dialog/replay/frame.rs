#![forbid(unsafe_code)]
//! The viewer records a presentation before releasing the borrowed scene.
use super::{
    super::{Kind, NativeHost},
    app, Fonts, Labels,
};
use core::ffi::{c_char, CStr};
use xp_core::i18n::ids::{STR_CANCEL, STR_CONFIRM};
use xp_ui::{
    scene::{Arena, Command, Interaction, Scene},
    utility::{owner::Host, view, Feedback, Layout, Screen, State},
};

#[derive(Default)]
pub(super) struct Storage {
    commands: [Command; 10],
    hits: [Interaction; 3],
}

impl Storage {
    // The kept delete question stores the layout alongside this arena.
    // The viewer allocates just the arena, matching the native allocation.
    #[inline(never)]
    fn sampled(
        &mut self,
        host: &NativeHost,
        labels: &Labels<'_>,
        selected: u8,
    ) -> Option<Scene<'_>> {
        self.scene(&host.layout(), labels, selected)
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
    let host = NativeHost {
        app,
        kind: Kind::Confirmation { delete: false },
        painted_selection: core::cell::Cell::new(u8::MAX),
    };
    let values = [
        heading.as_ptr(),
        body.as_ptr(),
        app.resources.translation(STR_CANCEL).text().data.cast(),
        app.resources.translation(STR_CONFIRM).text().data.cast(),
    ];
    let labels = Labels {
        fonts: app.resources,
        values: &values,
    };
    let mut storage = crate::app::stable_owner::initialized(Storage::default)?;
    let scene = storage.sampled(&host, &labels, selected)?;
    Some(consume(&scene, &values))
}
