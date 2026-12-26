//! CatalogUiActivity::render for the shell. Builds the catalog scene from a
//! state snapshot under the render token and the visit lock. X4 paints the
//! buffered scene with the native header, page icons and progress window;
//! X3 records the same scene as a list with catalog leaves, and replays it from
//! the command arena.
use super::{handle, Rows, Screen, Shell, PHYSICAL};
#[cfg(not(feature = "band-only"))]
use crate::app::abi;
use crate::app::koreader_view::replay::Bands;
use crate::app::{
    epub::manual_sync::{
        paint::{metrics, Use},
        XP_READER_SYNC,
    },
    settings::{NativeHost, NativeMemory},
};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
#[cfg(not(feature = "band-only"))]
use xp_ui::{catalog::state::DOWNLOADING, ffi::Paint};
use xp_ui::{
    catalog::{
        driver,
        ffi::{self, DataRow, Services},
        hits::Hits,
        state::{State, BROWSING},
        view::{self, Layout},
    },
    ffi::{Buffer, SceneView},
    model::ListState,
    runtime::Publication as Published,
    scene::{Command, Rect},
    settings::root::{Commands, Host},
};

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use crate::app::{
    abi::Text,
    presentation_source::xp_native_sleep_displayed,
    scene::{
        list::leaves::{Custom, Header, Leaf},
        shown_list::{Describe, ShownList},
    },
};

type Raw = *mut c_void;

/// Render-task data of the last frame. Accessed under the render token.
pub(in crate::app) struct Frame {
    snapshot: State,
    next: ListState,
    hits: Hits,
    title: *const c_char,
    search: bool,
    content: Rect,
    // The digest around the progress window of the shown list, or zero.
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    previous: u32,
    // The header sample of the shown list. A popup keeps it.
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    header: Option<crate::app::epub::children::list::HeaderSample>,
    // CatalogUiActivity::downloadVisit
    download_visit: u32,
    receipt: [usize; 16],
    // CatalogUiActivity::presented: the command count and footer labels of
    // the last list frame. The popup keeps both under its modal.
    base: u16,
    footer: [*const c_char; 4],
    // The presented receipt for this popup render, read before forget.
    presented: *const c_void,
}
impl Frame {
    pub(super) unsafe fn init(p: *mut Self) {
        (&raw mut (*p).snapshot).write(State::default());
        (&raw mut (*p).next).write(ListState::default());
        (&raw mut (*p).hits).write(Hits::default());
        (&raw mut (*p).title).write(ptr::null());
        (&raw mut (*p).search).write(false);
        (&raw mut (*p).content).write(Rect::default());
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        {
            (&raw mut (*p).previous).write(0);
            (&raw mut (*p).header).write(None);
        }
        (&raw mut (*p).download_visit).write(0);
        (&raw mut (*p).receipt).write([0; 16]);
        (&raw mut (*p).base).write(0);
        (&raw mut (*p).footer).write([ptr::null(); 4]);
        (&raw mut (*p).presented).write(ptr::null());
    }
}

fn host() -> NativeHost {
    NativeHost {
        app: crate::app::app().unwrap(),
    }
}
unsafe fn shell<'a, S: Screen>(raw: Raw) -> &'a Shell<S> {
    &*raw.cast::<Shell<S>>()
}
unsafe fn frame<'a, S: Screen>(raw: Raw) -> &'a mut Frame {
    &mut *shell::<S>(raw).frame.get()
}

