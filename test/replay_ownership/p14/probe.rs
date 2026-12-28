//! Home over a small list frame. A scene has a clear, a header and a cover.
use std::cell::Cell;
use xp_ui::scene::{Command, Kind, Rect};

type Raw = *mut std::ffi::c_void;
const HEADER: u32 = 1;
const COVER: u32 = 2;

/// The step that the stand-ins refuse.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Refuse {
    Nothing,
    Record,
    Rows,
    Art,
    Picture,
    Copy,
    Redraw,
}
thread_local! {
    static REFUSE: Cell<Refuse> = const { Cell::new(Refuse::Nothing) };
    static SHOWN: Cell<*const app::presentation_source::Source> = const { Cell::new(std::ptr::null()) };
    static PARTIAL: Cell<bool> = const { Cell::new(false) };
    /// Covers from the masks of the visit, covers from the card, and samples of the clock.
    static COUNT: Cell<[u32; 3]> = const { Cell::new([0; 3]) };
    static VISITS: Cell<u32> = const { Cell::new(0) };
    static CUTS: Cell<u32> = const { Cell::new(0) };
}
fn refused(step: Refuse) -> bool {
    REFUSE.get() == step
}
fn count(index: usize) {
    let mut all = COUNT.get();
    all[index] += 1;
    COUNT.set(all);
}

#[no_mangle]
extern "C" fn xp_native_recorded_source() -> *const app::presentation_source::Source {
    SHOWN.get()
}
#[no_mangle]
unsafe extern "C" fn xp_screen_redraw(shown: *const app::presentation_source::Source) -> bool {
    assert!(shown == SHOWN.get());
    !refused(Refuse::Redraw)
        && ((*shown).replay)((*shown).owner, Some(visit), std::ptr::null_mut(), std::ptr::null_mut(), false)
}
unsafe extern "C" fn visit(_: Raw, rows: *mut app::presentation_source::Rows) {
    assert!((*rows).popups);
    VISITS.set(VISITS.get() + 1);
}

