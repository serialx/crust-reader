// SAFETY(unsafe_code): Model and render locks serialize native services. Each producer seals the backing of its picture through withdrawal.
pub(in crate::app) mod bank;
use super::super::{settings::NativeHost, App};
use bank::Frozen;
use xp_ui::{
    scene::Error,
    settings::{
        root::Host,
        view::{Resources, Row},
    },
};

pub(in crate::app) struct Rows<'a> {
    entries: Frozen<'a>,
    host: NativeHost,
}
fn metric(n: i32) -> Result<i32, Error> {
    (0..=32767).contains(&n).then_some(n).ok_or(Error::Invalid)
}
impl<'a> Rows<'a> {
    pub(in crate::app) fn borrow(app: &'static App, entries: Frozen<'a>) -> Self {
        Self {
            entries,
            host: NativeHost { app },
        }
    }
}
impl Resources for Rows<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        self.entries.row(index)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        metric(self.host.width(self.entries.text(h)?, f, b))
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        metric(self.host.height(self.entries.text(h)?, f, b, n, w))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        metric(self.host.line(f))
    }
}

use super::painter::Canvas;
use crate::app::{
    abi, app,
    resources::Label,
    settings::{sample_layout, xp_settings_shell_theme_reload, NativeMemory},
};

use core::{alloc::Layout as Allocation, ffi::CStr, fmt::Write};
use xp_core::i18n::ids::*;
use xp_ui::{
    scene::{Command, Rect, Refresh, Scene},
    settings::{
        root::{Commands, Log, Memory, Resources as RootResources},
        view::Layout,
    },
};

/// The record of a settings screen lies behind the commands of its picture.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
unsafe impl super::shown_list::Record for xp_ui::settings::root::Commands<NativeMemory> {
    unsafe fn extent(this: *const Self) -> (*const u8, usize) {
        let bytes = (*this).allocation().size();
        ((*this).pointer().cast_const().cast(), bytes)
    }
}
unsafe impl Memory for NativeMemory {
    #[cfg(all(crust_shipping, feature = "display-uc8253"))]
    fn list_layout(commands: Allocation) -> Allocation {
        crate::app::settings::painted::recorded::storage(commands).0
    }
    fn allocate(layout: Allocation) -> *mut u8 {
        assert!(layout.align() <= core::mem::align_of::<usize>());
        use core::ptr::{self, NonNull};
        let allocate = app().expect("settings App").resources.buffer_allocate;
        let bytes = layout.size();
        // SAFETY: A successful allocation gives exclusive access to exactly
        // this extent. Initialize it before handing it to the command arena.
        unsafe {
            NonNull::new(allocate(abi::MEMORY_DEFAULT, bytes))
                .inspect(|p| p.as_ptr().write_bytes(0, bytes))
                .map_or(ptr::null_mut(), NonNull::as_ptr)
        }
    }
    unsafe fn release(p: *mut u8, _: Allocation) {
        unsafe { (app().expect("settings App").resources.buffer_release)(abi::MEMORY_DEFAULT, p) };
    }
}

