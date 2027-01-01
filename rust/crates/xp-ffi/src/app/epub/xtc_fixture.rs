// SAFETY(unsafe_code): The host lifecycle oracle lends its XTC services, paths and temporary writer through each synchronous progress save.
//! Compatibility bridge for the frozen native lifecycle oracle.
use crate::ui_reader::progress::{self, ProgressIo};
use core::{
    ffi::{c_char, c_void},
    mem::MaybeUninit,
    ptr,
};
use xp_ui::reader::{
    self,
    base::{Command, Effects, Field, Query, Services},
    input::{self, Turn},
};

#[repr(C)]
struct Input {
    config: input::Config,
    width: i32,
    height: i32,
}

#[repr(C)]
struct Event {
    path: *const c_char,
    document: *const c_char,
    session: super::abi::XpEpubSessionEvent,
    percent: i32,
    end_percent: i32,
}

#[repr(C)]
struct Paint {
    half: u8,
    refreshed: u8,
    frequency: u8,
    page: u32,
    cache: *const c_void,
}

#[repr(C)]
struct Progress {
    io: ProgressIo,
    cache: *const c_void,
    written: u32,
    page: u32,
    storage: [MaybeUninit<usize>; 20],
}

const _: () = {
    let word = core::mem::size_of::<usize>();
    assert!(core::mem::size_of::<Input>() == 16);
    assert!(core::mem::size_of::<Event>() == 2 * word + 32);
    assert!(core::mem::offset_of!(Paint, cache) == 8);
    assert!(core::mem::offset_of!(Progress, storage) == 8 * word + 8);
};

pub(crate) struct XtcEffects<'a>(&'a Services);

impl<'a> XtcEffects<'a> {
    /// # Safety
    /// The activity must honor xp_ui_reader.h for the entire base operation.
    /// In particular it lends the cache path through the progress transaction
    /// and fills each event with terminated strings that outlive the delivery.
    pub(crate) unsafe fn new(services: &'a Services) -> Self {
        Self(services)
    }

    // Engine checks all four callbacks before executing an operation.
    unsafe fn call(&self, op: Command, a: i32, b: i32, data: *mut c_void) -> u32 {
        (self.0.command.unwrap())(self.0.context, op as u8, a, b, data)
    }

    // Keep the file and paths off the page-paint stack. BEGIN constructs
    // them in place. FINISH diagnoses failures and drops them on every path.
    #[inline(never)]
    unsafe fn save(&self, paint: &Paint) {
        let mut progress = MaybeUninit::<Progress>::zeroed();
        let p = progress.as_mut_ptr();
        ptr::addr_of_mut!((*p).cache).write(paint.cache);
        ptr::addr_of_mut!((*p).page).write(paint.page);
        self.call(Command::Progress, 0, 0, p.cast());
        let bytes = paint.page.to_le_bytes();
        // SAFETY: The preceding Progress command initialized the writer in place.
        let io = unsafe { (*p).io };
        // SAFETY: The writer remains live until FINISH and bytes holds four bytes.
        let (status, written) = unsafe { progress::write(io, bytes.as_ptr(), 4) };
        ptr::addr_of_mut!((*p).written).write(written);
        self.call(Command::Progress, 1, status as i32, p.cast());
    }
}

impl Effects for XtcEffects<'_> {
    fn menu_input(&self, _services: &mut input::Services) {}

    // The lifecycle oracle injects independent turn results, including
    // simultaneous gestures that no single physical frame can produce.
    fn turns(&self) -> Option<(Turn, Turn)> {
        let mut pair = [Turn::default(); 2];
        let consumed = unsafe { self.call(Command::Back, 0, 0, pair.as_mut_ptr().cast()) };
        (consumed == 0).then_some((pair[0], pair[1]))
    }

    fn subscribed(&self, event: Query) -> bool {
        unsafe { (self.0.query.unwrap())(self.0.context, event as u8) != 0 }
    }

    #[inline(never)]
    fn notify(&self, op: Command) {
        assert!(matches!(
            op,
            Command::EmitOpen | Command::EmitSession | Command::EmitExit
        ));
        unsafe {
            let mut data: Event = core::mem::zeroed();
            self.call(op, 0, 0, ptr::from_mut(&mut data).cast());
        }
    }

    fn render_book(&self) {
        unsafe {
            let mut counter = (self.0.read.unwrap())(self.0.context, Field::Counter as u8) as i32;
            let mut paint: Paint = core::mem::zeroed();
            paint.half = u8::from(reader::refresh(&mut counter, 0));
            let save = self.call(Command::RenderBook, 0, 0, ptr::from_mut(&mut paint).cast());
            if paint.refreshed != 0 {
                if paint.half != 0 {
                    counter = crate::settings::xp_setting_refresh(paint.frequency);
                }
                (self.0.write.unwrap())(self.0.context, Field::Counter as u8, counter as u32);
            }
            if save != 0 && !paint.cache.is_null() {
                self.save(&paint);
            }
        }
    }
}