mod font_registry {
    pub struct Registry {
        pub generation: *const std::sync::atomic::AtomicU32,
    }
    pub struct Owner {
        pub registry: Registry,
    }
}
mod ui_plan {
    use super::*;
    pub struct Plan;
    pub mod files {
        use crate::font_registry::Owner;
        pub unsafe fn xp_font_files_begin(_: *const Owner) -> bool {
            true
        }
        pub unsafe fn xp_font_files_cancel(_: *const Owner) {}
    }
    pub struct Recorder {
        pub context: Raw,
        pub valid: Option<unsafe extern "C" fn(Raw, u32, u32) -> bool>,
        pub resource: Option<unsafe extern "C" fn(Raw, *mut Plan, &Command, Rect, *const u8, usize) -> bool>,
        pub preview: *mut u8,
    }
}
mod app {
    use super::*;
    pub struct App;
    pub fn app() -> Option<&'static App> {
        Some(&App)
    }
    pub mod column_damage {
        pub struct History;
    }
    pub mod epub {
        pub mod children {
            pub mod list {
                pub type HeaderSample = [u8; 14];
            }
        }
    }
    pub mod presentation_source {
        use super::Raw;
        pub struct Rows {
            pub popups: bool,
        }
        pub type Use = Option<unsafe extern "C" fn(Raw, *mut Rows)>;
        #[repr(C)]
        pub struct Source {
            pub owner: Raw,
            pub replay: unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool,
        }
        extern "C" {
            pub fn xp_native_recorded_source() -> *const Source;
        }
    }
    pub mod scene {
        pub mod shown_list {
            // This stand-in compares addresses directly, so require the
            // published source to start at the address of the record.
            macro_rules! starts_with_source {
                ($record:ty: $first:ident) => {
                    const _: () = assert!(core::mem::offset_of!($record, $first) == 0);
                };
            }
            pub(crate) use starts_with_source;

            /// p36 runs the shipping function.
            pub fn withdraw<T>(record: *const T) {
                if super::super::super::SHOWN.get().cast() == record {
                    super::super::super::SHOWN.set(std::ptr::null());
                }
            }
        }
        pub mod list {
            use super::super::*;
            pub use presentation_source::Use;
            pub mod layers {
                #[derive(Clone, Copy, Default)]
                pub struct Receipt {
                    pub commands: u16,
                    pub popups: u8,
                }
                impl Receipt {
                    pub fn without_popups(self) -> Self {
                        Self { popups: 0, ..self }
                    }
                }
            }
            pub mod layered {
                use super::*;
                use crate::ui_plan::{Plan, Recorder};
                use xp_ui::scene::Scene;
                #[derive(PartialEq)]
                pub enum Window {
                    ListOnly,
                }
                pub enum Underlay {
                    Standard,
                }
                pub struct Style;
                impl Style {
                    pub const PLAIN: Self = Self;
                }
                pub struct Installed(pub u16);
                impl Installed {
                    pub fn partial(&self) -> bool {
                        PARTIAL.get()
                    }
                }
                pub struct Published<'a> {
                    pub receipt: &'a mut layers::Receipt,
                    pub source: *const std::ffi::c_void,
                    pub signature: u32,
                    pub popups: bool,
                }
                unsafe fn record(scene: &Scene<'_>, recorder: &Recorder) -> bool {
                    assert!(scene.generation == 1 && scene.commands[0].kind == Kind::Clear as u8);
                    !refused(Refuse::Record)
                        && scene.commands[1..].iter().all(|c| {
                            recorder.valid.unwrap()(recorder.context, c.resource, c.generation)
                                && recorder.resource.unwrap()(
                                    recorder.context, &mut Plan, c, c.rect, std::ptr::null(), 0)
                        })
                }
                pub unsafe fn prepare(
                    _: &App, scene: &Scene<'_>, recorder: &Recorder, _: Style, window: Window,
                    _: *mut column_damage::History,
                ) -> Result<Installed, ()> {
                    assert!(window == Window::ListOnly);
                    record(scene, recorder).then_some(Installed(scene.commands.len() as u16)).ok_or(())
                }
                pub unsafe fn replay(
                    _: &App, scene: &Scene<'_>, recorder: &Recorder, _: Style, published: Published<'_>,
                    visit: Use, context: Raw, out: Raw,
                ) -> Result<Option<()>, ()> {
                    assert!(published.source == SHOWN.get().cast() && published.signature == 7);
                    if !record(scene, recorder) || refused(Refuse::Picture) {
                        return Err(());
                    }
                    if let Some(visit) = visit {
                        visit(context, &mut presentation_source::Rows { popups: published.popups });
                    } else {
                        *out.cast::<u32>() = 1;
                    }
                    Ok(None)
                }
            }
            pub mod leaves {
                use super::*;
                use crate::ui_plan::Plan;
                pub struct Custom;
                pub struct Header(pub *mut Command);
                pub enum Leaf {
                    Header(Header),
                    Custom(Custom),
                }
                pub unsafe fn draw(
                    _: *mut Plan, _: &Command, _: Rect, leaf: &Leaf, sample: &mut Option<epub::children::list::HeaderSample>,
                ) -> bool {
                    match leaf {
                        Leaf::Header(h) => {
                            if !h.0.is_null() {
                                CUTS.set(CUTS.get() + 1);
                                (*h.0).resource = 55;
                            }
                            sample.get_or_insert_with(|| {
                                count(2);
                                [COUNT.get()[2] as u8; 14]
                            });
                            true
                        }
                        Leaf::Custom(_) => crate::art::read(),
                    }
                }
            }
            pub mod memo {
                use super::*;
                #[derive(Clone, Copy, Default)]
                pub struct Memo {
                    pub receipt: layers::Receipt,
                    pub signature: u32,
                    pub sample: Option<epub::children::list::HeaderSample>,
                }
                impl Memo {
                    pub unsafe fn finish(
                        memo: *mut Self, installed: layered::Installed, source: *const std::ffi::c_void, name: &str,
                    ) {
                        assert_eq!(name, "Home");
                        (*memo).receipt.commands = installed.0;
                        (*memo).signature = 7;
                        if !refused(Refuse::Rows) {
                            SHOWN.set(source.cast());
                        }
                    }
                }
            }
            pub mod sleep_copy {
                use super::{leaves::Leaf, *};
                #[derive(PartialEq)]
                pub enum First {
                    Now,
                }
                pub unsafe fn described(
                    _: &App, commands: &[Command], receipt: &layers::Receipt,
                    sample: Option<epub::children::list::HeaderSample>, _: layered::Underlay, _: First, out: Raw,
                    leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
                ) -> bool {
                    assert!(commands.len() == usize::from(receipt.commands) && sample.is_some());
                    if refused(Refuse::Copy) {
                        return false;
                    }
                    for c in &commands[1..] {
                        match leaf(c) {
                            Some(Leaf::Header(h)) => assert!(h.0.is_null()),
                            Some(Leaf::Custom(_)) if crate::art::read() => {}
                            _ => return false,
                        }
                    }
                    *out.cast::<u32>() = 2;
                    true
                }
            }
        }
    }
}
mod art {
    use super::{app::scene::list::leaves::*, *};
    use crate::{home::PaintContext, ui_plan::Plan};
    pub unsafe fn leaf(_: &mut PaintContext, resource: u32, cut: *mut Command) -> Option<Leaf> {
        match resource {
            HEADER => Some(Leaf::Header(Header(cut))),
            COVER => Some(Leaf::Custom(Custom)),
            _ => None,
        }
    }
    pub unsafe fn record(live: Option<&mut bool>, _: &Custom, _: &mut Plan, _: &Command, _: Rect) -> bool {
        if *live.unwrap() {
            count(0);
            !refused(Refuse::Art)
        } else {
            read()
        }
    }
    pub fn read() -> bool {
        count(1);
        !refused(Refuse::Art)
    }
}
mod home {
    use super::*;
    use std::{cell::UnsafeCell, mem::MaybeUninit};
    pub use xp_ui::scene::{Command, Rect};
    pub mod home_books {}
    pub mod view {}
    pub struct Bitmap;
    pub struct Resource;
    pub struct Services {
        pub font_owner: UnsafeCell<font_registry::Owner>,
    }
    pub struct PaintState {
        /// The masks of the visit are loaded.
        pub masks: bool,
    }
    pub struct Frame {
        pub commands: Vec<Command>,
        pub paint: PaintState,
    }
    pub struct Home {
        pub receipt: UnsafeCell<MaybeUninit<bands::Receipt>>,
        pub render: UnsafeCell<Frame>,
        pub identities: UnsafeCell<Vec<u8>>,
        pub services: &'static Services,
    }
    impl Home {
        fn release_masks(&self) {
            unsafe { (*self.render.get()).paint.masks = false }
        }
    }
    pub struct PaintContext<'a> {
        pub state: &'a mut PaintState,
        pub identities: &'a [u8],
        pub services: &'static Services,
    }
    impl PaintContext<'_> {
        pub unsafe extern "C" fn valid(context: Raw, handle: u32, generation: u32) -> u8 {
            assert_eq!((*context.cast::<Self>()).identities, [3]);
            u8::from(generation == 1 && (HEADER..=COVER).contains(&handle))
        }
    }
    #[path = "/bands.rs"]
    pub mod bands;

    pub fn show(home: &Home, cut: Option<&mut Command>) -> bool {
        unsafe {
            let frame = &mut *home.render.get();
            let mut context = PaintContext {
                state: &mut frame.paint,
                identities: &*home.identities.get(),
                services: home.services,
            };
            let fonts = bands::Metrics::begin(home).unwrap();
            let history = &mut app::column_damage::History;
            let band = bands::prepare(&frame.commands, &mut context, home, history, cut.map(|c| (c, &fonts)));
            band.map(|b| b.finish()).is_some()
        }
    }
    pub fn restore(home: &Home) {
        bands::restore_cover_underlay(home)
    }
    pub fn leave(home: &Home) {
        bands::forget(home)
    }
}

