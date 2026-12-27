extern crate alloc;

use super::{
    abi, home_books,
    home_text::{PreparedTexts, Texts},
    home_thumbnail::Bitmap,
    resources::{Buffer, Identity, Text},
    sync::ModelCell,
};
use alloc::vec::Vec;
use core::{cell::UnsafeCell, ffi::c_void};
use xp_core::{glyph::GlyphTarget, i18n::ids::*};
use xp_ui::{
    ffi::{Paint, SceneView},
    home::{
        activity::{Geometry, InputResult, Model},
        grid,
        resource::{Resource, Text as TextResource},
        view, HomeState,
    },
    model::Input,
    scene::{Arena, Command, Error, Kind, Rect, Refresh},
};

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod bands;

#[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
mod masks;

// Only the render task accesses this across Home visits.
#[derive(Default)]
pub(super) struct RenderCache {
    pub(super) widths: view::Widths,
    #[cfg(feature = "vector-fonts")]
    failed_grid_covers: Vec<Text>,
}

pub struct Home {
    identities: UnsafeCell<Vec<Identity>>,
    model: ModelCell<Model>,
    // The Home receipt lives until the next render, even when every command is used.
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    receipt: UnsafeCell<core::mem::MaybeUninit<[Command; 2]>>,
    render: UnsafeCell<Frame>,
    services: &'static abi::Resources,
    runtime: &'static abi::Runtime,
    request_update: fn(),
    initial_menu: u8,
    clean_initial: bool,
}

struct Frame {
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    history: super::column_damage::History,
    commands: Vec<Command>,
    paint: PaintState,
}

struct PaintState {
    #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
    masks: masks::Masks,
    covers: Vec<Text>,
    grid_paths: [Text; 7],
    #[cfg(not(all(feature = "band-only", target_os = "none")))]
    grid_cache: Option<super::cover_cache::CoverCache>,
    grid_height: i32,
    texts: PreparedTexts,
    layout: view::Layout,
    snapshot: HomeState,
    buffer: Option<Buffer>,
    cover_rect: Rect,
    restore_rect: Rect,
    cover_rendered: bool,
    buffer_stored: bool,
    inverted: bool,
}

#[cfg(test)]
impl Default for PaintState {
    fn default() -> Self {
        Self {
            covers: Vec::new(),
            masks: masks::Masks::default(),
            grid_paths: core::array::from_fn(|_| Text::default()),
            grid_cache: None,
            grid_height: 0,
            texts: PreparedTexts::new(-1),
            layout: view::Layout::default(),
            snapshot: HomeState::default(),
            buffer: None,
            cover_rect: Rect::default(),
            restore_rect: Rect::default(),
            cover_rendered: false,
            buffer_stored: false,
            inverted: false,
        }
    }
}

impl RenderCache {
    fn grid_cover(
        &mut self,
        services: &'static abi::Resources,
        identity: &Identity,
        cover: &mut Text,
        height: i32,
        popup: &mut Option<Rect>,
    ) {
        #[cfg(feature = "vector-fonts")]
        if self
            .failed_grid_covers
            .iter()
            .any(|path| path.bytes() == identity.path.bytes())
        {
            cover.clear();
            return;
        }
        if home_books::grid_cover(services, identity, cover, height, popup) {
            return;
        }
        cover.clear();
        // Cover Grid is available only on PSRAM boards. Forget failures at reboot.
        #[cfg(feature = "vector-fonts")]
        {
            let mut path = Text::default();
            if self.failed_grid_covers.try_reserve(1).is_ok()
                && path.assign(identity.path.bytes()).is_ok()
            {
                self.failed_grid_covers.push(path);
            }
        }
    }
}

impl Home {
    /// # Safety
    /// `out` is aligned, writable, uninitialized storage for one Home.
    #[inline(never)]
    pub unsafe fn initialize(
        out: *mut Self,
        services: &'static abi::Resources,
        runtime: &'static abi::Runtime,
        request_update: fn(),
        initial_menu: u8,
        clean_initial: bool,
    ) {
        use core::ptr::addr_of_mut;
        addr_of_mut!((*out).identities).write(UnsafeCell::new(Vec::new()));
        ModelCell::initialize(addr_of_mut!((*out).model), runtime, |model| {
            model.write(Model::default());
        });
        let frame = addr_of_mut!((*out).render).cast::<Frame>();
        addr_of_mut!((*frame).commands).write(Vec::new());
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        {
            addr_of_mut!((*frame).history).write(super::column_damage::History::default());
            addr_of_mut!((*out).receipt).write(UnsafeCell::new(core::mem::MaybeUninit::uninit()));
        }
        PaintState::initialize(addr_of_mut!((*frame).paint));
        addr_of_mut!((*out).services).write(services);
        addr_of_mut!((*out).runtime).write(runtime);
        addr_of_mut!((*out).request_update).write(request_update);
        addr_of_mut!((*out).initial_menu).write(initial_menu);
        addr_of_mut!((*out).clean_initial).write(clean_initial);
    }

    #[cfg(test)]
    pub fn new(
        services: &'static abi::Resources,
        runtime: &'static abi::Runtime,
        request_update: fn(),
        initial_menu: u8,
        clean_initial: bool,
    ) -> Self {
        Self {
            identities: UnsafeCell::new(Vec::new()),
            model: ModelCell::new(Model::default(), runtime),
            render: UnsafeCell::new(Frame {
                commands: Vec::new(),
                paint: PaintState::default(),
            }),
            services,
            runtime,
            request_update,
            initial_menu,
            clean_initial,
        }
    }

    /// Called once on the loop task; the model gates every early render.
    #[inline(never)]
    pub fn enter(&self) {
        unsafe { (self.runtime.diagnostic)(0, 0, 0) };
        let settings = unsafe { (self.services.settings_snapshot)() };
        let theme = self.theme();
        let limit = if settings.grid != 0 {
            7
        } else {
            usize::from(theme.columns).min(7)
        };
        let loaded = home_books::load(self.services, settings, limit, theme.theme == 1);
        let mut state = HomeState::new(
            0,
            settings.grid != 0,
            settings.opds != 0,
            settings.plugins != 0,
            false,
        );
        // The render task cannot borrow these fields until complete_entry publishes readiness.
        let frame = unsafe { &mut *self.render.get() };
        if let Some(clear) = frame.commands.first_mut() {
            clear.generation = 0;
        }
        if let Some(loaded) = loaded {
            state.books = loaded.identities.len() as u8;
            state.continuing = loaded.continuing;
            unsafe { *self.identities.get() = loaded.identities };
            frame.paint.covers = loaded.covers;
            frame.paint.texts = PreparedTexts::new(loaded.progress);
        } else {
            unsafe { (self.runtime.diagnostic)(2, 0, 0) };
        }
        #[cfg(not(all(feature = "band-only", target_os = "none")))]
        if settings.grid != 0 && state.books != 0 {
            frame.paint.grid_cache = Some(super::cover_cache::CoverCache::new(
                self.services,
                theme.screen,
            ));
        }
        state.initial_selection(self.initial_menu.into());
        self.model.with(|model| {
            model.complete_entry(state);
        });
        (self.request_update)();
    }

