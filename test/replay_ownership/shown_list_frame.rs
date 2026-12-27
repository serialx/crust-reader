// SAFETY(unsafe_code): Host probes lend the frame, recorder and label arrays to synchronous calls only. The button map swaps two of the four label pointers.
//! The list frame for the probes of screens on shown_list.rs. It records into a log.
pub use crate::app::presentation_source::{Replay, Use};
/// The picture of `source` is on the panel now.
pub unsafe fn xp_native_source_publish(source: *const core::ffi::c_void) {
    crate::WORLD.current = source;
    crate::WORLD.displayed = source;
}
pub mod layers {
    pub use super::layered::Receipt;
}
pub mod layered {
    use super::Use;
    use crate::{app::App, note, ui_plan::Recorder, WORLD};
    use core::ffi::c_void;
    use xp_ui::scene::{Command, Rect, Scene};
    #[derive(Clone, Copy, Debug)]
    pub enum Underlay {
        Standard,
    }
    #[derive(Clone, Copy)]
    pub struct Style {
        pub below: Option<Below>,
        pub underlay: Underlay,
        pub invert: bool,
    }
    impl Style {
        pub const PLAIN: Self = Self {
            below: None,
            underlay: Underlay::Standard,
            invert: false,
        };
    }
    /// The screens of these probes have no rows below them.
    #[derive(Clone, Copy)]
    pub struct Below;
    impl Below {
        pub unsafe fn new(_: *mut c_void) -> Option<Self> {
            unreachable!()
        }
    }
    pub unsafe fn replay(
        _: &'static App,
        _: &Scene<'_>,
        _: &Recorder,
        _: Style,
        _: Published<'_>,
        _: Use,
        _: *mut c_void,
        _: *mut c_void,
    ) -> Result<(), ()> {
        unreachable!()
    }
    pub struct Shown {
        pub receipt: Receipt,
        pub complete: bool,
        pub bands: u16,
        pub signature: u32,
    }
    #[derive(Clone, Copy)]
    pub enum Window {
        None,
    }
    #[derive(Clone, Copy, Default)]
    pub struct Receipt {
        pub commands: u16,
        pub around: u32,
    }
    impl Receipt {
        pub fn outside(&self) -> u32 {
            self.around
        }
    }
    pub struct Installed(pub Receipt);
    /// The picture of a copy or of a replay, recorded again.
    pub struct Again(pub u16);
    impl Again {
        pub unsafe fn lend(
            self,
            published: Published<'_>,
            visit: Use,
            _: *mut c_void,
            out: *mut c_void,
        ) -> Result<(), ()> {
            assert!(published.popups && published.signature == 5);
            assert_eq!(published.source.cast_const(), WORLD.current);
            assert_eq!(published.receipt.commands, self.0);
            assert_eq!(visit.is_some(), out.is_null());
            note("lend".into());
            Ok(())
        }
        pub unsafe fn give(self, _: &Receipt, _: bool, _: *mut c_void) -> Result<(), ()> {
            unreachable!()
        }
    }
    pub unsafe fn reproduce(
        _: &'static App,
        scene: &Scene<'_>,
        recorder: &Recorder,
        _: Style,
        receipt: &Receipt,
        signature: u32,
    ) -> Result<Again, ()> {
        // A copy has no signature.
        assert!([0, 5].contains(&signature) && receipt.commands as usize == scene.commands.len());
        note("again".into());
        (record(scene, recorder) && !WORLD.refuse)
            .then_some(Again(receipt.commands))
            .ok_or(())
    }
    impl Installed {
        pub unsafe fn progress(&mut self, region: Rect, previous: u32) -> bool {
            note(format!("window({},{previous})", region.y));
            self.0.around = 7;
            WORLD.window
        }
        pub unsafe fn finish(self) -> Shown {
            Shown {
                receipt: self.0,
                complete: true,
                bands: 1,
                signature: 5,
            }
        }
    }
    pub struct Published<'a> {
        pub receipt: &'a mut Receipt,
        pub source: *mut c_void,
        pub signature: u32,
        pub popups: bool,
    }
    unsafe fn record(scene: &Scene<'_>, recorder: &Recorder) -> bool {
        scene.commands.iter().all(|command: &Command| {
            command.resource == 0
                || recorder.valid.unwrap()(recorder.context, command.resource, command.generation)
                    && recorder.resource.unwrap()(
                        recorder.context,
                        core::ptr::NonNull::dangling().as_ptr(),
                        command,
                        command.rect,
                        core::ptr::null(),
                        0,
                    )
        })
    }
    pub unsafe fn prepare(
        _: &'static App,
        scene: &Scene<'_>,
        recorder: &Recorder,
        _: Style,
        _: Window,
        _: *mut c_void,
    ) -> Result<Installed, ()> {
        let receipt = Receipt {
            commands: scene.commands.len() as u16,
            around: 0,
        };
        (record(scene, recorder) && !WORLD.refuse)
            .then_some(Installed(receipt))
            .ok_or(())
    }
}
/// How often a header read the status of the device.
pub static mut SAMPLES: i32 = 0;
pub mod leaves {
    use crate::{
        app::{abi, epub::children::list::HeaderSample},
        note,
        ui_plan::Plan,
    };
    use core::{ffi::c_void, ptr};
    use xp_ui::scene::{Command, Rect};
    pub unsafe fn xp_native_list_map_labels(labels: *mut *const u8) {
        ptr::swap(labels, labels.add(1));
    }
    pub struct Header {
        pub title: *const u8,
        pub trailing: *const u8,
        pub back: bool,
    }
    impl Header {
        pub fn titled(title: *const u8) -> Self {
            Self {
                title,
                trailing: core::ptr::null(),
                back: true,
            }
        }
    }
    /// A painter of the screen. It draws while the plan records.
    pub struct Custom {
        pub draw: unsafe extern "C" fn(*const c_void, *mut c_void, &Command, Rect) -> bool,
        pub text: abi::Text,
        pub words: [u32; 2],
    }
    pub unsafe fn scoped(_: *mut Plan, clip: Option<&Rect>, draw: impl FnOnce()) {
        note(format!("clip({})", clip.unwrap().y));
        draw();
    }
    pub enum Leaf {
        Custom(Custom),
        Nothing,
        Text(abi::Text),
        Header(Header),
        Footer {
            labels: [abi::Text; 4],
            mapped: bool,
        },
    }
    unsafe fn word<'a>(text: abi::Text) -> &'a str {
        core::str::from_utf8(core::slice::from_raw_parts(text.data, text.len)).unwrap()
    }
    unsafe fn string(text: *const u8) -> String {
        if text.is_null() {
            return "-".into();
        }
        core::ffi::CStr::from_ptr(text.cast())
            .to_str()
            .unwrap()
            .into()
    }
    impl Leaf {
        pub unsafe fn label(text: *const u8) -> Option<Self> {
            (!text.is_null()).then(|| {
                Self::Text(abi::Text::from_bytes(
                    core::ffi::CStr::from_ptr(text.cast()).to_bytes(),
                ))
            })
        }
        pub unsafe fn log(&self) {
            note(match self {
                Self::Custom(_) => "custom".into(),
                Self::Nothing => "nothing".into(),
                Self::Text(text) => word(*text).into(),
                Self::Header(h) => {
                    format!("[{}|{}|{}]", string(h.title), string(h.trailing), h.back)
                }
                Self::Footer { labels, mapped } => {
                    format!("<{}|{mapped}>", labels.map(|text| word(text)).join("|"))
                }
            });
        }
    }
    pub unsafe fn draw(
        plan: *mut Plan,
        command: &Command,
        clip: Rect,
        leaf: &Leaf,
        sample: &mut Option<HeaderSample>,
    ) -> bool {
        if let Leaf::Custom(own) = leaf {
            return (own.draw)(ptr::from_ref(own).cast(), plan.cast(), command, clip);
        }
        leaf.log();
        if matches!(leaf, Leaf::Header(_)) {
            if sample.is_none() {
                super::SAMPLES += 1;
            }
            sample.get_or_insert(HeaderSample(3));
        }
        true
    }
}
pub mod memo {
    use super::layered::Receipt;
    use crate::app::epub::children::list::HeaderSample;
    pub struct Memo {
        pub receipt: Receipt,
        pub signature: u32,
        pub sample: Option<HeaderSample>,
    }
}
/// `scene::kept_list` for the screens that lend a copy to a visitor. These probes have none.
pub mod kept_list {
    use super::Use;
    use core::ffi::c_void;
    pub struct Detached;
    impl Detached {
        pub const EMPTY: Self = Self;
    }
    pub unsafe fn deliver(_: Detached, _: Use, _: *mut c_void, _: *mut c_void) -> bool {
        unreachable!()
    }
}
/// `epub::book_owner::log`.
pub mod log {
    pub fn with_tail(_: (), _: u8, _: &[u8], text: core::fmt::Arguments<'_>, _: &[u8]) {
        let text = text.to_string();
        crate::note(format!("shown({})", text.strip_suffix(" bands=1").unwrap()));
    }
}
pub mod sleep_copy {
    use super::{layered, leaves::Leaf};
    use crate::{
        app::{epub::children::list::HeaderSample, App},
        note,
    };
    use core::{ffi::c_void, ptr};
    use xp_ui::scene::Command;
    #[derive(Debug)]
    pub enum First {
        Now,
    }
    pub unsafe fn described(
        _: &'static App,
        commands: &[Command],
        receipt: &layered::Receipt,
        sample: Option<HeaderSample>,
        _: layered::Underlay,
        first: First,
        out: *mut core::ffi::c_void,
        leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
    ) -> bool {
        assert!(!out.is_null() && sample == Some(HeaderSample(3)));
        assert_eq!(receipt.commands as usize, commands.len());
        note(format!("copy({first:?})"));
        commands
            .iter()
            .filter(|command| command.resource != 0)
            .all(|command| leaf(command).map(|leaf| leaf.log()).is_some())
    }