unsafe extern "C" fn row<S: Screen>(raw: Raw, i: u16, out: *mut DataRow) -> u8 {
    let s = shell::<S>(raw);
    let rows = &*s.rows.get();
    match rows.row(&frame::<S>(raw).snapshot, i) {
        Some(r) => {
            out.write(DataRow {
                label: r.label,
                subtitle: r.subtitle,
                value: r.value,
                heading: r.heading,
            });
            1
        }
        None => 0,
    }
}
unsafe extern "C" fn text<S: Screen>(raw: Raw, h: u32) -> *const c_char {
    let s = shell::<S>(raw);
    s.text(&frame::<S>(raw).snapshot, h)
}
unsafe extern "C" fn width(_: Raw, s: *const c_char, f: i32, b: u8) -> i32 {
    host().width(CStr::from_ptr(s), f, b)
}
unsafe extern "C" fn height(_: Raw, s: *const c_char, f: i32, b: u8, n: u8, w: i16) -> i32 {
    host().height(CStr::from_ptr(s), f, b, n, w)
}
unsafe extern "C" fn line(_: Raw, f: i32) -> i32 {
    host().line(f)
}

fn is_icon(h: u32) -> bool {
    (handle::PAGE_FIRST..=handle::PAGE_LAST).contains(&h)
}

// rustResources().valid
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn valid<S: Screen>(raw: Raw, h: u32, generation: u32) -> u8 {
    u8::from(
        generation == 1
            && (h == handle::HEADER
                || h == handle::FOOTER
                || h == handle::BASE_FOOTER
                || is_icon(h)
                || h == handle::QR
                || !text::<S>(raw, h).is_null()),
    )
}

// rustResources().resource for the buffered path.
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw<S: Screen>(
    raw: Raw,
    target: *const xp_core::glyph::GlyphTarget,
    command: *const Command,
    clip: Rect,
) {
    let s = shell::<S>(raw);
    let f = frame::<S>(raw);
    let c = &*command;
    match c.resource {
        handle::HEADER => {
            if let Some(header) = PHYSICAL.header {
                header(f.title, u8::from(f.search), f.content)
            }
        }
        handle::FOOTER => s.app.resources.draw_footer(&s.footer(&f.snapshot)),
        h if is_icon(h) => {
            if let Some(icon) = PHYSICAL.page_icon {
                icon(c.rect, (h - handle::PAGE_FIRST) as u8)
            }
        }
        handle::QR => qr(
            s.app.resources,
            target,
            c.rect,
            text::<S>(raw, handle::QR_URL),
        ),
        h => {
            let value = text::<S>(raw, h);
            if !value.is_null() {
                let bytes = CStr::from_ptr(value).to_bytes_with_nul();
                crate::app::text_paint::paint(c, clip, abi::Text::from_terminated(bytes));
            }
        }
    }
}

// PluginCatalogActivity::paintCatalogResource: QrUtils::drawQrCode.
#[cfg(not(feature = "band-only"))]
#[inline(never)]
pub(in crate::app) unsafe fn qr(
    services: &'static abi::Resources,
    target: *const xp_core::glyph::GlyphTarget,
    rect: Rect,
    url: *const c_char,
) {
    use crate::app::resources::Buffer;
    use xp_core::{assets, glyph::Surface};
    if url.is_null() {
        return;
    }
    let text = CStr::from_ptr(url).to_bytes();
    let (payload, version, bytes) = assets::qr_bitmap_plan(text);
    let mut bitmap = Buffer::allocate(services, abi::MEMORY_DEFAULT, bytes);
    if !crate::app::qr::fill(services, payload, version, bitmap.as_mut(), bytes) {
        return;
    }
    let (Some(bitmap), Some(target)) = (bitmap, target.as_ref()) else {
        return;
    };
    if target.buffer.is_null() || !target.valid() {
        return;
    }
    let modules = core::slice::from_raw_parts(bitmap.as_ptr(), bytes);
    let buffer = core::slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
    let mut surface = Surface::from_validated(target, buffer);
    assets::paint_qr(
        &mut surface,
        modules,
        version * 4 + 17,
        [rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into()],
    );
}

/// Encode a text. The modules are packed without padding between the rows.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) unsafe fn qr_modules(
    services: &'static crate::app::abi::Resources,
    text: &[u8],
) -> Option<(crate::app::resources::Buffer, u8)> {
    use xp_core::assets;
    let (payload, version, bytes) = assets::qr_bitmap_plan(text);
    let mut bits =
        crate::app::resources::Buffer::allocate(services, crate::app::abi::MEMORY_DEFAULT, bytes)?;
    crate::app::qr::fill(services, payload, version, Some(&mut bits), bytes)
        .then_some((bits, version * 4 + 17))
}

