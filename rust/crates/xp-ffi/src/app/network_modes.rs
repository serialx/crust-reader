use super::{abi, app, App, StableOwner, Transition};
use core::{cell::Cell, ffi::c_void, ptr::NonNull};
use xp_core::{
    glyph::GlyphTarget,
    i18n::ids::{STR_BACK, STR_DIR_DOWN, STR_DIR_UP, STR_SELECT},
};
use xp_ui::{
    ffi::Paint,
    network::{
        modes_owner::{self, Host},
        usb_view::{FOOTER, HEADER},
    },
    scene::{Command, Error, Rect, Refresh, Scene},
    settings::view::{Layout, Resources, Row},
};

#[cfg(not(any(feature = "app-test", test)))]
mod rows;
#[cfg(not(any(feature = "app-test", test)))]
pub(super) use rows::ModeRows;
#[cfg(not(any(feature = "app-test", test)))]
extern crate alloc;

#[cfg(any(feature = "app-test", test))]
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct ModeRows {
    icons: [*const u8; 5],
    keys: [[u16; 2]; 5],
    count: u16,
}

impl ModeRows {
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    pub(super) fn labels<'a>(&'a self, app: &'a App) -> Labels<'a> {
        Labels {
            rows: self,
            app: app.resources,
        }
    }
}
#[cfg(not(any(feature = "app-test", test)))]
impl ModeRows {
    #[inline(never)]
    fn snapshot(app: &App) -> Option<alloc::boxed::Box<Self>> {
        // SAFETY: initialize the entire value once after allocation succeeds.
        // The synchronous Home sampler returns a copy and retains nothing.
        unsafe {
            super::stable_owner::allocate(|out: *mut Self| {
                let settings = (app.resources.settings_snapshot)();
                out.write(Self::new(settings.plugins != 0, settings.opds != 0));
            })
        }
    }
}

pub(super) struct Labels<'a> {
    rows: &'a ModeRows,
    app: &'a abi::Resources,
}

impl Labels<'_> {
    pub(super) fn icon(&self, handle: u32) -> Option<*const u8> {
        let h = handle.checked_sub(1)?;
        if h % 4 != 3 || h / 4 >= u32::from(self.rows.count) {
            return None;
        }
        #[cfg(not(any(feature = "app-test", test)))]
        // SAFETY: the five static masks follow Mode order. USB is never selected without its mask.
        let bits = unsafe { XP_MODE_ICONS[self.rows.mode((h / 4) as usize)? as usize] };
        #[cfg(any(feature = "app-test", test))]
        let bits = *self.rows.icons.get((h / 4) as usize)?;
        (!bits.is_null()).then_some(bits)
    }

    pub(super) fn text(&self, handle: u32) -> Result<abi::Text, Error> {
        let h = handle.checked_sub(1).ok_or(Error::Invalid)?;
        if h / 4 >= u32::from(self.rows.count) {
            return Err(Error::Invalid);
        }
        #[cfg(not(any(feature = "app-test", test)))]
        let keys = self
            .rows
            .mode((h / 4) as usize)
            .ok_or(Error::Invalid)?
            .keys();
        #[cfg(not(any(feature = "app-test", test)))]
        let key = keys.get((h % 4) as usize).ok_or(Error::Invalid)?;
        #[cfg(any(feature = "app-test", test))]
        let key = self
            .rows
            .keys
            .get((h / 4) as usize)
            .and_then(|keys| keys.get((h % 4) as usize))
            .ok_or(Error::Invalid)?;
        // Resolve in the current language. Commands retain handles, never text pointers.
        Ok(unsafe { self.app.translate(*key) })
    }
}

fn metric(value: i32) -> Result<i32, Error> {
    if (0..=i32::from(i16::MAX)).contains(&value) {
        Ok(value)
    } else {
        Err(Error::Invalid)
    }
}

