//! CatalogUiActivity::render for the shell. Builds the catalog scene from a
//! state snapshot under the render token and the visit lock. X4 paints the
//! buffered scene with the native header, page icons and progress window;
//! X3 freezes the same scene through the KOReader band owner with catalog
//! leaves, and replays it from the command arena.
use super::{handle, physical, Rows, Screen, Shell, PHYSICAL};
#[cfg(not(feature = "band-only"))]
use crate::app::abi;
use crate::app::koreader_view::replay::Bands;
use crate::app::{
    epub::manual_sync::{
        paint::{metrics, Use},
        XP_READER_SYNC,
    },
    koreader_view::View,
    settings::{NativeHost, NativeMemory},
};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
#[cfg(not(feature = "band-only"))]
use xp_ui::catalog::state::DOWNLOADING;
use xp_ui::{
    catalog::{
        driver,
        ffi::{self, DataRow, Services},
        hits::Hits,
        state::{State, BROWSING},
        view::{self, Layout},
    },
    ffi::{Buffer, Paint, SceneView},
    model::ListState,
    runtime::Publication as Published,
    scene::{Command, Rect},
    settings::root::{Commands, Host},
};

type Raw = *mut c_void;

/// Render-task data of the last frame. Accessed under the render token.
pub(in crate::app) struct Frame {
    snapshot: State,
    next: ListState,
    hits: Hits,
    title: *const c_char,
    search: bool,
    screen: Rect,
    // Band-only progress window: supportsProgressWindow and the previous
    // outside-pixel signature, sampled before the receipt is forgotten.
    window: bool,
    previous: u32,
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
        (&raw mut (*p).screen).write(Rect::default());
        (&raw mut (*p).window).write(false);
        (&raw mut (*p).previous).write(0);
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
                header(f.title, u8::from(f.search))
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
    let (_, version, bytes) = assets::qr_plan(text);
    let (payload, _, _) = assets::qr_bitmap_plan(text);
    let bitmap = Buffer::allocate(services, abi::MEMORY_DEFAULT, bytes);
    let bits = bitmap.as_ref().map_or(ptr::null_mut(), Buffer::as_ptr);
    if !(PHYSICAL.qr)(payload.as_ptr(), payload.len(), version, bits, bytes) {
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
    let bits =
        crate::app::resources::Buffer::allocate(services, crate::app::abi::MEMORY_DEFAULT, bytes)?;
    (PHYSICAL.qr)(
        payload.as_ptr(),
        payload.len(),
        version,
        bits.as_ptr(),
        bytes,
    )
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

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use crate::app::scene::list::leaves::{Custom, Leaf};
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

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod bands {
    use super::*;

    // XpKoLeaf
    #[allow(dead_code)]
    #[repr(C)]
    pub(super) enum Leaf {
        Title,
        Hints,
        Icon,
        Label,
        Centered,
        SearchTitle,
        PageIcon,
        Qr,
    }

    // XpKoLabels
    #[repr(C)]
    pub(super) struct Labels {
        pub(super) resolve:
            unsafe extern "C" fn(&View, &Command, *mut *const c_char, *mut *const u8) -> Leaf,
        pub(super) delivered: *mut bool,
        pub(super) name: *const c_char,
        pub(super) window: Rect,
        pub(super) previous: u32,
        pub(super) windowed: *mut bool,
        pub(super) header: *const c_void,
    }

    // CatalogUiActivity::render freeze. The bands resolve every label while
    // they prepare, under the render's visit lock, and copy it into their
    // plans. freeze drops the lock before the panel refresh, which reads no
    // label (d5cff6ce4); a replay's caller keeps its own lock.
    pub(super) unsafe extern "C" fn resolve<S: Screen>(
        view: &View,
        c: &Command,
        labels: *mut *const c_char,
        _mask: *mut *const u8,
    ) -> Leaf {
        let raw = view.owner;
        let s = shell::<S>(raw);
        let f = frame::<S>(raw);
        match c.resource {
            handle::HEADER => {
                labels.write(f.title);
                if f.search {
                    Leaf::SearchTitle
                } else {
                    Leaf::Title
                }
            }
            // presented.footer of the list frame under a popup.
            handle::FOOTER => {
                labels.cast::<[*const c_char; 4]>().write(f.footer);
                Leaf::Hints
            }
            // The popup's own footer: footerLabels().
            handle::BASE_FOOTER => {
                labels
                    .cast::<[*const c_char; 4]>()
                    .write(s.footer(&f.snapshot).map(|t| t.text().data.cast()));
                Leaf::Hints
            }
            h if is_icon(h) => Leaf::PageIcon,
            handle::QR => {
                labels.write(text::<S>(raw, handle::QR_URL));
                Leaf::Qr
            }
            h => {
                labels.write(text::<S>(raw, h));
                Leaf::Label
            }
        }
    }
}

unsafe extern "C" fn published(_: Raw, _: *const SceneView) {}

// Bands::record places the 52-byte RV32 receipt in the last two
// commands or in the frame's unused hit storage. The owner check alone
// cannot distinguish another source published by the same activity.
fn progress_receipt(
    source: *const c_void,
    fallback: *const c_void,
    commands: *const Command,
    capacity: u16,
) -> *const c_void {
    if source == fallback
        || (!commands.is_null()
            && capacity >= 2
            && source == commands.wrapping_add(usize::from(capacity - 2)).cast())
    {
        source
    } else {
        ptr::null()
    }
}

/// Session::render.
pub(super) fn render<S: Screen>(s: &Shell<S>) -> bool {
    unsafe {
        let raw = s.raw();
        let source = (XP_READER_SYNC.source)(raw);
        let arena = &*s.commands.get();
        let receipt = progress_receipt(
            source,
            ptr::addr_of!((*s.frame.get()).receipt).cast(),
            arena.pointer(),
            arena.capacity(),
        );
        let mut previous = 0;
        (*s.frame.get()).window = (PHYSICAL.progress)(receipt, &mut previous) != 0;
        (*s.frame.get()).previous = previous;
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
    (PHYSICAL.layout)(layout.as_mut_ptr(), S::UI_KIND, u8::from(notice));
    let mut layout = layout.assume_init();
    // GfxRendererTarget::lineHeight(FONT_BODY) for the shared theme tokens.
    let body = s.app.resources.line_height(layout.list.font) as i16;
    (PHYSICAL.tokens)(&mut layout, body);
    layout.search_button = (PHYSICAL.search_button)(optical_drop(layout.title_font), body);
    f.screen = layout.list.screen;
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
    // Bands::record keeps the receipt (at most 16 pointers) after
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
    let view = View {
        owner: s.raw(),
        text: text::<S>,
        publish: published,
        icons: [ptr::null(); 2],
        bands,
        language: (s.app.resources.language)(),
    };
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    if !bands.is_null() {
        f.download_visit = 0;
        return freeze::<S>(&view, scene, Some(visit));
    }
    #[cfg(feature = "band-only")]
    {
        let _ = (view, scene, visit, f);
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
        let _ = view;
        // XP_CATALOG_PAINT without bands: a download repaint in the same
        // visit refreshes only the content window.
        let current = s.app.navigation.visit();
        let download = f.snapshot.mode == DOWNLOADING;
        let window = download && current != 0 && current == f.download_visit;
        let mut region = Rect::default();
        if window {
            let (mut top, mut bottom) = (0i16, 0i16);
            (PHYSICAL.margin)(&mut top, &mut bottom);
            let screen = f.screen;
            region = Rect {
                x: 0,
                y: top,
                w: screen.w,
                h: screen.h.wrapping_sub(top).wrapping_sub(bottom),
            };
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
            (physical::XP_CATALOG_WINDOW.window)(region)
        } else {
            (s.app.resources.refresh)(1);
        }
        true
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

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
// `visit` is the render's visit lock, None for a replay (its caller holds
// the lock). Bands record every label into their own plans while
// preparing, so the transfer reads no screen state.
unsafe fn freeze<S: Screen>(
    view: &View,
    scene: &SceneView,
    visit: Option<super::RenderVisit<'_>>,
) -> bool {
    use crate::app::scene;
    let replaying = visit.is_none();
    let s = shell::<S>(view.owner);
    let paint = Paint {
        context: ptr::from_ref(view).cast_mut().cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid_view::<S>),
        resource: None,
    };
    let mut delivered = false;
    // FBF "%s bands=%u" uses the activity name.
    let mut name = [0u8; 32];
    let n = S::NAME.len().min(name.len() - 1);
    name[..n].copy_from_slice(&S::NAME[..n]);
    let mut labels = bands::Labels {
        resolve: bands::resolve::<S>,
        delivered: if replaying {
            &mut delivered
        } else {
            ptr::null_mut()
        },
        name: name.as_ptr().cast(),
        window: Rect::default(),
        previous: 0,
        windowed: ptr::null_mut(),
        header: ptr::null(),
    };
    let mut windowed = false;
    if !replaying {
        // XP_CATALOG_PAINT with bands: a download asks for the content window.
        let f = &*s.frame.get();
        if f.snapshot.popup != 0 {
            labels.header = f.presented;
        }
        if f.window && f.snapshot.mode == xp_ui::catalog::state::DOWNLOADING {
            let (mut top, mut bottom) = (0i16, 0i16);
            (PHYSICAL.margin)(&mut top, &mut bottom);
            labels.window = Rect {
                x: 0,
                y: top,
                w: f.screen.w,
                h: f.screen.h.wrapping_sub(top).wrapping_sub(bottom),
            };
            labels.previous = f.previous;
            labels.windowed = &mut windowed;
        }
    }
    let frame = scene::xp_native_simple_band_prepare(
        scene::SimpleScreen::KoReader,
        ptr::from_ref(&labels).cast(),
        core::mem::size_of::<bands::Labels>(),
        scene,
        &paint,
        view.bands,
    );
    if frame.is_null() {
        return delivered;
    }
    if !replaying {
        publish(s);
    }
    let refresh = scene.refresh;
    drop(visit);
    if windowed {
        (physical::XP_CATALOG_WINDOW.window)(labels.window)
    } else {
        (s.app.resources.refresh)(refresh);
    }
    scene::xp_native_simple_band_release(frame);
    true
}

// The band owner's paint context is the View, not the shell.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
unsafe extern "C" fn valid_view<S: Screen>(raw: Raw, h: u32, generation: u32) -> u8 {
    valid::<S>((*raw.cast::<View>()).owner, h, generation)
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
    let bands = binding.raw();
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    {
        let _visit = s.render_visit();
        metrics(s.app, !(repeat && !rows.is_null()), || {
            let mut scene: SceneView = core::mem::zeroed();
            scene.commands = arena.pointer();
            scene.command_count = count;
            scene.generation = 1;
            scene.refresh = 1;
            let view = View {
                owner: raw,
                text: text::<S>,
                publish: published,
                icons: [ptr::null(); 2],
                bands,
                language: (s.app.resources.language)(),
            };
            freeze::<S>(&view, &scene, None)
        })
    }
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    false
}

/// onExit: forget the installed presentation before the arena goes away.
pub(super) fn forget<S: Screen>(s: &Shell<S>) {
    unsafe { (XP_READER_SYNC.forget)(s.raw()) }
}
