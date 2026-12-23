use super::{
    owned::{ListFrame, ListPublication},
    physical::Physical,
};
use crate::app::abi;
use core::ffi::c_void;
use xp_core::{glyph::GlyphTarget, i18n::ids::*};
use xp_ui::{
    ffi::{Paint, SceneView},
    reader_chrome::{
        self, hits, list,
        runtime::{ListRequest, PreparedList},
    },
    scene::{Command, Error, Rect, Refresh},
};

pub(super) trait Rows: list::Resources {
    fn text(&self, handle: u32) -> Option<abi::Text>;
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn chapter_cuts(&self) -> *mut super::chapter_view::Cuts {
        core::ptr::null_mut()
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn present(&self) -> bool {
        true
    }
    fn valid(&self, handle: u32) -> bool {
        self.text(handle).is_some()
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn replay_labels(&self) -> super::menu_underlay::RowLabels;
    #[cfg(any(feature = "app-test", not(feature = "band-only")))]
    fn header_list(&self) -> u8 {
        1
    }
    fn paint_special(&self, _: &Command, _: Rect) -> bool {
        false
    }
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::app) struct HeaderSample {
    pub percentage: u16,
    pub charging: u8,
    pub clock: [u8; 10],
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
#[repr(C)]
pub(in crate::app) struct BandResources<K = list::Screen> {
    pub text: unsafe extern "C" fn(*mut c_void, u32) -> *const u8,
    pub frozen: *const HeaderSample,
    pub observed: *mut HeaderSample,
    pub kind: K,
    pub flags: u8,
    pub storage: *mut c_void,
    /// Files and Library only, together with an empty replay.
    pub labels: ReplayLabels,
    pub replay: Option<crate::app::scene::list::Replay>,
    pub delivery: *mut c_void,
    pub overlay_count: u16,
    pub cuts: *mut super::chapter_view::Cuts,
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
#[derive(Clone, Copy)]
#[repr(C)]
pub(in crate::app) struct ReplayLabels {
    pub owner: *const c_void,
    pub context: *const c_void,
    pub text: Option<unsafe extern "C" fn(*const c_void, *const c_void, u32, u8) -> *const u8>,
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl ReplayLabels {
    /// Rust keeps the record. Native copies no label operands.
    pub(super) const NONE: Self = Self {
        owner: core::ptr::null(),
        context: core::ptr::null(),
        text: None,
    };
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(super) fn data(text: Option<abi::Text>) -> *const u8 {
    text.map_or(core::ptr::null(), |v| v.data)
}
pub(super) struct Drawing<'a> {
    pub(super) rows: &'a mut dyn Rows,
    pub(super) services: &'a abi::Resources,
    #[cfg(feature = "app-test")]
    pub(super) physical: &'a Physical,
}
impl Drawing<'_> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    pub(super) unsafe extern "C" fn label(context: *mut c_void, handle: u32) -> *const u8 {
        let this = unsafe { &*context.cast::<Self>() };
        this.rows.text(handle).map_or(core::ptr::null(), |t| t.data)
    }
    pub(super) unsafe extern "C" fn valid(
        context: *mut c_void,
        handle: u32,
        generation: u32,
    ) -> u8 {
        let this = unsafe { &*context.cast::<Self>() };
        u8::from(generation == 1 && (handle == list::FOOTER || this.rows.valid(handle)))
    }
    pub(super) unsafe extern "C" fn paint(
        context: *mut c_void,
        _: *const GlyphTarget,
        command: *const Command,
        clip: Rect,
    ) {
        let this = unsafe { &*context.cast::<Self>() };
        let command = unsafe { &*command };
        if this.rows.paint_special(command, clip) {
            return;
        }
        match command.resource {
            list::HELP => {
                if let Some(label) = this.rows.text(list::HELP) {
                    unsafe { paint_help(this.services, command, clip, label) };
                }
            }
            list::HEADER => {
                // Band owners already captured the header when freezing the scene.
                #[cfg(any(feature = "app-test", not(feature = "band-only")))]
                if let Some(title) = this.rows.text(list::HEADER) {
                    #[cfg(not(feature = "app-test"))]
                    unsafe {
                        crate::app::header::reader(
                            command.rect,
                            title,
                            this.rows.header_list() != 0,
                        )
                    };
                    #[cfg(feature = "app-test")]
                    unsafe {
                        (this.physical.header)(command.rect, title, this.rows.header_list())
                    };
                }
            }
            list::FOOTER => {
                let labels = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
                    .map(|key| unsafe { this.services.translate_terminated(key) });
                unsafe { this.services.draw_footer(&labels) };
            }
            handle => {
                if let Some(text) = this.rows.text(handle) {
                    unsafe { this.services.draw_text(command, clip, text) };
                }
            }
        }
    }
}

// Help reserves the list's line height but uses the fixed tiny font and the
// full oriented screen for centering. Only the truncation limit uses the inset.
#[inline(never)]
unsafe fn paint_help(services: &abi::Resources, command: &Command, clip: Rect, label: abi::Text) {
    use xp_ui::network::wifi_resources::{text, SmallZ};

    let mut theme = core::mem::MaybeUninit::uninit();
    (services.theme_snapshot)(theme.as_mut_ptr(), core::ptr::null_mut());
    let theme = theme.assume_init_ref();
    let font = theme.tiny_font;
    let limit = i32::from(command.rect.w) - 2 * i32::from(theme.side_padding);
    // Translations already lend the terminator. Only overflow needs writable bytes.
    let mut line: SmallZ = SmallZ::new();
    let fitted = if limit <= 0 {
        abi::Text::from_terminated(b"\0")
    } else if services.text_width(label, font, 0) <= limit {
        label
    } else {
        let bytes = label.bytes().unwrap_or_default();
        if line.try_reserve(bytes.len() + 3).is_err()
            || text::truncate(&mut line, bytes, limit, |z| {
                services.text_width(abi::Text::from_terminated(z), font, 0)
            })
            .is_err()
        {
            return;
        }
        abi::Text::from_terminated(line.as_z())
    };
    let x = (i32::from(theme.screen.w) - services.text_width(fitted, font, 0)) / 2;
    let plain = Command {
        kind: xp_ui::scene::Kind::TextHandle as u8,
        resource: list::HELP,
        font,
        rect: Rect {
            x: x as i16,
            y: command.rect.y,
            ..Default::default()
        },
        ..Default::default()
    };
    services.draw_text(&plain, clip, fitted);
}

pub(super) struct Presentation<'a> {
    pub(super) list: PreparedList,
    pub(super) frame: &'a ListFrame,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    pub(super) header: Option<HeaderSample>,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    _source: crate::app::scene::Painted<'a>,
}
impl ListFrame {
    /// Exclusive render scratch; rows and callbacks remain borrowed for this paint.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) unsafe fn paint(
        &mut self,
        snapshot: reader_chrome::ListModel,
        kind: list::Screen,
        services: &'static abi::Resources,
        _physical: &Physical,
        rows: &mut dyn Rows,
        count: u16,
        capacity: u16,
        allow_bands: bool,
    ) -> Result<Presentation<'_>, Error> {
        let prepared =
            unsafe { self.build_scene(snapshot, kind, services, rows, count, capacity) }?;
        let view = SceneView {
            commands: self.commands.as_slice().as_ptr(),
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count: prepared.command_count,
            text_len: 0,
            interaction_count: 0,
            refresh: Refresh::None as u8,
            reserved: 0,
        };
        let mut drawing = Drawing {
            rows,
            services,
            #[cfg(feature = "app-test")]
            physical: _physical,
        };
        let paint = Paint {
            context: (&mut drawing as *mut Drawing<'_>).cast(),
            clear: None,
            text: None,
            resource_valid: Some(Drawing::valid),
            resource: Some(Drawing::paint),
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if allow_bands {
            let scene = xp_ui::scene::Scene {
                commands: &self.commands.as_slice()[..usize::from(view.command_count)],
                text: &[],
                interactions: &[],
                generation: 1,
                refresh: Refresh::None,
            };
            let mut sample = HeaderSample::default();
            let args = BandResources {
                text: Drawing::label,
                frozen: core::ptr::null(),
                observed: if kind == list::Screen::Menu {
                    &raw mut sample
                } else {
                    core::ptr::null_mut()
                },
                kind,
                flags: u8::from(count == 0) | (u8::from(drawing.rows.present()) << 1),
                storage: (&raw mut self.theme).cast(),
                labels: ReplayLabels::NONE,
                replay: super::menu_underlay::REPLAY,
                delivery: core::ptr::null_mut(),
                overlay_count: 0,
                cuts: drawing.rows.chapter_cuts(),
            };
            if let Some(source) = unsafe {
                crate::app::scene::try_bands(
                    &scene,
                    crate::app::scene::SimpleScreen::ReaderList,
                    core::ptr::from_ref(&args).cast(),
                    core::mem::size_of_val(&args),
                    &view,
                    &paint,
                )
            } {
                unsafe {
                    super::menu_underlay::retain(
                        args.storage,
                        args.kind,
                        args.flags & 1 != 0,
                        &view,
                        &*drawing.rows,
                    )
                };
                return Ok(Presentation {
                    list: prepared,
                    frame: self,
                    header: (kind == list::Screen::Menu).then_some(sample),
                    _source: source,
                });
            };
        }
        let _ = allow_bands;
        if unsafe { crate::app::scene::paint(services, &view, &paint) } == 0 {
            return Err(Error::Invalid);
        }
        Ok(Presentation {
            list: prepared,
            frame: self,
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            header: None,
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            _source: crate::app::scene::Painted::buffered(),
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn build_scene(
        &mut self,
        snapshot: reader_chrome::ListModel,
        kind: list::Screen,
        services: &'static abi::Resources,
        rows: &mut dyn Rows,
        count: u16,
        capacity: u16,
    ) -> Result<PreparedList, Error> {
        self.consumed_scroll = snapshot.list.pending_scroll;
        if !self.commands.recover(services) {
            return Err(Error::Capacity);
        }
        let request = ListRequest {
            snapshot: &snapshot,
            kind,
            theme: &self.theme,
            count,
            window_capacity: capacity,
            generation: 1,
        };
        loop {
            match request.prepare(
                self.commands.as_mut_slice(),
                rows,
                &mut self.next,
                &mut self.next_hits,
            ) {
                Err(Error::Capacity) if self.commands.grow(services) => continue,
                result => return result,
            }
        }
    }
}
impl ListPublication {
    pub(super) fn painted(&mut self, result: Option<&ListFrame>) {
        self.ready = result.is_some();
        if let Some(frame) = result {
            self.gate.publish(true);
            self.state
                .list
                .publish(&frame.next.list, frame.consumed_scroll);
            self.hits = frame.next_hits;
        } else {
            self.hits = hits::Layout::default();
            self.gate.reject();
            self.state.list.last_repeat = 0;
        }
    }
}
pub(super) fn width(
    services: &abi::Resources,
    text: Option<abi::Text>,
    font: i32,
    style: u8,
) -> Result<i32, Error> {
    let value = unsafe { services.text_width(text.ok_or(Error::Invalid)?, font, style) };
    if value < 0 {
        Err(Error::Invalid)
    } else {
        Ok(value)
    }
}
pub(super) fn height(
    services: &abi::Resources,
    text: Option<abi::Text>,
    font: i32,
    style: u8,
    lines: u8,
    width: i16,
) -> Result<i32, Error> {
    let value = i32::from(unsafe {
        services.wrapped_height(text.ok_or(Error::Invalid)?, font, width, style, lines)
    });
    if value < 0 {
        Err(Error::Invalid)
    } else {
        Ok(value)
    }
}
pub(super) fn line(services: &abi::Resources, font: i32) -> Result<i32, Error> {
    let value = unsafe { services.line_height(font) };
    if value < 0 {
        Err(Error::Invalid)
    } else {
        Ok(value)
    }
}
