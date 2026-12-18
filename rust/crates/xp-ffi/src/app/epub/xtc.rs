//! The native XTC activity lends one base operation. Only the boot-lifetime
//! reader leaves are shared with EPUB, never a book or a session.
use core::{
    ffi::{c_char, c_void},
    mem::MaybeUninit,
    ptr,
};
use xp_ui::reader::{
    self,
    base::{Command, Effects, Field, Query, Services},
    input::{self, Turn},
    ProgressIo,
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

    #[cfg(not(feature = "app-test"))]
    fn leaves(&self) -> &'static super::abi::XpEpubLeaves {
        crate::app::app().expect("reader requires application").epub
    }

    #[cfg(not(feature = "app-test"))]
    fn input(&self) -> input::Services {
        super::input_ports::mapped(unsafe { &*(self.leaves().input_sources)() })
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
        let (status, written) = reader::write_progress((*p).io, bytes.as_ptr(), 4);
        ptr::addr_of_mut!((*p).written).write(written);
        self.call(Command::Progress, 1, status as i32, p.cast());
    }
}

impl Effects for XtcEffects<'_> {
    fn menu_input(&self, _services: &mut input::Services) {
        #[cfg(not(feature = "app-test"))]
        {
            *_services = self.input();
        }
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    fn turns(&self) -> Option<(Turn, Turn)> {
        unsafe {
            let mut facts = MaybeUninit::<Input>::zeroed();
            self.call(Command::Back, 0, 0, facts.as_mut_ptr().cast());
            let facts = facts.assume_init();
            let services = self.input();
            let action = input::back(services, facts.config.back_short_browser != 0);
            if action != 0 {
                self.call(Command::Back, action.into(), 0, ptr::null_mut());
                return None;
            }
            let touch = input::touch(services, facts.config, facts.width, facts.height, false);
            let buttons = input::buttons(services, facts.config);
            Some((touch, buttons))
        }
    }

    // The lifecycle oracle injects independent turn results, including
    // simultaneous gestures that no single physical frame can produce.
    #[cfg(feature = "app-test")]
    fn turns(&self) -> Option<(Turn, Turn)> {
        let mut pair = [Turn::default(); 2];
        let consumed = unsafe { self.call(Command::Back, 0, 0, pair.as_mut_ptr().cast()) };
        (consumed == 0).then_some((pair[0], pair[1]))
    }

    fn subscribed(&self, event: Query) -> bool {
        unsafe {
            // History precedes the session subscriber probe, even with no plugin.
            #[cfg(feature = "app-test")]
            {
                (self.0.query.unwrap())(self.0.context, event as u8) != 0
            }
            #[cfg(not(feature = "app-test"))]
            if matches!(event, Query::SubscriberSession) {
                (self.0.query.unwrap())(self.0.context, event as u8);
                self.leaves().has_session_subscriber() != 0
            } else {
                self.leaves().has_exit_subscriber() != 0
            }
        }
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
            #[cfg(not(feature = "app-test"))]
            {
                // The activity owns both terminated strings until DocumentDrop or exit.
                let text =
                    |p| super::app_abi::Text::from_bytes(core::ffi::CStr::from_ptr(p).to_bytes());
                let path = text(data.path);
                let leaves = self.leaves();
                match op {
                    Command::EmitOpen => leaves.emit_open(path),
                    Command::EmitExit => leaves.emit_exit(path, data.percent, data.end_percent),
                    Command::EmitSession => {
                        leaves.emit_session(path, text(data.document), &data.session)
                    }
                    _ => unreachable!(),
                }
            }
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
