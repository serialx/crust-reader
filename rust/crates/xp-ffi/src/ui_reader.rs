//! Shared reader-family exports. Policy and wire layouts live in xp-ui.
#[cfg(not(crust_shipping))]
use xp_ui::reader::Progress;
use xp_ui::reader::{self, Session};

/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_session_note(
    state: *mut Session,
    forward: u8,
    succeeded: u8,
) {
    if let Some(state) = state.as_mut() {
        state.note(forward != 0, succeeded != 0);
    }
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_session_render(
    state: *mut Session,
    now: u32,
    epoch: i64,
    progress: i32,
) {
    if let Some(state) = state.as_mut() {
        state.render(now, epoch, progress);
    }
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_session_worthy(state: *const Session) -> u8 {
    u8::from(state.as_ref().is_some_and(Session::worthy))
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_progress_encode(
    spine: i32,
    page: i32,
    count: i32,
    has_offset: u8,
    offset: u32,
    out: *mut u8,
) -> u32 {
    let Some(out) = out.cast::<[u8; 10]>().as_mut() else {
        return 0;
    };
    reader::progress_encode(spine, page, count, (has_offset != 0).then_some(offset), out)
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_progress_decode(
    data: *const u8,
    len: u32,
    out: *mut Progress,
) -> u8 {
    if data.is_null() || out.is_null() || !matches!(len, 4 | 6 | 10) {
        return 0;
    }
    let Some((progress, stale)) =
        reader::progress_decode(core::slice::from_raw_parts(data, len as usize))
    else {
        return 0;
    };
    out.write(progress);
    if stale {
        2
    } else {
        1
    }
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[no_mangle]
#[inline(never)]
pub extern "C" fn xp_ui_reader_remote_allowed(shown: u8, rendering: u8, input_over_page: u8) -> u8 {
    u8::from(reader::remote_allowed(
        shown != 0,
        rendering != 0,
        input_over_page != 0,
    ))
}
/// # Safety
/// Non-null pointers must be aligned, valid for the declared reader-family wire
/// value or buffer, and exclusively borrowed for mutations during this call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_refresh(remaining: *mut i32, frequency: i32) -> u8 {
    let Some(remaining) = remaining.as_mut() else {
        return 0;
    };
    u8::from(reader::refresh(remaining, frequency))
}

#[cfg(not(crust_shipping))]
pub(crate) mod progress {
    use core::ffi::c_void;
    use xp_ui::reader::{self, ProgressStatus, ProgressWriter};

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ProgressIo {
        pub context: *mut c_void,
        pub open_temp: Option<unsafe extern "C" fn(*mut c_void) -> u8>,
        pub write_temp: Option<unsafe extern "C" fn(*mut c_void, *const u8, u32) -> u32>,
        pub flush_temp: Option<unsafe extern "C" fn(*mut c_void)>,
        pub close_temp: Option<unsafe extern "C" fn(*mut c_void)>,
        pub remove_final: Option<unsafe extern "C" fn(*mut c_void)>,
        pub rename_temp: Option<unsafe extern "C" fn(*mut c_void) -> u8>,
    }

    const _: () = {
        use core::mem::{align_of, offset_of, size_of};
        assert!(size_of::<ProgressIo>() == 7 * size_of::<usize>());
        assert!(align_of::<ProgressIo>() == align_of::<usize>());
        assert!(offset_of!(ProgressIo, context) == 0);
        assert!(offset_of!(ProgressIo, open_temp) == size_of::<usize>());
        assert!(offset_of!(ProgressIo, write_temp) == 2 * size_of::<usize>());
        assert!(offset_of!(ProgressIo, flush_temp) == 3 * size_of::<usize>());
        assert!(offset_of!(ProgressIo, close_temp) == 4 * size_of::<usize>());
        assert!(offset_of!(ProgressIo, remove_final) == 5 * size_of::<usize>());
        assert!(offset_of!(ProgressIo, rename_temp) == 6 * size_of::<usize>());
    };

    struct Legacy {
        io: ProgressIo,
        data: *const u8,
        len: u32,
    }

    impl ProgressWriter for Legacy {
        fn byte_count(&self) -> u32 {
            self.len
        }
        fn open_temp(&mut self) -> bool {
            // SAFETY: The validated host descriptor owns the context throughout open.
            unsafe { (self.io.open_temp.unwrap())(self.io.context) != 0 }
        }
        fn write_temp(&mut self) -> u32 {
            // SAFETY: The caller lends len bytes until this synchronous write returns.
            unsafe { (self.io.write_temp.unwrap())(self.io.context, self.data, self.len) }
        }
        fn flush_temp(&mut self) {
            // SAFETY: The host temporary handle is open during flush.
            unsafe { (self.io.flush_temp.unwrap())(self.io.context) }
        }
        fn close_temp(&mut self) {
            // SAFETY: The host closes the handle once after a full write.
            unsafe { (self.io.close_temp.unwrap())(self.io.context) }
        }
        fn remove_final(&mut self) {
            // SAFETY: The host context still owns the destination path.
            unsafe { (self.io.remove_final.unwrap())(self.io.context) }
        }
        fn rename_temp(&mut self) -> bool {
            // SAFETY: The host retains both paths through the final rename.
            unsafe { (self.io.rename_temp.unwrap())(self.io.context) != 0 }
        }
    }

    /// # Safety
    /// All callbacks borrow a live context and data for the duration of this call.
    pub(crate) unsafe fn write(io: ProgressIo, data: *const u8, len: u32) -> (ProgressStatus, u32) {
        if io.open_temp.is_none()
            || io.write_temp.is_none()
            || io.flush_temp.is_none()
            || io.close_temp.is_none()
            || io.remove_final.is_none()
            || io.rename_temp.is_none()
            || (len != 0 && data.is_null())
        {
            return (ProgressStatus::Invalid, 0);
        }
        reader::write_progress(&mut Legacy { io, data, len })
    }
}

/// # Safety
/// Services and byte ranges follow xp_ui_reader.h; written must be writable and
/// callbacks must neither retain bytes nor reenter this operation.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_write_progress(
    io: *const progress::ProgressIo,
    data: *const u8,
    len: u32,
    written: *mut u32,
) -> u8 {
    if written.is_null() {
        return reader::ProgressStatus::Invalid as u8;
    }
    written.write(0);
    let Some(io) = io.as_ref().copied() else {
        return reader::ProgressStatus::Invalid as u8;
    };
    // SAFETY: The host lends the descriptor and input byte range for this call.
    let (status, count) = unsafe { progress::write(io, data, len) };
    written.write(count);
    status as u8
}
/// # Safety
/// positions points to three readable records; out points to thirteen writable
/// bytes. The ranges must not overlap and are borrowed only for this call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_links_encode(
    positions: *const reader::LinkPosition,
    depth: u8,
    out: *mut u8,
) -> u32 {
    let (Some(positions), Some(out)) = (
        positions.cast::<[reader::LinkPosition; 3]>().as_ref(),
        out.cast::<[u8; 13]>().as_mut(),
    ) else {
        return 0;
    };
    reader::links_encode(positions, depth, out)
}
/// # Safety
/// data points to len readable bytes and positions to three writable records;
/// ranges must not overlap and remain borrowed for this call only.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_links_decode(
    data: *const u8,
    len: u32,
    spine_count: i32,
    positions: *mut reader::LinkPosition,
) -> u8 {
    if data.is_null() || len > 13 {
        return 0;
    }
    let Some(positions) = positions.cast::<[reader::LinkPosition; 3]>().as_mut() else {
        return 0;
    };
    reader::links_decode(
        core::slice::from_raw_parts(data, len as usize),
        spine_count,
        positions,
    )
}

#[cfg(feature = "app-test")]
use xp_ui::model::ListState;
#[cfg(not(crust_shipping))]
use xp_ui::reader::input;
/// # Safety
/// Reader-family input callbacks and pointers obey xp_ui_reader.h and remain valid for the call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_buttons(
    services: *const input::Services,
    config: *const input::Config,
) -> input::Turn {
    let (Some(services), Some(config)) = (services.as_ref(), config.as_ref()) else {
        return input::Turn::default();
    };
    input::buttons(*services, *config)
}
/// # Safety
/// Reader-family input callbacks and pointers obey xp_ui_reader.h and remain valid for the call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_touch(
    services: *const input::Services,
    config: *const input::Config,
    width: i32,
    height: i32,
    rtl: u8,
) -> input::Turn {
    let (Some(services), Some(config)) = (services.as_ref(), config.as_ref()) else {
        return input::Turn::default();
    };
    input::touch(*services, *config, width, height, rtl != 0)
}
/// # Safety
/// Reader-family input callbacks and pointers obey xp_ui_reader.h and remain valid for the call.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_menu_gesture(
    services: *const input::Services,
    gesture: u8,
    width: i32,
    height: i32,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    u8::from(input::menu(*services, gesture, width, height))
}
/// # Safety
/// Reader-family input callbacks and pointers obey xp_ui_reader.h and remain valid for the call.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_back(
    services: *const input::Services,
    short_browser: u8,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    input::back(*services, short_browser != 0)
}
/// # Safety
/// Non-null state points to an exclusively borrowed valid ListState for this call.
// Retired native ABI, retained only for historical host oracles.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_toolbar_nav_reset(state: *mut ListState) {
    if let Some(state) = state.as_mut() {
        input::toolbar_reset(state)
    }
}
/// # Safety
/// Non-null state points to a readable valid ListState for this call.
// Retired native ABI, retained only for historical host oracles.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_toolbar_page_rows(state: *const ListState) -> i32 {
    state.as_ref().map_or(0, input::toolbar_page_rows)
}
/// # Safety
/// Non-null state points to an exclusively borrowed valid ListState for this call.
// Retired native ABI, retained only for historical host oracles.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_toolbar_scroll(
    state: *mut ListState,
    delta: i32,
    count: i32,
) -> u8 {
    state
        .as_mut()
        .map_or(0, |s| u8::from(input::toolbar_scroll(s, delta, count)))
}