/// Record encoded modules as one image in the middle of `bounds`. The plan copies them.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) unsafe fn qr_image(
    plan: *mut crate::ui_plan::Plan,
    bounds: Rect,
    clip: Rect,
    bits: *const u8,
    modules: u8,
) -> bool {
    use crate::ui_plan::{xp_ui_plan_image, xp_ui_plan_ready, Image};
    const STRETCH: u8 = 1;
    const PACKED: u8 = 8;
    let count = i16::from(modules);
    let size = count * (bounds.w.min(bounds.h) / count).max(1);
    let image = Image {
        bits,
        rect: Rect {
            x: bounds.x + (bounds.w - size) / 2,
            y: bounds.y + (bounds.h - size) / 2,
            w: size,
            h: size,
        },
        width: count as u16,
        height: count as u16,
        mode: STRETCH,
        rotation: 0,
        flags: PACKED,
    };
    let clip = xp_core::glyph::Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    let orientation = crate::app::scene::list::target().glyphs.orientation;
    xp_ui_plan_image(&mut *plan, &image, clip, orientation, false);
    xp_ui_plan_ready(&*plan)
}

/// A QR code of `text`. A sleep copy encodes the text again.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) fn qr_text(text: crate::app::abi::Text) -> Leaf {
    qr_leaf(text, 0)
}
/// `modules` is the count of the encoded modules in `data`, or zero for the text itself.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) fn qr_leaf(data: crate::app::abi::Text, modules: u8) -> Leaf {
    Leaf::Custom(Custom {
        draw: qr_draw,
        text: data,
        words: [modules.into(), 0],
    })
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
unsafe extern "C" fn qr_draw(own: *const c_void, plan: Raw, c: &Command, clip: Rect) -> bool {
    let own = &*own.cast::<Custom>();
    let image = |bits, size| qr_image(plan.cast(), c.rect, clip, bits, size);
    if own.words[0] != 0 {
        return image(own.text.data, own.words[0] as u8);
    }
    let (Some(app), Some(content)) = (crate::app::app(), own.text.bytes()) else {
        return false;
    };
    qr_modules(app.resources, content).is_some_and(|(bits, size)| image(bits.as_ptr(), size))
}

// The bands resolve every label while they prepare, under the render's visit
// lock, and copy it into their plans. freeze drops the lock before the panel
// refresh, which reads no label (d5cff6ce4); a replay's caller keeps its own lock.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
struct Leaves<'a, S: Screen>(&'a Shell<S>);
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
impl<S: Screen> Describe for Leaves<'_, S> {
    unsafe fn leaf(&mut self, c: &Command) -> Option<Leaf> {
        extern "C" {
            /// The 32 px mask of a page link, or null.
            fn xp_native_page_icon(index: u32) -> *const u8;
        }
        let s = self.0;
        let f = &*s.frame.get();
        let label = |h| Leaf::label(s.text(&f.snapshot, h).cast());
        Some(match c.resource {
            handle::HEADER => {
                if f.title.is_null() {
                    return None;
                }
                Leaf::Header(Header {
                    search: f.search,
                    ..Header::titled(f.title.cast())
                })
            }
            // The footer of the list under a popup.
            handle::FOOTER => {
                let mut labels = [Text::from_bytes(b""); 4];
                for (text, label) in labels.iter_mut().zip(f.footer) {
                    if label.is_null() {
                        return None;
                    }
                    *text = Text::from_bytes(CStr::from_ptr(label).to_bytes());
                }
                Leaf::Footer {
                    labels,
                    mapped: false,
                }
            }
            // The footer of the popup itself.
            handle::BASE_FOOTER => Leaf::Footer {
                labels: s.footer(&f.snapshot).map(|label| label.text()),
                mapped: false,
            },
            h if is_icon(h) => Leaf::Icon {
                bits: xp_native_page_icon(h - handle::PAGE_FIRST),
                size: 32,
                scene_clip: false,
            },
            handle::QR => match label(handle::QR_URL)? {
                Leaf::Text(text) => qr_text(text),
                _ => return None,
            },
            h => label(h)?,
        })
    }
}