    // Both sleep preparation and exit hold the render lock.
    pub fn release_masks(&self) {
        #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
        unsafe {
            (*self.render.get()).paint.masks = masks::Masks::default()
        };
    }

    pub fn exit(&self, _widths: &view::Widths) {
        self.release_masks();
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        {
            unsafe { (*self.render.get()).history = super::column_damage::History::default() };
            bands::handoff(self, _widths);
        }
        unsafe { (self.runtime.diagnostic)(1, 0, 0) };
    }

    pub fn input(&self, input: Input) -> InputResult {
        self.model.with(|model| model.input(input))
    }

    /// Entry is complete and the loop task retains this owner through the caller.
    pub unsafe fn path(&self, index: usize) -> Option<abi::Text> {
        unsafe { &*self.identities.get() }
            .get(index)
            .map(|identity| identity.path.wire())
    }

    fn theme(&self) -> abi::Theme {
        let mut theme = core::mem::MaybeUninit::uninit();
        unsafe {
            (self.services.theme_snapshot)(theme.as_mut_ptr(), core::ptr::null_mut());
            theme.assume_init()
        }
    }

    fn reject(&self) {
        self.model.with(Model::reject);
        unsafe { (self.runtime.diagnostic)(3, 0, 0) };
    }

    /// The render task holds the lifetime lock. None defers an early notification;
    /// Some records a render attempt, matching the native painted-visit counter.
    pub unsafe fn render(&self, cache: &mut RenderCache) -> Option<bool> {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if self.model.with(Model::take_cover_retry) {
            self.release_masks();
            self.load_covers(unsafe { &*self.identities.get() });
            return Some(true);
        }
        let snapshot = self.model.with(Model::begin_render)?;
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        bands::forget(self);
        let identities = unsafe { &*self.identities.get() };
        let frame = unsafe { &mut *self.render.get() };
        frame.paint.snapshot = snapshot;
        let Some(after) = self.paint_frame(frame, identities, cache) else {
            return Some(false);
        };
        if after == xp_ui::home::AfterPaint::LoadCovers {
            self.load_covers(identities);
        }
        Some(true)
    }

    // Keep preparation locals off the native drawing and cover-loading call paths.
    #[inline(never)]
    fn prepare_scene(
        &self,
        frame: &mut Frame,
        identities: &[Identity],
        widths: &mut view::Widths,
        prepared_geometry: &mut Geometry,
        #[cfg(all(feature = "display-uc8253", target_os = "none"))] mut fits: Option<&mut Command>,
    ) -> Option<(u16, bool)> {
        let snapshot = frame.paint.snapshot;
        let theme = self.theme();
        frame.paint.texts.body_bold = theme.body_bold != 0;
        let prepared = if !snapshot.grid {
            // A saved tile contains pixels for the previous panel polarity.
            if frame.paint.inverted != (theme.inverted != 0) {
                frame.paint.inverted = theme.inverted != 0;
                #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
                {
                    frame.paint.masks = masks::Masks::default();
                }
                frame.paint.buffer = None;
                frame.paint.buffer_stored = false;
                frame.paint.cover_rendered = false;
            }
            frame.paint.layout = standard_layout(theme);
            let display = unsafe { (self.runtime.display_geometry)() };
            let redraw =
                cfg!(all(feature = "display-uc8253", target_os = "none")) && display.uc8253 != 0;
            frame
                .paint
                .prepare_covers(self.services, widths, display, redraw)
        } else {
            view::Prepared::default()
        };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let mut prepared = prepared;
        let (keys, count) = snapshot.menu_keys(frame.paint.layout.continue_in_menu != 0);
        frame.paint.texts.keys = keys;
        frame.paint.texts.count = count;
        let mut capacity = frame.commands.len().max(24);
        let (geometry, command_count) = loop {
            if frame.commands.len() < capacity {
                if frame
                    .commands
                    .try_reserve_exact(capacity - frame.commands.len())
                    .is_err()
                {
                    self.reject();
                    return None;
                }
                frame.commands.resize(capacity, Command::default());
            }
            let mut arena = match Arena::new(&mut frame.commands, &mut [], &mut []) {
                Ok(arena) => arena,
                Err(_) => {
                    self.reject();
                    return None;
                }
            };
            let mut texts = Texts {
                #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                fits: fits.as_deref_mut(),
                identities,
                prepared: &mut frame.paint.texts,
                services: self.services,
            };
            let geometry = if snapshot.grid {
                let layout = grid_layout(theme, texts.prepared.reading_progress, self.services);
                (|| {
                    arena.push(Command {
                        kind: Kind::Clear as u8,
                        ..Command::default()
                    })?;
                    let geometry = grid::view(&mut arena, snapshot, &layout, &mut texts)?;
                    arena.push(Command {
                        kind: Kind::Page as u8,
                        resource: Resource::Footer.encode(),
                        generation: 1,
                        ..Command::default()
                    })?;
                    Ok(Geometry::Grid(geometry))
                })()
            } else {
                view::standard(
                    &mut arena,
                    snapshot,
                    &frame.paint.layout,
                    &prepared,
                    &mut texts,
                )
                .map(Geometry::Standard)
            };
            match geometry {
                Ok(geometry) => match arena.finish(Refresh::None, 1) {
                    Ok(scene) => {
                        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                        if prepared.redraw_cover
                            && frame
                                .paint
                                .masks
                                .reserve(scene.commands, &mut prepared.covers)
                        {
                            // The same view places the normal no-cover placeholder. Only the scene is rebuilt.
                            continue;
                        }
                        break (geometry, scene.commands.len());
                    }
                    Err(_) => {
                        self.reject();
                        return None;
                    }
                },
                Err(Error::Capacity) if capacity < 128 => {
                    capacity = (capacity * 2).min(128);
                }
                Err(_) => {
                    self.reject();
                    return None;
                }
            }
        };
        *prepared_geometry = geometry;
        Some((command_count as u16, prepared.redraw_cover))
    }