#[inline(always)]
pub(in crate::app) fn sample(facts: &mut xp_ui::utility::Facts, out: &mut Layout) {
    // SAFETY: Both outputs are exclusive during this synchronous sample.
    unsafe { crust_platform::settings_metrics(facts, out) };
}
fn text(value: &CStr) -> abi::Text {
    Label::new(value.to_bytes_with_nul()).wire()
}
unsafe impl Host for NativeHost {
    type Memory = NativeMemory;
    fn lock(&self) -> impl Drop + '_ {
        crust_platform::model_lock()
    }
    fn translate(&self, id: u16) -> &'static CStr {
        let value = self.app.resources.label(id).wire();
        if value.len == 0 {
            c""
        } else {
            // SAFETY: Nonempty translations include a trailing NUL.
            unsafe { CStr::from_ptr(value.data.cast()) }
        }
    }
    fn layout(&self, out: &mut Layout) {
        sample_layout(out);
    }
    fn width(&self, value: &CStr, font: i32, style: u8) -> i32 {
        // SAFETY: The host measures the borrowed string synchronously.
        unsafe { self.app.resources.text_width(text(value), font, style) }
    }
    fn height(&self, value: &CStr, font: i32, style: u8, lines: u8, width: i16) -> i32 {
        Canvas(self.app.resources)
            .height(
                Label::new(value.to_bytes_with_nul()),
                font,
                width,
                style,
                lines,
            )
            .into()
    }
    fn line(&self, font: i32) -> i32 {
        // SAFETY: The current font table stays installed during layout.
        unsafe { self.app.resources.line_height(font) }
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    )))]
    type Painted<'a> = super::Painted<'a>;
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    type Painted<'a> = crate::app::startup::replay::menu::Painted;
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        arena: &'a Commands<Self::Memory>,
        labels: &[&'static CStr; 6],
        resources: &mut impl RootResources,
    ) -> Option<Self::Painted<'a>> {
        super::painter::Binding::new(resources).root(self.app, scene, arena, labels)
    }
    fn text(&self, command: &Command, clip: Rect, value: &CStr) {
        Canvas(self.app.resources).text(command, clip, Label::new(value.to_bytes_with_nul()));
    }
    fn chrome(&self, command: &Command, clip: Rect, _title: &CStr, icon: u8) {
        if icon == 0 {
            // SAFETY: The locked header borrows the title and version synchronously.
            #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
            unsafe {
                crate::app::header::with_right_label(
                    command.rect,
                    text(_title),
                    text(crate::app::startup::version()),
                )
            };
        } else {
            // SAFETY: The render lock covers the active plan or writable target.
            unsafe { crate::app::icons::settings(icon, command.rect, clip, command.paint) };
        }
    }
    // Keep the footer label array off the shared header resource callback stack.
    #[cfg_attr(feature = "simple-band-compare", inline(never))]
    fn footer(&self) {
        let labels = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
            .map(|id| abi::TerminatedText::from_cstr(self.translate(id)));
        Canvas(self.app.resources).footer(&labels);
    }
    fn refresh(&self, refresh: Refresh) {
        Canvas(self.app.resources).refresh(refresh);
    }
    fn request_update(&self) {
        self.app.request(false);
    }
    fn haptic(&self) {
        unsafe { (self.app.runtime.touch_feedback)(0) };
    }
    fn home(&self) {
        self.app.go_home(0, false);
    }
    fn theme_reload(&self) {
        unsafe { xp_settings_shell_theme_reload(false) };
    }
    #[inline(never)]
    fn log(&self, event: Log) {
        if matches!(event, Log::Enter | Log::Exit | Log::Scroll(_))
            && !crate::app::epub::logging::compiled(0)
        {
            return;
        }
        let mut buffer = LogBuffer {
            bytes: [0; 80],
            len: 0,
        };
        let (level, tag, message) = match event {
            Log::Enter => (0, c"ACT", c"Entering activity: SettingsList"),
            Log::Exit => (0, c"ACT", c"Exiting activity: SettingsList"),
            Log::Build => (1, c"RUI", c"Cannot build scene in SettingsList"),
            Log::Paint => (1, c"RUI", c"Invalid scene in SettingsList"),
            Log::Arena(bytes) => {
                write!(&mut buffer, "Cannot allocate {bytes} command bytes")
                    .expect("bounded settings log");
                (1, c"RUI", buffer.message())
            }
            Log::Scroll(delta) => {
                write!(&mut buffer, "SettingsList swipe delta={delta} count=6")
                    .expect("bounded settings log");
                (0, c"LIST", buffer.message())
            }
        };
        unsafe { self.app.epub.log_line(level, text(tag), text(message)) };
    }
}
struct LogBuffer {
    bytes: [u8; 80],
    len: usize,
}
impl Write for LogBuffer {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        let end = self.len + value.len();
        if end >= self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}
impl LogBuffer {
    fn message(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.bytes[..=self.len]).expect("terminated settings log")
    }
}