/// Session::render.
pub(super) fn render<S: Screen>(s: &Shell<S>) -> bool {
    unsafe {
        let raw = s.raw();
        let source = (XP_READER_SYNC.source)(raw);
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        {
            // The same owner can publish another source, for example its keyboard.
            let shown =
                Bands::matches(source, raw, S::REPLAY).then(|| &(*source.cast::<ShownList>()).slot);
            let f = &mut *s.frame.get();
            f.header = shown.and_then(|slot| slot.status);
            f.previous = shown
                .filter(|_| xp_native_sleep_displayed().cast() == source)
                .map_or(0, |slot| slot.receipt.outside());
        }
        let visit = s.render_visit();
        // renderCatalogPopup reads the presented receipt before
        // forgetListPresentation.
        (*s.frame.get()).presented = source;
        (XP_READER_SYNC.forget)(raw);
        let active = (XP_READER_SYNC.bands)() && (*s.commands.get()).capacity() != 0;
        let mut binding = Bands::new(
            s.raw(),
            S::REPLAY,
            (*s.commands.get()).capacity(),
            (&raw mut (*s.frame.get()).receipt).cast(),
            false,
        );
        let bands = binding.raw();
        let mut scene: SceneView = core::mem::zeroed();
        // A popup that grows the arena keeps the old one, which holds the
        // presented receipt, until the frame is frozen.
        let mut kept = Commands::<NativeMemory>::new();
        let built = metrics(s.app, active, || {
            let bands = if active { bands } else { ptr::null_mut() };
            if !build::<S>(s, bands, &mut scene, &mut kept) {
                s.log_scene(b"Cannot build scene in ");
                return false;
            }
            Bands::record(bands, &scene, (*s.commands.get()).capacity());
            present::<S>(s, bands, &scene, visit)
        });
        drop(kept);
        if !built {
            reject(s, active);
        }
        built
    }
}

fn reject<S: Screen>(s: &Shell<S>, banded: bool) {
    s.model.with(|m| {
        m.ready = false;
        driver::reject(
            &mut m.state,
            &mut m.gate,
            banded && cfg!(feature = "band-only"),
        )
    });
}

// publishCatalogScene(true)
fn publish<S: Screen>(s: &Shell<S>) {
    let f = unsafe { &*s.frame.get() };
    let ready = s.model.with(|m| {
        m.ready =
            driver::publish(&mut m.state, &mut m.gate, &f.snapshot, &f.next) == Published::Current;
        if m.ready {
            m.hits = f.hits
        }
        m.ready
    });
    if !ready {
        s.app.request(false)
    }
}