    #[inline(never)]
    fn paint_frame(
        &self,
        frame: &mut Frame,
        identities: &[Identity],
        cache: &mut RenderCache,
    ) -> Option<xp_ui::home::AfterPaint> {
        let mut geometry = Geometry::Unpublished;
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let metrics = bands::Metrics::begin(self);
        // The identities are immutable for one visit. Entry invalidates all fits.
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let mut cut = metrics
            .as_ref()
            .filter(|_| !identities.is_empty())
            .map(|m| m.previous(&frame.commands));
        let (command_count, _redraw_cover) = self.prepare_scene(
            frame,
            identities,
            &mut cache.widths,
            &mut geometry,
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            cut.as_mut(),
        )?;
        let snapshot = frame.paint.snapshot;
        if let Geometry::Grid(geometry) = geometry {
            let height = i32::from(geometry.thumb_height).max(1);
            let changed = frame.paint.grid_height != height;
            #[cfg(not(all(feature = "band-only", target_os = "none")))]
            if let Some(tiles) = &mut frame.paint.grid_cache {
                tiles.prepare(unsafe { (self.runtime.display_geometry)() }.orientation);
                if changed {
                    tiles.invalidate();
                }
            }
            // The scene holds indices. Resolve their paths before painting any tiles.
            if changed || !snapshot.covers_loaded {
                frame.paint.grid_height = height;
                let mut popup = None;
                for (index, (identity, cover)) in
                    identities.iter().zip(&mut frame.paint.covers).enumerate()
                {
                    cache.grid_cover(self.services, identity, cover, height, &mut popup);
                    if let Some(rect) = popup {
                        unsafe {
                            self.services
                                .popup_progress(rect, ((index + 1) * 100 / identities.len()) as i32)
                        };
                    }
                }
                frame.paint.refresh_paths(self.services);
            }
        }
        let mut context = PaintContext {
            state: &mut frame.paint,
            identities,
            services: self.services,
        };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let band = if _redraw_cover {
            let fit = cut.as_mut().zip(metrics.as_ref());
            let commands = &frame.commands[..usize::from(command_count)];
            let Some(band) =
                (unsafe { bands::prepare(commands, &mut context, self, &mut frame.history, fit) })
            else {
                self.reject();
                return None;
            };
            if let Some(cut) = cut {
                let clear = &mut frame.commands[0];
                clear.resource = cut.resource;
                clear.max_lines = cut.max_lines;
                clear.radius = cut.radius;
                clear.font = cut.font;
                clear.style = cut.style;
                clear.text_start = cut.text_start;
                clear.text_len = cut.text_len;
                clear.generation = cut.generation;
            }
            Some(band)
        } else {
            None
        };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let buffered = band.is_none();
        #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
        let buffered = true;
        if buffered && !paint_buffered(&frame.commands, command_count, &mut context) {
            self.reject();
            return None;
        }
        if !self.model.with(|model| model.publish(geometry)) {
            return None;
        }
        let refresh = if self.clean_initial && !snapshot.first_render {
            Refresh::Half
        } else {
            Refresh::Fast
        };
        unsafe { (self.services.refresh)(refresh as u8) };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if let Some(band) = band {
            band.finish();
            frame.paint.buffer = None;
            frame.paint.buffer_stored = false;
            frame.paint.cover_rendered = false;
        }
        Some(self.model.with(Model::painted))
    }

    #[inline(never)]
    fn load_covers(&self, identities: &[Identity]) {
        // Cover identities may change without changing their scene handles.
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        unsafe {
            (*self.render.get()).history = super::column_damage::History::default()
        };
        // A progress popup can synchronously replay the committed Home scene.
        // Release all borrows of that scene before invoking a book service.
        let (height, count) = {
            let paint = unsafe { &(*self.render.get()).paint };
            (view::thumbnail_height(paint.layout), paint.covers.len())
        };
        let mut popup = None;
        let mut changed = false;
        for (index, identity) in identities.iter().take(count).enumerate() {
            let mut cover =
                core::mem::take(&mut unsafe { &mut *self.render.get() }.paint.covers[index]);
            let complete = home_books::load_cover(
                self.services,
                identity,
                &mut cover,
                height,
                index,
                identities.len(),
                &mut popup,
                || {
                    let paint = unsafe { &mut (*self.render.get()).paint };
                    #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
                    {
                        paint.masks = masks::Masks::default();
                    }
                    paint.buffer = None;
                    paint.buffer_stored = false;
                },
                || {
                    unsafe { &mut (*self.render.get()).paint }.cover_rendered = false;
                    changed = true;
                },
            );
            unsafe { &mut (*self.render.get()).paint }.covers[index] = cover;
            if !complete {
                self.model.with(Model::wait_for_cover_input);
                #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                bands::restore_cover_underlay(self);
                return;
            }
        }
        self.model.with(Model::loaded);
        // The render lock keeps the whole batch off screen. Publishing each
        // cover lets the loop notify us again after we take the first redraw.
        if changed {
            (self.request_update)();
        }
    }
}

impl PaintState {
    /// # Safety
    /// `out` is aligned, writable, uninitialized storage for one PaintState.
    #[inline(never)]
    unsafe fn initialize(out: *mut Self) {
        use core::ptr::addr_of_mut;
        addr_of_mut!((*out).covers).write(Vec::new());
        #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
        addr_of_mut!((*out).masks).write(masks::Masks::default());
        let paths = addr_of_mut!((*out).grid_paths).cast::<Text>();
        for index in 0..7 {
            paths.add(index).write(Text::default());
        }
        #[cfg(not(all(feature = "band-only", target_os = "none")))]
        addr_of_mut!((*out).grid_cache).write(None);
        addr_of_mut!((*out).grid_height).write(0);
        addr_of_mut!((*out).texts).write(PreparedTexts::new(-1));
        addr_of_mut!((*out).layout).write(view::Layout::default());
        addr_of_mut!((*out).snapshot).write(HomeState::default());
        addr_of_mut!((*out).buffer).write(None);
        addr_of_mut!((*out).cover_rect).write(Rect::default());
        addr_of_mut!((*out).restore_rect).write(Rect::default());
        addr_of_mut!((*out).cover_rendered).write(false);
        addr_of_mut!((*out).buffer_stored).write(false);
        addr_of_mut!((*out).inverted).write(false);
    }
}

impl PaintState {
    fn refresh_paths(&mut self, services: &'static abi::Resources) {
        #[cfg(not(all(feature = "band-only", target_os = "none")))]
        if let Some(cache) = &mut self.grid_cache {
            cache.invalidate();
        }
        for (index, cover) in self.covers.iter().enumerate().take(7) {
            self.grid_paths[index] = if self.grid_height > 0 {
                home_books::thumbnail(services, cover, self.grid_height).unwrap_or_default()
            } else {
                Text::default()
            };
        }
    }