impl Resources for Labels<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        if index >= self.rows.count || index >= 5 {
            return Err(Error::Invalid);
        }
        let label = u32::from(index) * 4 + 1;
        Ok(Row {
            label,
            subtitle: label + 1,
            icon: label + 3,
            enabled: 1,
            ..Row::default()
        })
    }
    fn width(&mut self, handle: u32, font: i32, bold: u8) -> Result<i32, Error> {
        metric(unsafe { self.app.text_width(self.text(handle)?, font, bold) })
    }
    fn height(
        &mut self,
        handle: u32,
        font: i32,
        bold: u8,
        lines: u8,
        width: i16,
    ) -> Result<i32, Error> {
        metric(i32::from(unsafe {
            self.app
                .wrapped_height(self.text(handle)?, font, width, bold, lines)
        }))
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        metric(unsafe { self.app.line_height(font) })
    }
}

#[cfg(any(feature = "app-test", test))]
#[repr(C)]
struct Physical {
    layout: unsafe extern "C" fn(*mut c_void, *mut Layout),
    rows: unsafe extern "C" fn(*mut c_void) -> ModeRows,
    scroll_diagnostic: unsafe extern "C" fn(i32, u16),
    scene_diagnostic: unsafe extern "C" fn(u8),
    #[cfg(test)]
    prepare_result_retire_n8: unsafe extern "C" fn(*mut c_void, u8, u8),
}
#[cfg(any(feature = "app-test", test))]
extern "C" {
    static XP_NETWORK_MODES_PHYSICAL: Physical;
}
#[cfg(not(any(feature = "app-test", test)))]
unsafe extern "C" {
    static XP_MODE_ICONS: [*const u8; 5];
    safe fn xp_mode_scroll(delta: i32, count: u16);
    safe fn xp_mode_scene_error(invalid: bool);
}

pub(super) type Modes = modes_owner::Modes<NativeHost>;
#[repr(C)]
pub(super) struct NativeHost {
    app: &'static App,
    #[cfg(not(any(feature = "app-test", test)))]
    menu: alloc::boxed::Box<ModeRows>,
    #[cfg(any(feature = "app-test", test))]
    object: NonNull<c_void>,
    #[cfg(any(feature = "app-test", test))]
    adopted: Cell<bool>,
    #[cfg(not(any(feature = "app-test", test)))]
    result: Cell<u8>,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    handoff_on_exit: Cell<bool>,
    /// The command count of the last recorded frame. Its receipt follows the commands.
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    recorded: Cell<u8>,
}
#[cfg(any(feature = "app-test", test))]
impl Drop for NativeHost {
    fn drop(&mut self) {
        if self.adopted.get() {
            unsafe { (self.app.legacy.destroy)(self.object.as_ptr()) };
        }
    }
}
impl NativeHost {
    #[cfg(any(feature = "app-test", test))]
    pub(super) fn object(&self) -> NonNull<c_void> {
        self.object
    }
    fn facts(&self) -> abi::LegacyFacts {
        #[cfg(not(any(feature = "app-test", test)))]
        return abi::LegacyFacts {
            kind: abi::NETWORK_MODE,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        };
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (self.app.legacy.facts)(self.object.as_ptr(), 0, 0)
        }
    }
    fn rows(&self) -> ModeRows {
        #[cfg(not(any(feature = "app-test", test)))]
        return *self.menu;
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (XP_NETWORK_MODES_PHYSICAL.rows)(self.object.as_ptr())
        }
    }
    fn valid(&self, handle: u32, generation: u32) -> bool {
        if generation != 1 {
            return false;
        }
        if matches!(handle, HEADER | FOOTER) {
            return true;
        }
        let Some(h) = handle.checked_sub(1) else {
            return false;
        };
        h / 4 < u32::from(self.count()) && h % 4 != 2
    }
}
unsafe impl Host for NativeHost {
    #[cfg(test)]
    fn allocate_owner(layout: core::alloc::Layout) -> *mut u8 {
        tests::allocate_owner(layout)
    }