/// # Safety
/// Non-null states are valid, aligned, disjoint, and exclusively borrowed for this call.
// Retired native ABI, retained only for historical host oracles.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_reader_toolbar_nav_publish(
    state: *mut ListState,
    painted: *const ListState,
) {
    if state.is_null() || painted.is_null() {
        return;
    }
    debug_assert!((state as usize).abs_diff(painted as usize) >= core::mem::size_of::<ListState>());
    input::toolbar_publish(&mut *state, &*painted);
}

#[cfg(feature = "app-test")]
mod base_oracle {
    use xp_ui::reader::base;
    /// # Safety
    /// Services obey the reader-family synchronous resource callback contract.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_run(
        services: *const base::Services,
        operation: u8,
        a: u8,
        b: u8,
    ) -> u8 {
        let Some(s) = services.as_ref() else { return 0 };
        base::run(
            *s,
            crate::app::XtcEffects::new(s),
            operation,
            a != 0,
            b != 0,
            || {
                (s.command.unwrap())(
                    s.context,
                    base::Command::EnsureFonts as u8,
                    0,
                    0,
                    core::ptr::null_mut(),
                );
            },
        )
    }
    /// # Safety
    /// Non-null model is valid and exclusively borrowed for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_init(
        model: *mut base::Model,
        fast: u8,
        frequency_setting: u8,
    ) {
        if let Some(model) = model.as_mut() {
            *model = base::Model::new(
                fast != 0,
                crate::settings::xp_setting_refresh(frequency_setting),
            );
        }
    }
    /// # Safety
    /// Non-null model is valid and readable for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_model_read(
        model: *const base::Model,
        field: u8,
    ) -> u32 {
        model.as_ref().map_or(0, |model| model.read(field))
    }
    /// # Safety
    /// Non-null model is valid and exclusively borrowed for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_model_write(
        model: *mut base::Model,
        field: u8,
        value: u32,
    ) {
        if let Some(model) = model.as_mut() {
            model.write(field, value);
        }
    }
    /// # Safety
    /// Non-null models are valid, disjoint and exclusively borrowed for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_begin_render(
        model: *mut base::Model,
        frame: *mut base::Model,
    ) {
        if model.is_null() || frame.is_null() {
            return;
        }
        debug_assert!(
            (model as usize).abs_diff(frame as usize) >= core::mem::size_of::<base::Model>()
        );
        frame.write((*model).begin_render());
    }
    /// # Safety
    /// Non-null models are valid, disjoint and exclusively borrowed for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_publish(
        model: *mut base::Model,
        frame: *const base::Model,
    ) {
        if model.is_null() || frame.is_null() {
            return;
        }
        debug_assert!(
            (model as usize).abs_diff(frame as usize) >= core::mem::size_of::<base::Model>()
        );
        (*model).publish(&*frame);
    }
    /// # Safety
    /// Non-null model is valid and exclusively borrowed for this POD-only call.
    #[no_mangle]
    #[inline(never)]
    pub unsafe extern "C" fn xp_ui_reader_base_force_refresh(model: *mut base::Model) {
        if let Some(model) = model.as_mut() {
            model.force_refresh();
        }
    }
}