    fn prepare_covers(
        &mut self,
        services: &'static abi::Resources,
        widths: &mut view::Widths,
        display: abi::DisplayGeometry,
        redraw_cover: bool,
    ) -> view::Prepared {
        self.restore_rect = self.cover_rect;
        let restore_bytes = if redraw_cover {
            0
        } else {
            unsafe { (services.region_size)(self.cover_rect) }
        };
        let mut prepared = view::Prepared {
            redraw_cover,
            rendered: u8::from(!redraw_cover && self.cover_rendered),
            restored: u8::from(
                self.cover_rendered
                    && self.buffer_stored
                    && display.frame_available != 0
                    && restore_bytes > 0
                    && self
                        .buffer
                        .as_ref()
                        .is_some_and(|b| b.len() >= restore_bytes),
            ),
            ..view::Prepared::default()
        };
        self.cover_rect = Rect {
            x: self.layout.content.x,
            y: self.layout.home_top,
            w: self.layout.content.w,
            h: self.layout.tile_height,
        };
        let height = view::thumbnail_height(self.layout);
        #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
        if redraw_cover {
            self.masks.prepare(
                self.layout.screen,
                self.layout.theme,
                display.orientation as u8,
            );
        }
        if redraw_cover || !self.cover_rendered || self.layout.theme == 0 {
            for (index, cover) in self.covers.iter().take(3).enumerate() {
                if cover.is_empty() {
                    continue;
                }
                prepared.covers[index].status = 1;
                let Some(path) = home_books::thumbnail(services, cover, height) else {
                    prepared.covers[index].status = 0;
                    continue;
                };
                #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
                if redraw_cover {
                    if let Some(info) = self.masks.info(index, &path) {
                        prepared.covers[index] = info;
                        continue;
                    }
                }
                if let Some(bitmap) = Bitmap::open(&path) {
                    let info = bitmap.info();
                    prepared.covers[index] = view::Cover {
                        width: info.width,
                        height: info.height,
                        status: if info.valid != 0 { 2 } else { 0 },
                    };
                    #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
                    if redraw_cover && info.valid != 0 {
                        self.masks.identify(index, path, prepared.covers[index]);
                    }
                } else if redraw_cover {
                    prepared.covers[index].status = 0;
                }
            }
        }
        widths.prepare(self.snapshot, self.layout, &mut prepared);
        if !redraw_cover
            && !self.cover_rendered
            && !self.covers.is_empty()
            && (self.layout.theme != 0 || prepared.covers[0].status == 2)
        {
            self.buffer = None;
            self.buffer_stored = false;
            if self.cover_rect.w > 0 && self.cover_rect.h > 0 {
                let bytes = unsafe { (services.region_size)(self.cover_rect) };
                self.buffer = Buffer::allocate(services, abi::MEMORY_DEFAULT, bytes);
                prepared.can_snapshot = u8::from(self.buffer.is_some());
            }
        }
        prepared
    }
}

/// Draw the scene into the framebuffer.
#[inline(never)]
fn paint_buffered(
    commands: &[Command],
    command_count: u16,
    context: &mut PaintContext<'_>,
) -> bool {
    let scene = SceneView {
        commands: commands.as_ptr(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 1,
        command_count,
        text_len: 0,
        interaction_count: 0,
        refresh: 0,
        reserved: 0,
    };
    let services = context.services;
    let resources = Paint {
        context: core::ptr::from_mut(context).cast(),
        clear: None,
        text: None,
        resource_valid: Some(PaintContext::valid),
        resource: Some(PaintContext::paint),
    };
    unsafe { crate::app::scene::paint(services, &scene, &resources) != 0 }
}

struct PaintContext<'a> {
    state: &'a mut PaintState,
    identities: &'a [Identity],
    services: &'static abi::Resources,
}

impl PaintContext<'_> {
    fn footer_labels(&self) -> [abi::TerminatedText; 4] {
        let tr = |id| unsafe { self.services.translate_terminated(id) };
        let state = self.state.snapshot;
        [
            if state.continuing {
                tr(STR_RESUME)
            } else {
                abi::TerminatedText::from_cstr(c"")
            },
            tr(STR_SELECT),
            tr(if state.grid { STR_DIR_LEFT } else { STR_DIR_UP }),
            tr(if state.grid {
                STR_DIR_RIGHT
            } else {
                STR_DIR_DOWN
            }),
        ]
    }

    fn text(&mut self, handle: TextResource) -> Option<abi::Text> {
        Texts {
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            fits: None,
            identities: self.identities,
            prepared: &mut self.state.texts,
            services: self.services,
        }
        .lookup(handle)
    }

    unsafe extern "C" fn valid(context: *mut c_void, handle: u32, generation: u32) -> u8 {
        let this = unsafe { &mut *context.cast::<Self>() };
        if generation != 1 {
            return 0;
        }
        let valid = match Resource::decode(handle) {
            Some(Resource::Text(text)) => this.text(text).is_some(),
            Some(Resource::Cover(index)) => usize::from(index) < this.identities.len(),
            Some(Resource::MenuIcon(index)) => usize::from(index) < this.state.texts.count,
            Some(Resource::GridCover(index)) => {
                this.state.snapshot.grid && usize::from(index) < this.identities.len()
            }
            Some(Resource::GridIcon(_)) => this.state.snapshot.grid,
            Some(_) => true,
            None => false,
        };
        u8::from(valid)
    }

    unsafe extern "C" fn paint(
        context: *mut c_void,
        _target: *const GlyphTarget,
        command: *const Command,
        clip: Rect,
    ) {
        let this = unsafe { &mut *context.cast::<Self>() };
        let command = unsafe { &*command };
        let Some(resource) = Resource::decode(command.resource) else {
            return;
        };
        if let Resource::Text(text) = resource {
            if let Some(text) = this.text(text) {
                unsafe { this.services.draw_text(command, clip, text) };
            }
            return;
        }
        let rect = command.rect;
        #[cfg(not(any(test, feature = "app-test")))]
        use super::home_platform::{artwork, Art};
        #[cfg(not(any(test, feature = "app-test")))]
        // The scene lends its validated target exclusively for this resource.
        let draw = |art| unsafe { artwork(_target, rect, art) };
        #[cfg(not(any(test, feature = "app-test")))]
        let icon = |index| draw(Art::Icon(index));
        #[cfg(any(test, feature = "app-test"))]
        let icon = |index| unsafe { (this.services.icon_draw)(index, rect) };
        if this.state.snapshot.grid {
            #[cfg(not(all(feature = "band-only", target_os = "none")))]
            if let Resource::GridCover(index) = resource {
                let index = usize::from(index);
                if let Some(cache) = &mut this.state.grid_cache {
                    cache.paint(index, rect, &this.state.grid_paths[index]);
                }
                return;
            }
            if let Resource::GridIcon(index) = resource {
                icon([1, 2, 3, 4, 5, 0][usize::from(index)]);
                return;
            }
        }
        if let Resource::Cover(index) = resource {
            let index = usize::from(index);
            if let Some(path) = home_books::thumbnail(
                this.services,
                &this.state.covers[index],
                view::thumbnail_height(this.state.layout),
            ) {
                if let Some(mut bitmap) = Bitmap::open(&path) {
                    bitmap.draw(rect, 0);
                }
            }
            return;
        }
        if let Resource::MenuIcon(index) = resource {
            let key = this.state.texts.keys[usize::from(index)] as usize;
            icon([0, 1, 2, 3, 3, 4, 5][key]);
            return;
        }
        match resource {
            Resource::Header => {
                #[cfg(any(test, feature = "app-test", not(feature = "band-only")))]
                let title = if !this.state.snapshot.grid && this.state.layout.continue_in_menu != 0
                {
                    this.identities.first().map(|book| book.title.wire())
                } else {
                    None
                };
                #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
                unsafe {
                    super::header::home(rect, title)
                };
                #[cfg(any(test, feature = "app-test"))]
                unsafe {
                    (this.services.header_draw)(
                        rect,
                        title.unwrap_or(abi::Text {
                            data: core::ptr::null(),
                            len: 0,
                        }),
                        abi::Text {
                            data: core::ptr::null(),
                            len: 0,
                        },
                        0,
                    )
                };
            }
            Resource::Footer => {
                let labels = this.footer_labels();
                unsafe { this.services.draw_footer(&labels) };
            }
            Resource::Restore => {
                if let Some(buffer) = &this.state.buffer {
                    buffer.write(this.state.restore_rect, 0, buffer.len());
                }
            }
            Resource::Snapshot => {
                let stored = this
                    .state
                    .buffer
                    .as_mut()
                    .is_some_and(|buffer| buffer.read(this.state.cover_rect, 0, buffer.len()));
                if !stored {
                    this.state.buffer = None;
                }
                this.state.buffer_stored = stored;
                this.state.cover_rendered = stored;
            }
            #[cfg(not(any(test, feature = "app-test")))]
            Resource::MaskCorners => draw(Art::Mask),
            #[cfg(not(any(test, feature = "app-test")))]
            Resource::Ribbon => draw(Art::Ribbon(command.paint != 1)),
            #[cfg(any(test, feature = "app-test"))]
            Resource::MaskCorners => super::home_platform::mask(this.services, rect),
            #[cfg(any(test, feature = "app-test"))]
            Resource::Ribbon => {
                super::home_platform::draw_ribbon(this.services, rect, command.paint)
            }
            Resource::Placeholder => super::icons::placeholder(rect),
            Resource::CoverIcon => icon(6),
            _ => {}
        }
    }
}