    fn lock(&self) {
        unsafe { (self.app.runtime.model_lock)() };
    }
    fn unlock(&self) {
        unsafe { (self.app.runtime.model_unlock)() };
    }
    fn enter(&self) {
        #[cfg(not(any(feature = "app-test", test)))]
        super::network_log(self.app, b"Entering activity: NetworkModeSelection");
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (self.app.legacy.enter)(self.object.as_ptr())
        };
    }
    fn exit(&self) {
        #[cfg(not(any(feature = "app-test", test)))]
        super::network_log(self.app, b"Exiting activity: NetworkModeSelection");
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (self.app.legacy.exit)(self.object.as_ptr())
        };
    }
    fn count(&self) -> u16 {
        self.rows().count
    }
    fn layout(&self) -> Layout {
        #[cfg(not(any(feature = "app-test", test)))]
        {
            let mut out = Layout::default();
            super::settings::sample_layout(&mut out);
            out
        }
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            let mut out = core::mem::MaybeUninit::uninit();
            (XP_NETWORK_MODES_PHYSICAL.layout)(self.object.as_ptr(), out.as_mut_ptr());
            out.assume_init()
        }
    }
    fn with_resources<R>(&self, consume: impl FnOnce(&mut dyn Resources) -> R) -> R {
        consume(&mut Labels {
            rows: &self.rows(),
            app: self.app.resources,
        })
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    )))]
    type Painted<'a> = super::scene::Painted<'a>;
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    type Painted<'a> = super::startup::replay::menu::Painted;
    #[inline(never)]
    fn paint<'a>(&self, scene: &'a Scene<'_>, _spare: &mut [Command]) -> Option<Self::Painted<'a>> {
        unsafe extern "C" fn valid(context: *mut c_void, handle: u32, generation: u32) -> u8 {
            unsafe { &*context.cast::<NativeHost>() }
                .valid(handle, generation)
                .into()
        }
        unsafe extern "C" fn paint(
            context: *mut c_void,
            _: *const GlyphTarget,
            command: *const Command,
            clip: Rect,
        ) {
            let host = unsafe { &*context.cast::<NativeHost>() };
            // The scene borrows the host and active target under the render lock.
            let command = unsafe { &*command };
            let app = host.app.resources;
            match command.resource {
                HEADER => {
                    // The band owner freezes the File Transfer header before replay.
                    #[cfg(any(feature = "app-test", not(feature = "band-only")))]
                    let title = unsafe { app.translate(xp_core::i18n::ids::STR_FILE_TRANSFER) };
                    #[cfg(not(any(feature = "app-test", feature = "band-only")))]
                    unsafe {
                        super::header::reader(command.rect, title, false)
                    };
                    #[cfg(feature = "app-test")]
                    unsafe {
                        (host.app.epub.child_drawing.header)(command.rect, title, 0)
                    }
                }
                FOOTER => {
                    let labels = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
                        .map(|key| unsafe { app.translate_terminated(key) });
                    unsafe { app.draw_footer(&labels) };
                }
                handle => {
                    let rows = host.rows();
                    let labels = Labels { rows: &rows, app };
                    if command.kind == xp_ui::scene::Kind::Bitmap as u8 {
                        if let Some(bits) = labels.icon(handle) {
                            #[cfg(not(test))]
                            unsafe {
                                super::icons::network(bits, command.rect, clip, command.paint)
                            };
                            #[cfg(test)]
                            tests::icon(bits, command);
                        }
                    } else if let Ok(text) = labels.text(handle) {
                        unsafe { app.draw_text(command, clip, text) };
                    }
                }
            }
        }
        let resources = Paint {
            context: (self as *const Self).cast_mut().cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            resource: Some(paint),
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        self.recorded.set(scene.commands.len() as u8);
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        return unsafe {
            super::startup::replay::menu::present(
                self.app,
                scene,
                super::startup::replay::menu::Operands {
                    network: Some(self.rows()),
                    labels: [core::ptr::null(); 6],
                },
                (_spare.as_mut_ptr(), _spare.len()),
                &resources,
            )
        };
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        )))]
        unsafe {
            super::scene::present(
                self.app.resources,
                super::scene::SimpleScreen::NetworkModes,
                core::ptr::null(),
                scene,
                &resources,
                scene.refresh,
            )
        }
    }
    fn refresh(&self, refresh: Refresh) {
        unsafe { (self.app.resources.refresh)(refresh as u8) };
    }
    fn request_update(&self) {
        self.app.request(false);
    }
    fn haptic(&self) {
        unsafe { (self.app.runtime.touch_feedback)(0) };
    }
    fn complete(&self, cancelled: bool, mode: u8) {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        // Back can restart Home when the Wi-Fi child has activated the radio.
        self.handoff_on_exit.set(cancelled || mode == 0);
        #[cfg(not(any(feature = "app-test", test)))]
        {
            let selected = if cancelled {
                255
            } else {
                self.menu.mode(mode.into()).map_or(255, |m| m as u8)
            };
            self.result.set(selected);
        }
        #[cfg(test)]
        unsafe {
            (XP_NETWORK_MODES_PHYSICAL.prepare_result_retire_n8)(
                self.object.as_ptr(),
                cancelled.into(),
                mode,
            )
        };
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn scroll_diagnostic(&self, delta: i32) {
        #[cfg(not(any(feature = "app-test", test)))]
        xp_mode_scroll(delta, self.count());
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (XP_NETWORK_MODES_PHYSICAL.scroll_diagnostic)(delta, self.count())
        };
    }
    fn scene_diagnostic(&self, invalid: bool) {
        #[cfg(not(any(feature = "app-test", test)))]
        xp_mode_scene_error(invalid);
        #[cfg(any(feature = "app-test", test))]
        unsafe {
            (XP_NETWORK_MODES_PHYSICAL.scene_diagnostic)(invalid.into())
        };
    }
}