// buildCatalogScene. The caller holds the visit lock.
#[inline(never)]
unsafe fn build<S: Screen>(
    s: &Shell<S>,
    bands: Raw,
    scene: &mut SceneView,
    kept: &mut Commands<NativeMemory>,
) -> bool {
    let f = &mut *s.frame.get();
    f.snapshot = s.model.with(|m| m.state);
    let popup = f.snapshot.popup != 0;
    if !popup {
        f.base = 0;
    }
    let rows = &mut *s.rows.get();
    rows.prepare(&f.snapshot);
    let state = &f.snapshot;
    f.title = rows.title(state);
    f.search = state.mode == BROWSING && rows.search();
    let notice = rows
        .text(state, view::TRUNCATION)
        .is_some_and(|p| !p.is_null());
    let mut layout = MaybeUninit::<Layout>::zeroed();
    let kind = (PHYSICAL.layout)(layout.as_mut_ptr(), S::UI_KIND, u8::from(notice));
    let mut layout = layout.assume_init();
    f.content = content(&mut layout, kind, S::UI_KIND);
    // GfxRendererTarget::lineHeight(FONT_BODY) for the shared theme tokens.
    let body = s.app.resources.line_height(layout.list.font) as i16;
    (PHYSICAL.tokens)(&mut layout, body);
    let drop = optical_drop(layout.title_font);
    let tokens = crate::app::theme_tokens::refresh(body);
    layout.search_button = search_button(
        &layout,
        kind,
        drop,
        tokens.min_touch_size,
        (PHYSICAL.header_offset)(),
    );
    layout.search = u8::from(rows.search());
    layout.pages = rows.page_links(state);
    (layout.page_current, layout.page_total) = rows.page_numbers(state);
    let services = Services {
        context: s.raw(),
        row: Some(row::<S>),
        text: Some(text::<S>),
        width: Some(width),
        height: Some(height),
        line: Some(line),
        count: rows.count(state),
        reserved: 0,
    };
    if popup && !bands.is_null() {
        return modal::<S>(s, &layout, &services, scene, kept);
    }
    let arena = s.commands.get();
    loop {
        if !(*arena).present() && !s.reserve(s.capacity.get()) {
            return false;
        }
        let capacity = (*arena).capacity();
        let buffer = Buffer {
            commands: (*arena).pointer(),
            command_capacity: capacity,
            hits: ptr::null_mut(),
            hit_capacity: 0,
        };
        match ffi::view(
            &f.snapshot,
            &layout,
            &services,
            &buffer,
            &mut f.next,
            scene,
            &mut f.hits,
        ) {
            1 => {
                if !popup {
                    f.base = scene.command_count;
                    f.footer = s.footer(&f.snapshot).map(|t| t.text().data.cast());
                }
                return true;
            }
            2 if s.reserve(capacity + 16) => {}
            _ => return false,
        }
    }
}

// CatalogUiActivity::buildPopupScene with renderCatalogPopup's checks: the
// modal follows the presented list commands, which stay in the arena.
#[inline(never)]
unsafe fn modal<S: Screen>(
    s: &Shell<S>,
    layout: &Layout,
    services: &Services,
    scene: &mut SceneView,
    kept: &mut Commands<NativeMemory>,
) -> bool {
    // The hub prompt emits the footer, card, title and three buttons.
    const MODAL: u16 = 24;
    // Bands::record keeps the shown list (at most 16 pointers) after
    // the commands; the modal must not overwrite the presented one.
    const RECEIPT: u16 =
        (core::mem::size_of::<[usize; 16]>()).div_ceil(core::mem::size_of::<Command>()) as u16;
    let f = &mut *s.frame.get();
    let base = f.base;
    if base == 0 || f.presented.is_null() {
        return false;
    }
    let arena = &mut *s.commands.get();
    let need = base + MODAL + RECEIPT;
    if arena.capacity() < need {
        let mut grown = Commands::<NativeMemory>::new();
        if !grown.reserve(need) {
            return false;
        }
        ptr::copy_nonoverlapping(arena.pointer(), grown.pointer(), base.into());
        core::mem::swap(arena, &mut grown);
        *kept = grown;
        s.capacity.set(arena.capacity());
    }
    let buffer = Buffer {
        commands: arena.pointer().add(base.into()),
        command_capacity: MODAL,
        hits: ptr::null_mut(),
        hit_capacity: 0,
    };
    if ffi::view(
        &f.snapshot,
        layout,
        services,
        &buffer,
        &mut f.next,
        scene,
        &mut f.hits,
    ) != 1
    {
        return false;
    }
    let modal = core::slice::from_raw_parts_mut(buffer.commands, scene.command_count.into());
    for c in modal {
        if c.kind != xp_ui::scene::Kind::TextHandle as u8 && c.resource == handle::FOOTER {
            c.resource = handle::BASE_FOOTER;
        }
    }
    scene.commands = arena.pointer();
    scene.command_count += base;
    true
}

