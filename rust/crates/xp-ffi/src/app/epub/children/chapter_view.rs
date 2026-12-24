#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
use super::menu_underlay::RowLabels as Labels;
use super::{
    chapters::{Window, ROWS},
    list::{self as drawing, Rows},
    owned::Chapters,
    physical::Physical,
};
use crate::app::{abi, resources::Text};
use core::ffi::c_void;
use xp_core::i18n::ids::{STR_NO_CHAPTERS, STR_SELECT_CHAPTER};
use xp_ui::{
    reader_chrome::{
        list,
        runtime::{RowSlot, ThemeMode},
    },
    scene::Error,
};

// The production implementation borrows the retained session's resource guard.
// False means label storage failed; TOC read failures use the book's normal fallback.
pub(super) trait ChapterBook {
    fn count(&self) -> Option<i32>;
    fn label(&mut self, index: i32, text: &mut Text) -> bool;
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) use crate::app::row_presenter::chapter_cuts::Cuts;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
const _: () = assert!(ROWS == 24);
/// The cuts that the commands of the shown list hold between two updates.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
mod saved {
    use super::{Cuts, RowSlot, Window, ROWS};
    use xp_ui::scene::{Command, Kind};

    pub(super) fn reset(cuts: &mut Cuts, window: &Window) {
        cuts.first = RowSlot::Label.encode(window.first().unwrap_or_default() as u16);
        cuts.stride = 4;
        cuts.generation = 0;
        cuts.lengths.fill(0);
    }
    fn slot(cuts: &Cuts, c: &Command) -> Option<usize> {
        let offset = c.resource.checked_sub(cuts.first)?;
        (c.kind == Kind::TextHandle as u8
            && c.max_lines == 1
            && c.align == 0
            && offset % 4 == 0
            && offset / 4 < ROWS as u32)
            .then_some((offset / 4) as usize)
    }
    fn same(cuts: &Cuts, c: &Command) -> bool {
        cuts.font == c.font && cuts.style == c.style && cuts.width == c.rect.w
    }
    #[inline(never)]
    pub(super) fn read(cuts: &mut Cuts, commands: &mut [Command], window: &Window) {
        reset(cuts, window);
        let Some(clear) = commands.first_mut() else {
            return;
        };
        let count = core::mem::take(&mut clear.resource) as usize;
        cuts.generation = u32::from(clear.text_start) | (u32::from(clear.text_len) << 16);
        let Some(rows) = commands.get(1..count) else {
            return;
        };
        for c in rows {
            if c.text_len == 0 {
                continue;
            }
            if let Some(i) = slot(cuts, c) {
                if cuts.width == 0 {
                    cuts.font = c.font;
                    cuts.style = c.style;
                    cuts.width = c.rect.w;
                }
                if same(cuts, c) {
                    cuts.lengths[i] = c.text_len;
                }
            }
        }
    }
    #[inline(never)]
    pub(super) fn save(cuts: &Cuts, commands: &mut [Command], count: u16) {
        if cuts.generation == 0 || count == 0 {
            return;
        }
        let clear = &mut commands[0];
        clear.resource = u32::from(count);
        clear.text_start = cuts.generation as u16;
        clear.text_len = (cuts.generation >> 16) as u16;
        for c in &mut commands[1..usize::from(count)] {
            if let Some(i) = slot(cuts, c) {
                if same(cuts, c) {
                    c.text_len = cuts.lengths[i];
                }
            }
        }
    }
}
struct ChapterRows<'a> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    cuts: *mut Cuts,
    services: &'a abi::Resources,
    #[cfg(feature = "app-test")]
    physical: &'a Physical,
    book: &'a mut dyn ChapterBook,
    window: &'a mut Window,
    total: i32,
    present: bool,
    font: i32,
}
#[cfg(feature = "app-test")]
unsafe extern "C" fn prewarm_label(context: *const c_void, index: u32) -> abi::Text {
    let window = unsafe { &*context.cast::<Window>() };
    window
        .labels()
        .get(index as usize)
        .map_or(abi::Text::from_terminated(b"\0"), Text::wire)
}
fn chapter_text(
    window: &Window,
    services: &abi::Resources,
    present: bool,
    handle: u32,
) -> Option<abi::Text> {
    match handle {
        list::HEADER => Some(unsafe { services.translate(STR_SELECT_CHAPTER) }),
        list::EMPTY => Some(if present {
            unsafe { services.translate(STR_NO_CHAPTERS) }
        } else {
            abi::Text::from_terminated(b"\0")
        }),
        1..list::HEADER => {
            let (index, slot) = RowSlot::decode(handle)?;
            if slot != RowSlot::Label {
                return None;
            }
            window.label(i32::from(index)).map(Text::wire)
        }
        _ => None,
    }
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline]
pub(super) fn replay_label(
    window: &Window,
    services: &abi::Resources,
    present: bool,
    handle: u32,
) -> *const u8 {
    drawing::data(chapter_text(window, services, present, handle))
}
impl Rows for ChapterRows<'_> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn chapter_cuts(&self) -> *mut Cuts {
        self.cuts
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn present(&self) -> bool {
        self.present
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn replay_labels(&self) -> Labels {
        Labels::Chapters(&*self.window, self.services, self.present)
    }

    fn text(&self, handle: u32) -> Option<abi::Text> {
        chapter_text(self.window, self.services, self.present, handle)
    }
}
impl list::Resources for ChapterRows<'_> {
    fn window(&mut self, first: u16, _: u16) -> Result<(), Error> {
        let before = (self.window.first(), self.window.labels().len());
        if !self
            .window
            .refresh(self.total, i32::from(first), |index, text| {
                self.book.label(index, text)
            })
        {
            return Err(Error::Invalid);
        }
        if before != (self.window.first(), self.window.labels().len()) {
            // A refill replaces the label bytes even if a later pass returns to the same first row.
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            if let Some(cuts) = unsafe { self.cuts.as_mut() } {
                saved::reset(cuts, self.window);
            }
            #[cfg(feature = "app-test")]
            unsafe {
                (self.physical.prewarm_rows)(
                    self.font,
                    (self.window as *const Window).cast(),
                    prewarm_label,
                    self.window.labels().len() as u32,
                )
            };
            #[cfg(not(feature = "app-test"))]
            unsafe {
                prewarm(self.services, self.font, self.window)
            };
        }
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<list::Row, Error> {
        self.window.label(i32::from(index)).ok_or(Error::Invalid)?;
        Ok(list::Row {
            label: RowSlot::Label.encode(index),
            ..Default::default()
        })
    }
    fn width(&mut self, handle: u32, font: i32, style: u8) -> Result<i32, Error> {
        drawing::width(self.services, self.text(handle), font, style)
    }
    fn height(
        &mut self,
        handle: u32,
        font: i32,
        style: u8,
        lines: u8,
        width: i16,
    ) -> Result<i32, Error> {
        drawing::height(self.services, self.text(handle), font, style, lines, width)
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        drawing::line(self.services, font)
    }
}
impl Chapters {
    /// Entry has exclusive ownership under the parent's resource guard.
    pub(super) unsafe fn enter(
        &self,
        services: &'static abi::Resources,
        physical: &Physical,
    ) -> bool {
        let frame = unsafe { &mut *self.frame.get() };
        frame.list.forget_source();
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if let Some(clear) = frame.list.commands.as_mut_slice().first_mut() {
            clear.resource = 0;
        }
        if !frame.list.commands.recover(services) {
            return false;
        }
        unsafe { physical.clear_font_cache(services.font_owner) };
        true
    }
    /// Caller holds the render lifetime lock and the book's resource guard.
    #[inline(never)]
    pub(super) unsafe fn render(
        &self,
        services: &'static abi::Resources,
        physical: &Physical,
        book: &mut dyn ChapterBook,
    ) -> Result<u16, Error> {
        let frame = unsafe { &mut *self.frame.get() };
        frame.list.forget_source();
        let total = book.count();
        let Some(count) = u16::try_from(total.unwrap_or(0)).ok() else {
            self.model.with(|model| model.painted(None));
            return Err(Error::Invalid);
        };
        let snapshot = self.model.with(|model| model.state);
        let sampled =
            unsafe { physical.sample_theme(services, &mut frame.list.theme, ThemeMode::List) };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        let mut cuts = Cuts::default();
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        saved::read(&mut cuts, frame.list.commands.as_mut_slice(), &frame.window);
        let mut rows = ChapterRows {
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            cuts: &raw mut cuts,
            services,
            #[cfg(feature = "app-test")]
            physical,
            book,
            window: &mut frame.window,
            total: i32::from(count),
            present: total.is_some(),
            font: frame.list.theme.body_font,
        };
        let result = sampled.and_then(|()| unsafe {
            frame.list.paint(
                snapshot,
                list::Screen::Chapters,
                services,
                physical,
                &mut rows,
                count,
                ROWS as u16,
                true,
            )
        });
        self.model
            .with(|model| model.painted(result.as_ref().ok().map(|paint| paint.frame)));
        if let Ok(prepared) = &result {
            unsafe { (services.refresh)(prepared.list.refresh as u8) };
        }
        let n = result.map(|prepared| prepared.list.command_count)?;
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        saved::save(&cuts, frame.list.commands.as_mut_slice(), n);
        Ok(n)
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl super::menu_underlay::ChapterNavigation {
    #[inline(never)]
    pub(super) unsafe fn rows(&self, delivery: *mut c_void) -> Option<bool> {
        use crate::app::{app, Target};
        let Target::Epub(reader) = app()?.navigation.current()? else {
            return None;
        };
        if !core::ptr::eq(reader.as_ptr(), self.parent) {
            return None;
        }
        // The parent is current and the caller holds the render lock through delivery.
        let parent = unsafe { reader.as_ref() };
        let access = unsafe { parent.borrowed_resources() };
        let mut book = super::chapter_book::GuardedBook(&access);
        let total = book.count()?;
        let mut frame = unsafe {
            super::owned::allocate(|out: *mut super::owned::ChapterFrame| {
                super::owned::ListFrame::initialize(core::ptr::addr_of_mut!((*out).list), 32);
                Window::initialize(core::ptr::addr_of_mut!((*out).window));
            })
        }?;
        let physical = &parent.leaves.child_drawing;
        unsafe {
            physical
                .sample_theme(parent.resources, &mut frame.list.theme, ThemeMode::List)
                .ok()?
        };
        let mut snapshot = xp_ui::reader_chrome::ListModel::new(self.selected);
        snapshot.list.top = self.top;
        snapshot.list.active = self.active;
        snapshot.list.follow = 0;
        let mut rows = ChapterRows {
            cuts: core::ptr::null_mut(),
            services: parent.resources,
            #[cfg(feature = "app-test")]
            physical,
            book: &mut book,
            window: &mut frame.window,
            total,
            present: true,
            font: frame.list.theme.body_font,
        };
        let scene = unsafe {
            frame.list.build_scene(
                snapshot,
                list::Screen::Chapters,
                parent.resources,
                &mut rows,
                total.try_into().ok()?,
                ROWS as u16,
            )
        }
        .ok()?;
        Some(super::menu_underlay::deliver_navigation(
            &frame.list,
            scene.command_count,
            &mut rows,
            parent.resources,
            list::Screen::Chapters,
            core::ptr::null(),
            delivery,
        ))
    }
}

#[cfg(not(feature = "app-test"))]
unsafe fn prewarm(services: &abi::Resources, font: i32, window: &Window) {
    let owner = services
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    if (*owner).registry.fallback(font) == 0 {
        return;
    }
    let provider = crate::font_registry::xp_font_registry_provider(owner.cast());
    let mut fallback = font;
    for text in window.labels() {
        if text.is_empty() {
            continue;
        }
        let bytes = text.bytes();
        let len = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        let text = text.wire();
        fallback = crate::textm::xp_native_resolve(&provider, font, text.data, len, 0);
        if fallback != font {
            break;
        }
    }
    if fallback == font || crate::font_sd::control(owner).face(fallback).is_none() {
        return;
    }
    unsafe extern "C" fn row(context: *const c_void, index: u32) -> *const u8 {
        let window = &*context.cast::<Window>();
        window
            .labels()
            .get(index as usize)
            .map_or(c"…".as_ptr().cast(), |text| text.wire().data)
    }
    crate::font_sd::xp_sd_font_prewarm(
        owner,
        fallback,
        row,
        (window as *const Window).cast(),
        window.labels().len() as u32 + 1,
        1,
        0,
        0,
        1,
    );
}