#[cfg(not(any(feature = "app-test", test)))]
#[inline(never)]
pub(super) fn select() -> Option<super::Owner> {
    let app = app()?;
    let host = NativeHost {
        app,
        menu: ModeRows::snapshot(app)?,
        result: Cell::new(255),
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        handoff_on_exit: Cell::new(false),
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        recorded: Cell::new(0),
    };
    Modes::try_new(host).map(|m| super::Owner::NetworkModes(StableOwner::from(m)))
}
#[cfg(not(any(feature = "app-test", test)))]
pub(super) fn result(target: NonNull<Modes>) -> u8 {
    unsafe { target.as_ref() }.host().result.get()
}

#[cfg(any(feature = "app-test", test))]
#[inline(never)]
pub(super) fn create(object: NonNull<c_void>) -> Option<StableOwner<Modes>> {
    let owner = Modes::try_new(NativeHost {
        app: app()?,
        object,
        adopted: Cell::new(false),
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        handoff_on_exit: Cell::new(false),
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        recorded: Cell::new(0),
    })?;
    let owner = StableOwner::from(owner);
    owner.host().adopted.set(true);
    Some(owner)
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<NativeHost>() == 12);
    assert!(core::mem::size_of::<Modes>() == 1040);
    assert!(core::mem::align_of::<Modes>() == 4);
    #[cfg(any(feature = "app-test", test))]
    assert!(core::mem::size_of::<Physical>() == if cfg!(test) { 20 } else { 16 });
};

// Outlined dispatch keeps this screen's scratch out of shared App frames.
#[inline(never)]
pub(super) fn facts(target: NonNull<Modes>) -> abi::LegacyFacts {
    unsafe { target.as_ref() }.host().facts()
}
#[cfg(any(feature = "app-test", test))]
#[inline(never)]
pub(super) fn object(target: NonNull<Modes>) -> NonNull<c_void> {
    unsafe { target.as_ref() }.host().object()
}
#[inline(never)]
pub(super) fn enter(target: NonNull<Modes>) {
    unsafe { target.as_ref() }.enter();
}
#[inline(never)]
pub(super) fn exit(target: NonNull<Modes>) {
    let modes = unsafe { target.as_ref() };
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    {
        if modes.host().handoff_on_exit.get() {
            unsafe {
                kept::keep(
                    modes.commands().cast(),
                    modes.host().recorded.get(),
                    modes.rendered_state(),
                )
            };
        }
        super::scene::shown_list::withdraw(modes.commands());
    }
    modes.exit();
}
#[inline(never)]
pub(super) fn input(target: NonNull<Modes>, input: xp_ui::model::Input) {
    unsafe { target.as_ref() }.input(input);
}
#[inline(never)]
pub(super) fn render(target: NonNull<Modes>) -> bool {
    let modes = unsafe { target.as_ref() };
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    super::scene::shown_list::withdraw(modes.commands());
    modes.render()
}

#[cfg(test)]
mod tests;

#[cfg(feature = "app-test")]
mod capture;

// The comparison build exports the callbacks but keeps no list.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
#[cfg_attr(feature = "simple-band-compare", allow(dead_code))]
mod kept;