// BaseTheme::applyHeaderStatus: centre header icons on the title capital H
// at the scaled line height.
unsafe fn optical_drop(font: i32) -> i16 {
    let mut target = MaybeUninit::uninit();
    let cache = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_ref();
    let Some(face) = crate::font_registry::Owner::data(target.fonts, font, 0).as_ref() else {
        return 0;
    };
    let advance = i32::from(face.advance_y);
    if advance <= 0 {
        return 0;
    }
    let raw = crate::font::xp_font_lookup(face, b'H'.into());
    if raw.is_null() {
        return 0;
    }
    let g = face.decode(raw);
    let drop2 = 2 * (face.ascender - i32::from(g.top)) + i32::from(g.height) - advance;
    let line = crate::text_run::Run::new(target, cache).height(font);
    ((drop2 * line + advance) / (2 * advance)) as i16
}

// The rest of CatalogUiActivity::render after the build. Drops the visit
// lock before the panel refresh, as the native render releases its
// ResourceLock before displayBuffer: the loop may change the rows while
// the panel takes the picture.
unsafe fn present<S: Screen>(
    s: &Shell<S>,
    bands: Raw,
    scene: &SceneView,
    visit: super::RenderVisit<'_>,
) -> bool {
    let f = &mut *s.frame.get();
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    if let Some(bands) = bands.cast::<Bands>().as_ref() {
        f.download_visit = 0;
        return freeze::<S>(s, bands, scene, visit);
    }
    #[cfg(feature = "band-only")]
    {
        let _ = (bands, scene, visit, f);
        false
    }
    #[cfg(not(feature = "band-only"))]
    {
        let paint = Paint {
            context: s.raw(),
            clear: None,
            text: None,
            resource_valid: Some(valid::<S>),
            resource: Some(draw::<S>),
        };
        let _ = bands;
        // XP_CATALOG_PAINT without bands: a download repaint in the same
        // visit refreshes only the content window.
        let current = s.app.navigation.visit();
        let download = f.snapshot.mode == DOWNLOADING;
        let window = download && current != 0 && current == f.download_visit;
        let mut region = Rect::default();
        if window {
            region = f.content;
        }
        f.download_visit = 0;
        let painted = if region.h != 0 {
            draw_window(scene, &paint, region)
        } else {
            crate::app::scene::paint_current(scene, &paint) != 0
        };
        if !painted {
            s.log_scene(b"Invalid scene in ");
            return false;
        }
        if download {
            f.download_visit = current;
        }
        publish(s);
        drop(visit);
        if region.h != 0 {
            super::update_window(region)
        } else {
            (s.app.resources.refresh)(1);
        }
        true
    }
}

/// The header shift cancels the opposite action shift. The right bezel
/// is already excluded from the list area in the current orientation.
#[inline(never)]
fn search_button(layout: &Layout, kind: u8, drop: i16, minimum: i16, offset: i16) -> Rect {
    let strip = xp_ui::theme::Theme::installed(kind).battery_bar_height();
    let area = layout.list.area;
    let visual = Rect {
        x: area.x + area.w - 12 - 48,
        y: layout.top_padding + offset + strip + (layout.header_height - strip - 48) / 2 + drop,
        w: 48,
        h: 48,
    };
    view::touch_rect(visual, layout.list.screen, minimum)
}