fn standard_layout(theme: abi::Theme) -> view::Layout {
    view::Layout {
        screen: theme.screen,
        content: theme.content,
        safe: theme.safe,
        title_font: theme.title_font,
        small_font: theme.small_font,
        tiny_font: theme.tiny_font,
        top_padding: theme.top_padding,
        header_height: theme.header_height,
        home_top: theme.home_top,
        tile_height: theme.tile_height,
        cover_height: theme.cover_height,
        side_padding: theme.side_padding,
        spacing: theme.spacing,
        menu_top: theme.menu_top,
        menu_height: theme.menu_height,
        menu_gap: theme.menu_gap,
        hints_height: theme.hints_height,
        scroll_width: theme.scroll_width,
        scroll_offset: theme.scroll_offset,
        theme: theme.theme,
        continue_in_menu: theme.continue_in_menu,
        columns: theme.columns,
    }
}

fn grid_layout(theme: abi::Theme, progress: i32, services: &abi::Resources) -> grid::Layout {
    grid::Layout {
        screen: theme.screen,
        safe: theme.safe,
        body_font: theme.body_font,
        small_font: theme.small_font,
        title_font: theme.title_font,
        progress,
        space_sm: (unsafe { services.line_height(theme.body_font) } / 6).max(4) as i16,
        space_lg: 16,
        header_side: theme.header_side,
        header_top: theme.top_padding,
        header_height: theme.battery_height,
        corner: theme.corner,
        tab_height: theme.tab_height,
        tab_height_pct: theme.tab_height_pct,
        tab_width_pct: theme.tab_width_pct,
        tab_offset: theme.tab_offset,
        touch: theme.touch,
        body_bold: theme.body_bold,
    }
}

#[cfg(test)]
mod tests {
    use super::super::stable_owner::StableOwner;
    use super::*;
    use alloc::boxed::Box;
    use core::sync::atomic::{AtomicU8, Ordering};
    use xp_ui::home::view::Texts as _;
    static MEASUREMENTS: AtomicU8 = AtomicU8::new(0);
    unsafe extern "C" fn width(text: abi::Text, _: i32, _: u8) -> i32 {
        MEASUREMENTS.fetch_add(1, Ordering::Relaxed);
        text.len as i32 * 40
    }

    #[test]
    fn validation_does_not_wrap() {
        let mut services = super::super::test_resources::resources();
        services.text_width = width;
        let services_owner = StableOwner::from(Box::new(services));
        // All table users below drop before this scoped owner.
        let services = unsafe { services_owner.pointer().as_ref() };
        let identities: Vec<_> = [&b"ab"[..], b"abc", b"a"]
            .into_iter()
            .map(|title| Identity {
                path: Text::default(),
                title: Text::copy(title).unwrap(),
                author: Text::default(),
            })
            .collect();
        let mut state = PaintState::default();
        MEASUREMENTS.store(0, Ordering::Relaxed);
        for book in 0..3 {
            Texts {
                identities: &identities,
                prepared: &mut state.texts,
                services,
            }
            .wrap(TextResource::Title(book), 1, 40, 3, false)
            .unwrap();
        }
        let measured = MEASUREMENTS.load(Ordering::Relaxed);
        assert!(measured > 0);
        let mut context = PaintContext {
            state: &mut state,
            identities: &identities,
            services,
        };
        for (book, count) in [2, 3, 1].into_iter().enumerate() {
            for line in 0..4 {
                let handle = Resource::Text(TextResource::WrappedTitle {
                    book: book as u8,
                    line,
                })
                .encode();
                assert_eq!(
                    unsafe {
                        PaintContext::valid((&mut context as *mut PaintContext).cast(), handle, 1)
                    } != 0,
                    line < count
                );
                assert_eq!(
                    unsafe {
                        PaintContext::valid((&mut context as *mut PaintContext).cast(), handle, 2)
                    },
                    0
                );
            }
        }
        assert_eq!(
            MEASUREMENTS.load(Ordering::Relaxed),
            measured,
            "validation must not wrap prepared titles"
        );
    }
    use core::sync::atomic::AtomicBool;
    use xp_ui::model::{BACK, CONFIRM, NAV_NEXT, POWER, TOUCH_HELD, TOUCH_PRESSED, TOUCH_RELEASED};
    static BUILD_OK: AtomicBool = AtomicBool::new(true);
    static PAINT_OK: AtomicBool = AtomicBool::new(true);
    static GRID_PAINT: AtomicBool = AtomicBool::new(false);
    static ENTERING: core::sync::atomic::AtomicPtr<Home> =
        core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
    unsafe extern "C" fn noop() {}
    unsafe extern "C" fn diagnostic(_: u8, _: u32, _: u32) {}
    unsafe extern "C" fn display_geometry() -> abi::DisplayGeometry {
        abi::DisplayGeometry {
            width: 480,
            height: 800,
            orientation: 0,
            frame_available: 0,
            uc8253: 0,
        }
    }
    unsafe extern "C" fn settings() -> abi::HomeSettings {
        abi::HomeSettings {
            grid: 0,
            plugins: 0,
            opds: 0,
            library_metadata: 0,
        }
    }
    unsafe extern "C" fn theme(out: *mut abi::Theme, _: *mut xp_ui::utility::Facts) {
        unsafe { *out = core::mem::zeroed() };
        let out = unsafe { &mut *out };
        out.screen = Rect {
            x: 0,
            y: 0,
            w: 480,
            h: 800,
        };
        out.content = Rect {
            x: 6,
            y: 0,
            w: 468,
            h: 800,
        };
        out.safe = out.screen;
        out.title_font = 12;
        out.small_font = 10;
        out.tiny_font = 8;
        out.body_font = 12;
        out.top_padding = 10;
        out.header_height = 50;
        out.home_top = 60;
        out.tile_height = 250;
        out.cover_height = 180;
        out.side_padding = 20;
        out.spacing = 10;
        out.menu_top = 12;
        out.menu_height = 42;
        out.menu_gap = 6;
        out.hints_height = 40;
        out.scroll_width = 4;
        out.scroll_offset = 6;
        out.columns = 3;
        out.tab_height = 40;
    }
    unsafe extern "C" fn recents(sink: abi::BookSink, context: *mut c_void) -> u8 {
        let empty = abi::Text::from_bytes(b"");
        for path in [b"/one".as_slice(), b"/two", b"/three"] {
            if let Some(home) = unsafe { ENTERING.load(Ordering::Relaxed).as_ref() } {
                assert_eq!(unsafe { home.render(&mut RenderCache::default()) }, None);
            }
            let book = abi::Book {
                path: abi::Text::from_bytes(path),
                title: empty,
                author: empty,
                cover: empty,
            };
            if unsafe { sink(context, &book) } == 0 {
                return 0;
            }
        }
        1
    }
    unsafe extern "C" fn measure(text: abi::Text, _: i32, _: u8) -> i32 {
        if BUILD_OK.load(Ordering::Relaxed) {
            text.len as i32 * 6
        } else {
            i32::MAX
        }
    }
    unsafe extern "C" fn line(_: i32) -> i32 {
        20
    }
    unsafe extern "C" fn translate(_: u16) -> abi::Text {
        abi::Text::from_terminated(b"label\0")
    }
    unsafe extern "C" fn region(_: Rect) -> usize {
        0
    }
    unsafe extern "C" fn paint(scene: *const SceneView, _: *const Paint) -> u8 {
        if GRID_PAINT.load(Ordering::Relaxed) {
            let scene = unsafe { &*scene };
            let commands =
                unsafe { core::slice::from_raw_parts(scene.commands, scene.command_count.into()) };
            assert_eq!(commands.first().unwrap().kind, Kind::Clear as u8);
            assert_eq!(commands.last().unwrap().kind, Kind::Page as u8);
            assert_eq!(commands.last().unwrap().resource, Resource::Footer.encode());
        }
        u8::from(PAINT_OK.load(Ordering::Relaxed))
    }
    unsafe extern "C" fn refresh(_: u8) {}
    struct Fixture {
        home: Home,
        _services: StableOwner<abi::Resources>,
        _runtime: StableOwner<abi::Runtime>,
    }
    impl core::ops::Deref for Fixture {
        type Target = Home;
        fn deref(&self) -> &Home {
            &self.home
        }
    }
    fn fixture() -> Fixture {
        let mut services = super::super::test_resources::resources();
        services.settings_snapshot = settings;
        services.recents_visit = recents;
        services.theme_snapshot = theme;
        services.translate = translate;
        services.text_width = measure;
        services.line_height = line;
        services.region_size = region;
        services.paint_scene = paint;
        services.refresh = refresh;
        let mut runtime = super::super::test_resources::runtime();
        runtime.model_lock = noop;
        runtime.model_unlock = noop;
        runtime.diagnostic = diagnostic;
        runtime.display_geometry = display_geometry;
        let services = StableOwner::from(Box::new(services));
        let runtime = StableOwner::from(Box::new(runtime));
        Fixture {
            // Home drops before the table owners in this fixture.
            home: Home::new(
                unsafe { services.pointer().as_ref() },
                unsafe { runtime.pointer().as_ref() },
                || {},
                0,
                false,
            ),
            _services: services,
            _runtime: runtime,
        }
    }