#[cfg(not(feature = "app-test"))]
mod submission {
    #[cfg(not(feature = "band-only"))]
    use super::{abi, CStr, Canvas, Host, STR_EXAMPLE_BOOK, STR_EXAMPLE_CHAPTER, STR_PREVIEW};
    use super::{bank::Sealed, App, NativeHost, Rows};
    #[cfg(not(feature = "band-only"))]
    use crate::app::scene::{
        self,
        painter::{PaintTarget, Painter},
    };
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    use crate::app::settings::painted::recorded;
    use crate::app::settings::{
        painted::{Arena, Frame},
        PaintedList,
    };
    #[cfg(not(feature = "band-only"))]
    use xp_ui::settings::view;
    pub struct Prepared<'a> {
        arena: core::marker::PhantomData<&'a mut Arena>,
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        bands: Option<recorded::Upload<'a>>,
        refresh: u8,
    }

    impl Prepared<'_> {
        /// The producer still holds RenderLock and keeps the sealed backing until withdrawal.
        pub unsafe fn finish(self, app: &App, refresh: bool) {
            if refresh && self.refresh != 0 {
                (app.resources.refresh)(self.refresh)
            }
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            if let Some(bands) = self.bands {
                bands.finish()
            }
        }
    }

    impl Frame {
        /// The caller has withdrawn the previous source under RenderLock and
        /// keeps this arena and descriptor stable until the next withdrawal.
        #[inline(never)]
        pub unsafe fn prepare<'a>(
            &mut self,
            app: &'static App,
            bank: Sealed<'a, &'a mut PaintedList>,
            arena: &'a mut Arena,
            kind: u8,
            select: u16,
        ) -> Option<Prepared<'a>> {
            let (rows, list) = bank.into_parts();
            let n = list.count;
            let entries = rows.prefix(n)?;
            list.rows = entries.pointer();
            let host = NativeHost { app };
            self.configure(&host, list, kind, select);
            let ready = self.layout_rows(&mut Rows::borrow(app, entries), n, arena)?;
            let scene = ready.scene(arena.pointer());
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            let bands = recorded::prepare(app, list, &scene, arena);
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            let shown = bands.is_some();
            #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
            let shown = false;
            if !shown {
                #[cfg(feature = "band-only")]
                return None;
                #[cfg(not(feature = "band-only"))]
                {
                    let mut loan = Buffered {
                        host,
                        entries,
                        list,
                        layout: self.layout(),
                    };
                    let commands = arena.read().get(..usize::from(scene.command_count))?;
                    if !Canvas(app.resources).submit(&mut loan, commands) {
                        return None;
                    }
                }
            }
            Some(Prepared {
                arena: core::marker::PhantomData,
                #[cfg(all(feature = "display-uc8253", crust_shipping))]
                bands,
                refresh: scene.refresh,
            })
        }
    }

    #[cfg(not(feature = "band-only"))]
    struct Buffered<'a> {
        host: NativeHost,
        entries: scene::list_host::bank::Frozen<'a>,
        list: &'a PaintedList,
        layout: &'a view::Layout,
    }

    #[cfg(not(feature = "band-only"))]
    impl Painter for Buffered<'_> {
        fn valid(&self, id: u32, generation: u32) -> bool {
            id != 0 && generation == 1
        }
        fn paint(
            &mut self,
            _: PaintTarget<'_>,
            c: &xp_ui::scene::Command,
            clip: xp_ui::scene::Rect,
        ) {
            if let Ok(text) = self.entries.text(c.resource) {
                self.host.text(c, clip, text);
                return;
            }
            // SAFETY: Only prepare constructs Buffered, under RenderLock
            // with the descriptor from the same seal as the frozen rows.
            unsafe { self.chrome(c, clip) }
        }
    }

    #[cfg(not(feature = "band-only"))]
    impl Buffered<'_> {
        /// The descriptor must still own the title, hints and any remap captions.
        unsafe fn chrome(&self, c: &xp_ui::scene::Command, clip: xp_ui::scene::Rect) {
            let list = self.list;
            let host = &self.host;
            match c.resource {
                view::HEADER => crate::app::header::reader(
                    c.rect,
                    super::text(CStr::from_ptr(list.title)),
                    false,
                ),
                0x8000_0004..=0x8000_0007 if !list.remap_captions.is_null() => {
                    caption(host, &*list.remap_captions, c, clip);
                }
                view::PREVIEW => preview(host.app, self.layout, clip),
                view::FOOTER if !list.remap_captions.is_null() => {
                    let labels = list.footer.map(|p| super::text(CStr::from_ptr(p)));
                    crate::app::hints::paint_ordered(host.app.resources, &labels, None, true);
                }
                view::FOOTER => {
                    let labels = list
                        .footer
                        .map(|p| abi::TerminatedText::from_cstr(CStr::from_ptr(p)));
                    Canvas(host.app.resources).footer(&labels);
                }

                _ => {}
            }
        }
    }

    #[cfg(not(feature = "band-only"))]
    #[inline(never)]
    unsafe fn caption(
        host: &NativeHost,
        captions: &crate::app::settings::RemapCaptions,
        c: &xp_ui::scene::Command,
        clip: xp_ui::scene::Rect,
    ) {
        use crate::app::text_fit::{fit_label, Fit, Measure};
        use xp_ui::scene::{Command, Kind, Rect};
        let services = host.app.resources;
        let i = (c.resource - 0x8000_0004) as usize;
        let source = CStr::from_ptr(captions.labels[i]).to_bytes();
        let prompt = i == 0;
        let lyra = prompt && matches!(captions.theme, 1 | 2);
        let [small, ui10, ui12] = captions.fonts;
        let font = if lyra {
            ui10
        } else if prompt {
            ui12
        } else {
            small
        };
        let r = c.rect;
        let pad = captions.padding;
        let width = i32::from(r.w - 2 * pad);
        let fit = Fit {
            services: Measure::Resources(services),
            font,
            bold: false,
            width,
        };
        let mut line = [0; crust_app::settings_widgets::buttons::CAPTION_BYTES];
        if source.len() + 4 > line.len() {
            return;
        }
        let len = fit_label(source, &mut line, width, |bytes| fit.measure(bytes));
        let text = super::Label::new(&line[..=len]);
        let x = if prompt {
            r.x + pad
        } else {
            ((i32::from(r.w) - services.text_width(text.wire(), font, 0)) / 2) as i16
        };
        let cmd = Command {
            font,
            rect: Rect {
                x,
                y: r.y + if lyra { 6 } else { 0 },
                ..Default::default()
            },
            ..Default::default()
        };
        Canvas(services).text(&cmd, clip, text);
        if lyra {
            scene::shape(&Command {
                kind: Kind::Line as u8,
                rect: Rect {
                    x: r.x,
                    y: r.y + r.h - 1,
                    w: r.w - 1,
                    h: 0,
                },
                width: 1,
                corners: 15,
                ..Default::default()
            });
        }
    }

    #[cfg(not(feature = "band-only"))]
    #[inline(never)]
    unsafe fn preview(app: &App, l: &view::Layout, clip: xp_ui::scene::Rect) {
        use crate::app::epub::{abi::StatusPhase, status_paint};
        let mut facts = xp_ui::reader::status::Facts::default();
        app.epub.sample_status_facts(&mut facts, StatusPhase::Live);
        facts.screen_height -= i32::from(l.hints_height);
        let r = app.resources;
        let title = match facts.title_mode {
            0 => r.label(STR_EXAMPLE_BOOK).wire(),
            1 => r.label(STR_EXAMPLE_CHAPTER).wire(),
            _ => abi::Text::from_bytes(b""),
        };
        status_paint::preview(facts, title);
        let caption = r.label(STR_PREVIEW);
        let mut cmd = xp_ui::scene::Command {
            font: l.help_font,
            ..Default::default()
        };
        cmd.rect.x = ((i32::from(l.list.screen.w) - r.text_width(caption.wire(), l.help_font, 0))
            / 2) as i16;
        cmd.rect.y = l.list.screen.h - l.preview_height - l.hints_height - 40;
        Canvas(r).text(&cmd, clip, caption);
    }
}