/// One layout calculation for Hub, OPDS and plugin catalogs.
#[inline(never)]
fn content(layout: &mut Layout, kind: u8, screen_kind: u8) -> Rect {
    let theme = xp_ui::theme::Theme::installed(kind);
    xp_ui::network::style_list(&mut layout.list, theme);
    if layout.touch != 0 {
        layout.list.row_height = 0;
    }
    layout.side_padding = if screen_kind == xp_ui::catalog::state::EDITOR {
        theme.header_side_padding()
    } else {
        theme.content_side_padding()
    };
    layout.popup_padding = theme.option_popup_inner_padding();
    layout.popup_gap = theme.option_popup_item_spacing();
    layout.popup_side_margin = theme.option_popup_dialog_side_margin();
    layout.selection_padding = theme.option_popup_selection_v_padding();
    layout.popup_radius = theme.popup_corner_radius() as u8;
    layout.popup_border = theme.popup_frame_thickness() as u8;
    layout.top_padding = theme.top_padding();
    layout.header_height = theme.header_height();
    layout.spacing = theme.vertical_spacing();
    layout.tab_height = theme.tab_bar_height();
    // Capture the window before releasing the render token. The native layout
    // already reflects hidden hints, including the late settings adjustment.
    let screen = layout.list.screen;
    let top = layout.top_padding + layout.header_height + layout.spacing;
    Rect {
        x: 0,
        y: top,
        w: screen.w,
        h: screen.h.wrapping_sub(top).wrapping_sub(layout.hints_height),
    }
}

// RustActivityAdapter::drawProgressWindow
#[cfg(not(feature = "band-only"))]
unsafe fn draw_window(scene: &SceneView, paint: &Paint, region: Rect) -> bool {
    let Some(clip) = PHYSICAL.clip else {
        return false;
    };
    let mut scene = ptr::read(scene);
    if scene.command_count != 0 && (*scene.commands).kind == xp_ui::scene::Kind::Clear as u8 {
        scene.commands = scene.commands.add(1);
        scene.command_count -= 1;
    }
    clip(region, 1);
    let ok = crate::app::scene::paint_current(&scene, paint) != 0;
    clip(region, 0);
    ok
}

// `visit` is the render's visit lock. Bands record every label into their own
// plans while preparing, so the transfer reads no screen state.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
unsafe fn freeze<S: Screen>(
    s: &Shell<S>,
    bands: &Bands,
    scene: &SceneView,
    visit: super::RenderVisit<'_>,
) -> bool {
    let f = &*s.frame.get();
    let header = f.header.filter(|_| f.snapshot.popup != 0);
    let Some(mut list) = bands.install(s.app, scene, &mut Leaves(s), header) else {
        return false;
    };
    // A download asks for the content window.
    let region = f.content;
    let windowed = f.snapshot.mode == xp_ui::catalog::state::DOWNLOADING
        && region.h != 0
        && list.progress(region, f.previous);
    publish(s);
    drop(visit);
    if windowed {
        super::update_window(region)
    } else {
        (s.app.resources.refresh)(scene.refresh);
    }
    bands.finish(list, core::str::from_utf8(S::NAME).unwrap_or_default());
    true
}

// CatalogUiActivity::replay: rebuilds labels from the painted snapshot. A
// screen whose rows changed since then fails the reproduction check.
pub(in crate::app) unsafe fn replay<S: Screen>(
    raw: Raw,
    take: Use,
    context: Raw,
    rows: Raw,
    repeat: bool,
) -> bool {
    let live = (XP_READER_SYNC.source)(raw);
    if !Bands::matches(live, raw, S::REPLAY) {
        return false;
    }
    let s = shell::<S>(raw);
    let arena = &*s.commands.get();
    let mut binding = Bands::new(raw, S::REPLAY, arena.capacity(), ptr::null_mut(), false);
    let Some(count) = binding.borrow(live, take, context, rows, repeat) else {
        return false;
    };
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    {
        let _visit = s.render_visit();
        metrics(s.app, !(repeat && !rows.is_null()), || {
            let mut scene: SceneView = core::mem::zeroed();
            scene.commands = arena.pointer();
            scene.command_count = count;
            let recorded = binding.replay(s.app, &scene, &mut Leaves(s));
            binding.lend(recorded)
        })
    }
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    {
        let _ = count;
        false
    }
}

/// onExit: forget the installed presentation before the arena goes away.
pub(super) fn forget<S: Screen>(s: &Shell<S>) {
    unsafe { (XP_READER_SYNC.forget)(s.raw()) }
}