    #[test]
    fn in_place_home_matches_constructor() {
        let fixture = fixture();
        for menu in [0, 3, 5] {
            for clean in [false, true] {
                let expected = Home::new(fixture.services, fixture.runtime, || {}, menu, clean);
                let mut storage = Box::<Home>::new_uninit();
                unsafe {
                    Home::initialize(
                        storage.as_mut_ptr(),
                        expected.services,
                        expected.runtime,
                        expected.request_update,
                        menu,
                        clean,
                    );
                }
                let actual = unsafe { storage.assume_init() };
                assert!(core::ptr::eq(actual.services, expected.services));
                assert!(core::ptr::eq(actual.runtime, expected.runtime));
                assert_eq!(
                    actual.request_update as usize,
                    expected.request_update as usize
                );
                assert_eq!(actual.initial_menu, expected.initial_menu);
                assert_eq!(actual.clean_initial, expected.clean_initial);
                assert!(unsafe { &*actual.identities.get() }.is_empty());
                let frame = unsafe { &*actual.render.get() };
                assert!(frame.commands.is_empty());
                let paint = &frame.paint;
                assert!(paint.covers.is_empty());
                assert!(paint.grid_paths.iter().all(Text::is_empty));
                assert!(paint.grid_cache.is_none());
                assert_eq!(paint.grid_height, 0);
                assert_eq!(paint.texts.reading_progress, -1);
                assert!(paint.buffer.is_none());
                assert_eq!(paint.cover_rect, Rect::default());
                assert_eq!(paint.restore_rect, Rect::default());
                assert!(!paint.cover_rendered);
                assert!(!paint.buffer_stored);
                // Exercise the initialized model without the shared paint-test leaves.
                assert!(actual.model.with(Model::begin_render).is_none());
                assert!(expected.model.with(Model::begin_render).is_none());
                let state = HomeState::new(3, false, true, false, true);
                assert!(actual.model.with(|model| model.complete_entry(state)));
                assert!(expected.model.with(|model| model.complete_entry(state)));
                assert_eq!(
                    actual.model.with(Model::begin_render).unwrap().books,
                    expected.model.with(Model::begin_render).unwrap().books
                );
            }
        }
    }

    #[test]
    #[ignore = "Miri negative control: uninitialized Home field must fail"]
    fn in_place_home_read_before_init_negative_control() {
        let storage = Box::<Home>::new_uninit();
        let menu = unsafe { core::ptr::addr_of!((*storage.as_ptr()).initial_menu).read() };
        core::hint::black_box(menu);
    }

