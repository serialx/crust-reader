use super::*;

// The fixture owns the seed exclusively, and has already accepted its paint.
#[no_mangle]
unsafe extern "C" fn xp_test_usb_event(state: &mut State, event: u8, pressed: u32) -> u8 {
    let app = app().unwrap();
    let drive = Drive {
        app,
        model: ModelCell::new(
            Model {
                state: *state,
                preparing: Preparing::Displayed,
                gate: SceneGate::default(),
            },
            app.runtime,
        ),
        commands: UnsafeCell::new([Command::default(); 6]),
    };
    match event {
        0 => drive.enter(app),
        1 => drive.exit(),
        2 => drive.input(
            app,
            Input {
                pressed,
                ..Input::default()
            },
        ),
        _ => return drive.facts().prevent_sleep,
    }
    app.flush_update();
    *state = drive.model.with(|m| m.state);
    0
}

#[no_mangle]
extern "C" fn xp_test_usb_flush() {
    app().unwrap().flush_update();
}