fn main() {
    use app::{presentation_source::Source, scene::list::memo::Memo};
    use std::{cell::UnsafeCell, mem::MaybeUninit, ptr, sync::atomic::AtomicU32};
    let null = ptr::null_mut();
    let table: &'static AtomicU32 = Box::leak(Box::new(AtomicU32::new(9)));
    let registry = font_registry::Registry { generation: table };
    let services = Box::leak(Box::new(home::Services { font_owner: UnsafeCell::new(font_registry::Owner { registry }) }));
    let command = |kind: Kind, resource| Command { kind: kind as u8, resource, generation: 1, ..Default::default() };
    let commands = vec![command(Kind::Clear, 0), command(Kind::Page, HEADER), command(Kind::Page, COVER)];
    let home = home::Home {
        receipt: UnsafeCell::new(MaybeUninit::uninit()),
        render: UnsafeCell::new(home::Frame { commands: commands.clone(), paint: home::PaintState { masks: true } }),
        identities: UnsafeCell::new(vec![3]),
        services,
    };
    let masks = || unsafe { ptr::addr_of_mut!((*home.render.get()).paint.masks) };
    let with = |step, act: &mut dyn FnMut()| {
        REFUSE.set(step);
        act();
        REFUSE.set(Refuse::Nothing);
    };
    // The popups are the third field of the Slot: after the source and the commands of the receipt.
    let memo = || unsafe { &mut *home.receipt.get().cast::<Source>().add(1).cast::<Memo>() };

    // A refused recording shows nothing, and an unread row publishes nothing.
    for step in [Refuse::Record, Refuse::Art] {
        with(step, &mut || assert!(!home::show(&home, None) && SHOWN.get().is_null()));
    }
    with(Refuse::Rows, &mut || assert!(home::show(&home, None) && SHOWN.get().is_null()));
    home::restore(&home);
    assert_eq!(VISITS.get(), 0);

    // The first paint cuts the title. The cut lasts as long as the font table and needs every glyph.
    let mut cut = Command::default();
    assert!(home::show(&home, Some(&mut cut)));
    assert_eq!((cut.resource, cut.generation, CUTS.get()), (55, 9, 1));
    PARTIAL.set(true);
    assert!(home::show(&home, Some(&mut cut)));
    assert_eq!((cut.resource, cut.generation), (0, 9));
    PARTIAL.set(false);
    // Display starts with a plain clear. Sleep records the same commands after
    // Home has saved the successful title fits into the first command.
    for books in [2, 3] {
        let mut key = Command::default();
        assert!(home::show(&home, Some(&mut key)));
        let mut stored = commands.clone();
        let clear = &mut stored[0];
        include!("save.rs");
        assert_eq!(clear.radius, (1 << books) - 1);
        let scene = xp_ui::scene::Scene {
            commands: &stored,
            text: &[],
            interactions: &[],
            generation: 1,
            refresh: xp_ui::scene::Refresh::None,
        };
        assert_eq!(scene.validate(|_, generation| generation == 1), Ok(()), "{books} titles");
    }
    let cuts = CUTS.get();

    // One update has one sample of the clock, and each visit repeats it.
    COUNT.set([0; 3]);
    assert!(home::show(&home, None));
    let first = memo().sample;
    let source = unsafe { &*SHOWN.get() };
    let owner = source.owner;
    let ask = |owner, visit, out, repeat| unsafe { (source.replay)(owner, visit, null, out, repeat) };
    assert!(ask(owner, Some(visit), null, false));
    assert!(COUNT.get() == [2, 0, 1] && VISITS.get() == 1 && memo().sample == first);
    assert!(home::show(&home, None) && COUNT.get()[2] == 2 && memo().sample != first);

    // Only the shown Home answers, for one visitor or one copy.
    let mut out = 0u32;
    let rows: Raw = ptr::from_mut(&mut out).cast();
    assert!(!ask(owner, None, null, false) && !ask(owner, Some(visit), rows, false) && !ask(null, None, rows, false));
    let mut other = 0u64;
    let foreign = Source { owner: ptr::from_mut(&mut other).cast(), replay: source.replay };
    let shown = SHOWN.replace(&foreign);
    assert!(!ask(owner, Some(visit), null, false));
    unsafe extern "C" fn unknown(_: Raw, _: app::presentation_source::Use, _: Raw, _: Raw, _: bool) -> bool {
        false
    }
    // The slot of Home can hold the source of another replay.
    let slot = home.receipt.get().cast::<Source>();
    unsafe { (*slot).replay = unknown };
    SHOWN.set(slot);
    home::restore(&home);
    let replay = foreign.replay;
    assert!(!unsafe { replay(owner, Some(visit), null, null, false) });
    unsafe { (*slot).replay = replay };
    SHOWN.set(shown);
    assert_eq!(VISITS.get(), 1);

    // A restore drops the popups, but only if the panel shows the list again.
    for step in [Refuse::Redraw, Refuse::Picture, Refuse::Art] {
        memo().receipt.popups = 2;
        with(step, &mut || home::restore(&home));
        assert!(memo().receipt.popups == 2 && VISITS.get() == 1, "{step:?}");
    }
    home::restore(&home);
    assert!(memo().receipt.popups == 0 && VISITS.get() == 2);

    // A copy reads the card, also the frozen one after a refused sleep copy.
    for (step, repeat, copied) in [(Refuse::Nothing, true, 2), (Refuse::Copy, true, 1), (Refuse::Nothing, false, 1)] {
        unsafe { *masks() = true };
        (out, _) = (0, COUNT.set([0; 3]));
        with(step, &mut || assert!(ask(owner, None, rows, repeat)));
        assert!(out == copied && COUNT.get() == [0, 1, 0] && !unsafe { *masks() });
    }
    out = 0;
    with(Refuse::Art, &mut || assert!(!ask(owner, None, rows, true)));
    assert!(out == 0 && CUTS.get() == cuts);

    home::leave(&home);
    assert!(SHOWN.get().is_null());
    home::restore(&home);
    assert_eq!(VISITS.get(), 2);
}