    pub struct Commands;
    impl Commands {
        pub unsafe fn copy(_: &[Command], _: Option<HeaderSample>) -> Option<Self> {
            unreachable!()
        }
        pub fn next(&self) -> Option<&Command> {
            unreachable!()
        }
        pub unsafe fn push(&mut self, _: Leaf) -> Option<()> {
            unreachable!()
        }
        pub unsafe fn reproduce(&self, _: &Copy, _: layered::Style) -> Result<layered::Again, ()> {
            unreachable!()
        }
    }
    pub struct Screen {
        pub record: unsafe extern "C" fn(*const c_void, *mut c_void),
        pub destroy: unsafe extern "C" fn(*mut c_void),
    }
    pub struct Copy {
        screen: &'static Screen,
        app: &'static App,
        receipt: layered::Receipt,
    }
    #[repr(C)]
    struct Stored<T> {
        copy: Copy,
        value: T,
    }
    impl Copy {
        pub fn app(&self) -> &'static App {
            self.app
        }
        pub fn receipt(&self) -> &layered::Receipt {
            &self.receipt
        }
    }
    /// `out` gets the address of the copy, for `prepare` and `release`.
    pub unsafe fn capture<T>(
        app: &'static App,
        screen: &'static Screen,
        receipt: &layered::Receipt,
        below: *mut c_void,
        first: First,
        out: *mut c_void,
        value: impl FnOnce() -> Option<T>,
    ) -> bool {
        assert!(below.is_null() && !out.is_null());
        note(format!("copy({first:?})"));
        let copy = Copy {
            screen,
            app,
            receipt: *receipt,
        };
        let Some(value) = value() else { return false };
        let raw = Box::into_raw(Box::new(Stored { copy, value })).cast::<c_void>();
        if !prepare(raw) {
            release(raw);
            return false;
        }
        out.cast::<*mut c_void>().write(raw);
        true
    }
    pub unsafe fn prepare(copy: *mut c_void) -> bool {
        let mut again: Option<layered::Again> = None;
        ((*copy.cast::<Copy>()).screen.record)(copy, ptr::from_mut(&mut again).cast());
        again.is_some()
    }
    pub unsafe fn release(copy: *mut c_void) {
        ((*copy.cast::<Copy>()).screen.destroy)(copy);
    }
    pub unsafe fn value<'a, T>(copy: *const c_void) -> (&'a Copy, &'a T) {
        let stored = &*copy.cast::<Stored<T>>();
        (&stored.copy, &stored.value)
    }
    pub unsafe fn destroy<T>(copy: *mut c_void) {
        drop(Box::from_raw(copy.cast::<Stored<T>>()));
    }
}

/// A portrait X3 panel.
pub struct Glyphs {
    pub width: i32,
    pub height: i32,
    pub orientation: u8,
}
pub struct Target {
    pub glyphs: Glyphs,
}
pub fn target() -> Target {
    Target {
        glyphs: Glyphs {
            width: 792,
            height: 528,
            orientation: 0,
        },
    }
}