    #[test]
    fn family_build_and_paint_rejection() {
        for first in [false, true] {
            for build_failure in [false, true] {
                BUILD_OK.store(true, Ordering::Relaxed);
                PAINT_OK.store(true, Ordering::Relaxed);
                let home = fixture();
                ENTERING.store((&*home as *const Home).cast_mut(), Ordering::Relaxed);
                home.enter();
                ENTERING.store(core::ptr::null_mut(), Ordering::Relaxed);
                let mut widths = RenderCache::default();
                let mut updates = 0;
                let mut effects = 0;
                let dispatch = |input, updates: &mut u32, effects: &mut u32| {
                    if let InputResult::Update(update) = home.input(input) {
                        *updates += 1;
                        *effects += u32::from(update.action.is_some());
                    }
                };
                dispatch(
                    Input {
                        released: CONFIRM,
                        ..Input::default()
                    },
                    &mut updates,
                    &mut effects,
                );
                assert_eq!(updates, 1, "pre-first-paint input remains live");
                if first {
                    assert_eq!(unsafe { home.render(&mut widths) }, Some(true));
                }
                BUILD_OK.store(!build_failure, Ordering::Relaxed);
                PAINT_OK.store(build_failure, Ordering::Relaxed);
                assert_eq!(unsafe { home.render(&mut widths) }, Some(false));
                let before = updates;
                let before_effects = effects;
                for button in [CONFIRM, NAV_NEXT, POWER] {
                    dispatch(
                        Input {
                            pressed: button,
                            held: button,
                            held_ms: 1001,
                            ..Input::default()
                        },
                        &mut updates,
                        &mut effects,
                    );
                    dispatch(
                        Input {
                            released: button,
                            held_ms: 1001,
                            ..Input::default()
                        },
                        &mut updates,
                        &mut effects,
                    );
                }
                dispatch(
                    Input {
                        touch_flags: TOUCH_PRESSED | TOUCH_HELD,
                        ..Input::default()
                    },
                    &mut updates,
                    &mut effects,
                );
                dispatch(
                    Input {
                        touch_flags: TOUCH_RELEASED,
                        ..Input::default()
                    },
                    &mut updates,
                    &mut effects,
                );
                assert_eq!((updates, effects), (before, before_effects));
                dispatch(
                    Input {
                        released: BACK,
                        ..Input::default()
                    },
                    &mut updates,
                    &mut effects,
                );
                assert_eq!(
                    effects, before_effects,
                    "Home Back must not act while rejected"
                );
                BUILD_OK.store(true, Ordering::Relaxed);
                PAINT_OK.store(true, Ordering::Relaxed);
                assert_eq!(unsafe { home.render(&mut widths) }, Some(true));
                dispatch(
                    Input {
                        released: CONFIRM,
                        ..Input::default()
                    },
                    &mut updates,
                    &mut effects,
                );
                assert_eq!(updates, before + 1);
            }
        }
        let home = fixture();
        home.model
            .with(|model| model.complete_entry(HomeState::new(0, true, false, false, false)));
        GRID_PAINT.store(true, Ordering::Relaxed);
        assert_eq!(
            unsafe { home.render(&mut RenderCache::default()) },
            Some(true)
        );
        GRID_PAINT.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod backup_lifetime_tests {
    use super::super::stable_owner::StableOwner;
    use super::*;
    use alloc::{boxed::Box, vec};
    use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

    static MODE: AtomicU8 = AtomicU8::new(0);
    static RELEASED: AtomicBool = AtomicBool::new(false);
    static GENERATED: AtomicBool = AtomicBool::new(false);
    static UPDATED: AtomicBool = AtomicBool::new(false);
    static RECENT_CLEARED: AtomicBool = AtomicBool::new(false);
    static ATTEMPTS: AtomicU8 = AtomicU8::new(0);
    static CLOSE_COUNT: AtomicU8 = AtomicU8::new(0);
    unsafe extern "C" fn noop() {}
    unsafe extern "C" fn allocate(_: u8, _: usize) -> *mut u8 {
        core::ptr::NonNull::<u8>::dangling().as_ptr()
    }
    unsafe extern "C" fn release(_: u8, _: *mut u8) {
        assert!(!GENERATED.load(Relaxed));
        RELEASED.store(true, Relaxed);
    }
    unsafe extern "C" fn exists(_: abi::Text) -> u8 {
        u8::from(MODE.load(Relaxed) == 0)
    }
    unsafe extern "C" fn thumbnail(
        _: abi::Text,
        _: i32,
        sink: abi::TextSink,
        context: *mut c_void,
    ) -> u8 {
        unsafe { sink(context, abi::Text::from_bytes(b"cover.bmp")) }
    }
    unsafe extern "C" fn open(_: u8, _: abi::Text) -> *mut c_void {
        if MODE.load(Relaxed) == 1 {
            core::ptr::null_mut()
        } else {
            core::ptr::NonNull::<u8>::dangling().as_ptr().cast()
        }
    }
    unsafe extern "C" fn no_parser(
        _: *mut c_void,
        _: *mut *mut c_void,
        _: *mut *const c_void,
    ) -> *mut c_void {
        assert_eq!(MODE.load(Relaxed), 2);
        core::ptr::null_mut()
    }
    fn source() -> home_books::ThumbnailResult {
        use home_books::ThumbnailResult::*;
        let attempt = ATTEMPTS.fetch_add(1, Relaxed);
        assert!(RELEASED.load(Relaxed));
        assert!(!UPDATED.load(Relaxed));
        GENERATED.store(true, Relaxed);
        match MODE.load(Relaxed) {
            3 => Failed, // Ordinary failure clears the stale recent cover.
            5 if attempt == 0 => OutOfMemory,
            6 => OutOfMemory, // Two allocation failures defer the batch until input.
            _ => Saved,
        }
    }
    unsafe extern "C" fn close(_: *mut c_void) {
        assert_eq!(CLOSE_COUNT.fetch_add(1, Relaxed), 0);
    }
    unsafe extern "C" fn translate(_: u16) -> abi::Text {
        abi::Text::from_terminated(b"Loading\0")
    }
    unsafe extern "C" fn popup(_: abi::Text) -> Rect {
        assert!(!RELEASED.load(Relaxed));
        Rect::default()
    }
    unsafe extern "C" fn progress(_: Rect, _: i32) {
        assert!(!RELEASED.load(Relaxed));
    }
    unsafe extern "C" fn migrated_cover(_: *mut c_void, _: *mut u8) -> abi::Text {
        abi::Text::from_bytes(b"new")
    }
    unsafe extern "C" fn recent(book: *const abi::Book) {
        assert!(GENERATED.load(Relaxed));
        assert_ne!(MODE.load(Relaxed), 6);
        if MODE.load(Relaxed) != 3 {
            assert_eq!(
                unsafe { (*book).cover.bytes() },
                Some(&b"new/thumb_[HEIGHT].bmp"[..])
            );
            return;
        }
        assert_eq!(unsafe { (*book).cover.bytes() }, Some(&b""[..]));
        RECENT_CLEARED.store(true, Relaxed);
    }
    fn update() {
        assert!(GENERATED.load(Relaxed));
        UPDATED.store(true, Relaxed);
    }

    #[test]
    fn publish_once_after_all_covers_close_and_the_model_is_loaded() {
        use super::super::dialog_tests;
        use core::cell::RefCell;

        std::thread_local! {
            static EVENTS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        }
        fn generate() -> home_books::ThumbnailResult {
            EVENTS.with_borrow_mut(|events| events.push("generate"));
            home_books::ThumbnailResult::Saved
        }
        unsafe extern "C" fn closed(_: *mut c_void) {
            EVENTS.with_borrow_mut(|events| events.push("close"));
        }
        unsafe extern "C" fn unlocked() {
            EVENTS.with_borrow_mut(|events| events.push("unlock"));
        }
        fn redraw() {
            EVENTS.with_borrow_mut(|events| events.push("redraw"));
        }
        unsafe extern "C" fn saved(_: *const abi::Book) {}

        let _serial = dialog_tests::APP_LOCK.lock().unwrap();
        MODE.store(4, Relaxed);
        RELEASED.store(false, Relaxed);
        let mut services = super::super::test_resources::resources();
        services.path_exists = exists;
        services.thumbnail_path = thumbnail;
        services.home_books.book_open = open;
        services.book_cache = migrated_cover;
        home_books::MOCK_THUMBNAIL.set(generate);
        services.book_close = closed;
        services.translate = translate;
        services.popup_draw = popup;
        services.popup_progress = progress;
        services.recent_update = saved;
        let services = StableOwner::from(Box::new(services));
        let mut runtime = super::super::test_resources::runtime();
        runtime.model_lock = noop;
        runtime.model_unlock = unlocked;
        let runtime = StableOwner::from(Box::new(runtime));
        for count in 1..=3 {
            let mut home = Home::new(
                unsafe { services.pointer().as_ref() },
                unsafe { runtime.pointer().as_ref() },
                redraw,
                0,
                false,
            );
            let identities: Vec<_> = [b"/a.epub".as_slice(), b"/b.txt", b"/c.epub"][..count]
                .iter()
                .map(|path| Identity {
                    path: Text::copy(path).unwrap(),
                    title: Text::default(),
                    author: Text::default(),
                })
                .collect();
            home.render.get_mut().paint.covers =
                (0..count).map(|_| Text::copy(b"cover").unwrap()).collect();
            home.load_covers(&identities);
            let mut expected = ["generate", "close"].repeat(count);
            expected.extend(["unlock", "redraw"]);
            assert_eq!(EVENTS.take(), expected);
        }
    }

    #[test]
    fn cached_batch_keeps_an_unrelated_redraw_pending() {
        use super::super::{app, dialog_tests};
        unsafe extern "C" fn cached(_: abi::Text) -> u8 {
            // An input or power request arrives while checking the thumbnail.
            app().unwrap().request(false);
            1
        }
        let _serial = dialog_tests::APP_LOCK.lock().unwrap();
        let app = dialog_tests::build_app();
        app.flush_update();
        let mut services = super::super::test_resources::resources();
        services.path_exists = cached;
        services.thumbnail_path = thumbnail;
        let services = StableOwner::from(Box::new(services));
        {
            let mut home = Home::new(
                unsafe { services.pointer().as_ref() },
                app.runtime,
                || panic!("cached covers need no redraw"),
                0,
                false,
            );
            home.render.get_mut().paint.covers = vec![Text::copy(b"cover").unwrap()];
            home.load_covers(&[Identity {
                path: Text::copy(b"/book.epub").unwrap(),
                title: Text::default(),
                author: Text::default(),
            }]);
            assert!(app.requested());
            app.flush_update();
            assert!(!app.requested());
        }
        dialog_tests::drop_app();
    }

    #[test]
    fn backup_survives_skips_but_leaves_before_generation() {
        // Cover preparation consults the global app for the EPUB leaves.
        let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
        let mut services = super::super::test_resources::resources();
        services.buffer_allocate = allocate;
        services.buffer_release = release;
        services.path_exists = exists;
        services.thumbnail_path = thumbnail;
        services.home_books.book_open = open;
        services.home_books.xtc_storage = no_parser;
        services.book_cache = migrated_cover;
        home_books::MOCK_THUMBNAIL.set(source);
        services.book_close = close;
        services.translate = translate;
        services.popup_draw = popup;
        services.popup_progress = progress;
        services.recent_update = recent;
        // Unexpected region reads/writes retain the panic leaves: no popup restore.
        let services_owner = StableOwner::from(Box::new(services));
        // Each loop's Home and buffer drop before these fake tables.
        let services = unsafe { services_owner.pointer().as_ref() };
        let mut runtime = super::super::test_resources::runtime();
        runtime.model_lock = noop;
        runtime.model_unlock = noop;
        let runtime_owner = StableOwner::from(Box::new(runtime));
        let runtime = unsafe { runtime_owner.pointer().as_ref() };
        for mode in 0..7 {
            MODE.store(mode, Relaxed);
            ATTEMPTS.store(0, Relaxed);
            RELEASED.store(false, Relaxed);
            GENERATED.store(false, Relaxed);
            UPDATED.store(false, Relaxed);
            RECENT_CLEARED.store(false, Relaxed);
            CLOSE_COUNT.store(0, Relaxed);
            let home = Home::new(services, runtime, update, 0, false);
            let identities = [Identity {
                path: Text::copy(if mode == 2 {
                    b"/book.xtc"
                } else {
                    b"/book.epub"
                })
                .unwrap(),
                title: Text::default(),
                author: Text::default(),
            }];
            unsafe {
                *home.render.get() = Frame {
                    commands: Vec::new(),
                    paint: PaintState {
                        covers: vec![Text::copy(b"cover").unwrap()],
                        buffer: Buffer::allocate(services, abi::MEMORY_DEFAULT, 14694),
                        buffer_stored: true,
                        cover_rendered: true,
                        ..PaintState::default()
                    },
                };
            }
            let thumbnail = || Text::copy(b"cover.bmp").unwrap();
            let rect = Rect {
                w: 8,
                h: 8,
                ..Rect::default()
            };
            let info = view::Cover {
                width: 8,
                height: 8,
                status: 2,
            };
            let masks = &mut unsafe { &mut *home.render.get() }.paint.masks;
            masks.prepare(rect, 0, 0);
            masks.identify(0, thumbnail(), info);
            masks.reserve(
                &[Command {
                    resource: Resource::Cover(0).encode(),
                    rect,
                    ..Command::default()
                }],
                &mut [info; 3],
            );
            masks.save(0, rect, rect, rect, &[1; 8]);
            home.load_covers(&identities);
            assert_eq!(CLOSE_COUNT.load(Relaxed), u8::from(mode >= 2));
            assert_eq!(ATTEMPTS.load(Relaxed), [0, 0, 0, 1, 1, 2, 2][mode as usize]);
            let frame = unsafe { &*home.render.get() };
            let generated = mode >= 3;
            assert_eq!(frame.paint.masks.get(0, rect, rect).is_none(), generated);
            assert_eq!(frame.paint.masks.info(0, &thumbnail()).is_none(), generated);
            assert_eq!(GENERATED.load(Relaxed), generated);
            assert_eq!(RELEASED.load(Relaxed), generated);
            assert_eq!(UPDATED.load(Relaxed), generated && mode != 6);
            assert_eq!(frame.paint.buffer.is_none(), generated);
            assert_eq!(frame.paint.buffer_stored, !generated);
            assert_eq!(frame.paint.cover_rendered, !generated || mode == 6);
            assert_eq!(frame.paint.covers[0].is_empty(), mode == 3);
            assert_eq!(RECENT_CLEARED.load(Relaxed), mode == 3);
            if mode == 6 {
                assert_eq!(frame.paint.covers[0].bytes(), b"cover");
            } else if mode > 3 {
                assert_eq!(frame.paint.covers[0].bytes(), b"new/thumb_[HEIGHT].bmp");
            }
            GENERATED.store(false, Relaxed);
        }
    }
}
