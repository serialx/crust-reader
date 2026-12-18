//! Buffered controllers repaint both gray planes and restore the BW base.
use super::*;
fn hints(v: &Visit) {
    let flags = boot::image_hints(&v.model.image);
    let blank = abi::Text::from_terminated(b"\0");
    let labels = [
        tr(STR_BACK),
        if flags & 1 != 0 {
            tr(STR_SET_SLEEP_COVER)
        } else {
            blank
        },
        if flags & 2 != 0 {
            abi::Text::from_terminated(b"<\0")
        } else {
            blank
        },
        if flags & 4 != 0 {
            abi::Text::from_terminated(b">\0")
        } else {
            blank
        },
    ];
    unsafe { application::hints::paint(app().resources, &labels, None) }
}
fn fail(v: &mut Visit, id: u16, flags: u8) {
    if !diagnostic::paint(id, flags, Default::default()) {
        v.model.gate.reject();
    }
}
fn planes(absolute: bool, mut draw: impl FnMut(u8) -> bool) -> bool {
    if absolute {
        if !operation(Kind::AbsoluteBase, Refresh::Half as u8, 0) {
            return false;
        }
    } else {
        operation(Kind::GrayBase, Refresh::Half as u8, 0);
    }
    let mut ready = true;
    for pass in [1, 2] {
        if !draw(pass) {
            ready = false;
            break;
        }
        operation(
            if pass == 1 {
                Kind::CopyLsb
            } else {
                Kind::CopyMsb
            },
            0,
            0,
        );
    }
    if ready {
        operation(Kind::GrayDisplay, 0, 0);
    }
    operation(Kind::Mode, 0, 0);
    operation(Kind::Clear, 0, 255);
    ready &= draw(0);
    operation(Kind::Cleanup, 0, 1);
    ready
}
fn codec(v: &Visit) -> bool {
    let Ok(mut size) = probe(v.path.bytes(), false) else {
        return false;
    };
    let gray = size.gray;
    let absolute = size.absolute;
    let mut draw = |pass| {
        if pass != 0 {
            operation(Kind::Clear, 0, if absolute { 255 } else { 0 });
            operation(Kind::Mode, pass, 0);
        }
        if unsafe { images::viewer(v.path.bytes(), &mut size, ViewerOutput::Buffer) }.is_err() {
            return false;
        }
        hints(v);
        true
    };
    if !draw(0) {
        return false;
    }
    if gray {
        return planes(absolute, draw);
    }
    refresh(Refresh::Fast);
    true
}
pub(super) fn show(v: &mut Visit) {
    v.model.gate.publish(true);
    let bounds = unsafe { app().resources.popup_draw(tr(STR_LOADING_POPUP)) };
    unsafe {
        app().resources.popup_progress(bounds, 20);
    }
    if !bmp(v.path.bytes()) {
        operation(Kind::Clear, 0, 255);
        if !codec(v) {
            fail(v, STR_FILE_OPEN_FAILED, 2)
        }
        return;
    }
    let mut file = Bitmap([MaybeUninit::uninit(); 104]);
    let mut size = size();
    match unsafe { file.open(v.path.bytes(), &mut size, true) } {
        0 => {}
        1 => return fail(v, STR_FILE_OPEN_FAILED, 0),
        _ => return fail(v, STR_INVALID_BMP_FILE, 0),
    }
    unsafe {
        app().resources.popup_progress(bounds, 50);
    }
    operation(Kind::Clear, 0, 255);
    let draw = io().draw.unwrap();
    if !unsafe { draw(file.raw(), &size) } {
        return fail(v, STR_FILE_OPEN_FAILED, 1);
    }
    hints(v);
    if !size.gray {
        return refresh(Refresh::Fast);
    }
    let ready = planes(size.absolute, |pass| {
        let rewound = unsafe { (io().rewind)(file.raw()) };
        if pass != 0 {
            if !rewound {
                return false;
            }
            operation(Kind::Clear, 0, if size.absolute { 255 } else { 0 });
            operation(Kind::Mode, pass, 0);
        }
        let ok = rewound && unsafe { draw(file.raw(), &size) };
        if !ok {
            if pass != 0 {
                return false;
            }
            fail(v, STR_FILE_OPEN_FAILED, 5);
        }
        hints(v);
        ok
    });
    if !ready {
        refresh(Refresh::Half)
    }
}
