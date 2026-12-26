use super::*;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use bands::Loan;
use xp_ui::{
    boot::view,
    ffi::Paint,
    scene::{Arena, Command},
};
#[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
#[derive(Default)]
pub(super) struct Loan;

extern "C" fn valid(_: Raw, h: u32, g: u32) -> u8 {
    u8::from(g == 1 && matches!(h, view::ERROR | view::HINTS | 11))
}
unsafe extern "C" fn resource(
    ctx: Raw,
    _: *const xp_core::glyph::GlyphTarget,
    command: *const Command,
    clip: Rect,
) {
    let services = app().resources;
    let cmd = &*command;
    if cmd.resource == view::ERROR {
        services.draw_text(command, clip, *ctx.cast::<abi::Text>());
    } else {
        let blank = abi::Text::from_terminated(b"\0");
        let labels = [tr(STR_BACK), blank, blank, blank];
        // FIRST_HINT paints just the first physical button after mapping.
        let count = if cmd.resource == 11 { 1 } else { 4 };
        application::hints::paint(services, &labels[..count], Some(clip));
    }
}
#[inline(never)]
pub(super) fn paint(id: u16, flags: u8, loan: Loan) -> bool {
    let mut layout = application::startup::layout(app(), 5);
    layout.flags = flags.into();
    let mut commands = [Command::default(); 3];
    let Ok(mut arena) = Arena::new(&mut commands, &mut [], &mut []) else {
        return false;
    };
    let mut label = tr(id);
    if view::view(&mut arena, &layout, &mut |_, f, s| unsafe {
        app().resources.text_width(label, f, s)
    })
    .is_err()
    {
        return false;
    }
    let mode = Refresh::Half;
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    let mode = if loan.replaying() {
        Refresh::None
    } else {
        mode
    };
    let Ok(scene) = arena.finish(mode, 1) else {
        return false;
    };
    let bindings = Paint {
        context: ptr::from_mut(&mut label).cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid),
        resource: Some(resource),
    };
    let view = application::scene::wire(&scene);
    unsafe {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if resident() {
            return bands::diagnostic(loan, &view, &bindings);
        }
        #[cfg(not(feature = "band-only"))]
        if application::scene::paint(app().resources, &view, &bindings) != 0 {
            if flags & 4 == 0 {
                refresh(Refresh::Half);
            }
            return true;
        }
        false
    }
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(super) fn confirmation(path: &[u8], selection: u8) -> Option<composed::Composed> {
    use application::dialog::replay::frame;
    // SAFETY: the viewer holds the render token and the basename is a suffix of
    // a terminated path. The frame copies all text before these loans expire.
    unsafe {
        let heading = CStr::from_ptr(tr(STR_SET_SLEEP_COVER_CONFIRM).data.cast());
        let body = CStr::from_ptr(split(path).1.as_ptr().cast());
        frame::with_frame(heading, body, selection, |scene, labels| {
            let view = application::scene::wire(scene);
            composed::Composed::confirmation(&view, labels)
        })?
    }
}
