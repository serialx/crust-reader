//! Sleep owns the detached display operands, never the outgoing activity.
//! No native entry point. The navigation owner supplies the render guard.
extern crate alloc;

use alloc::{boxed::Box, vec::Vec};
use xp_ui::{
    boot::{
        sleep::{self, Host, Recipe, Rows},
        view,
    },
    keyboard::{
        owner::{storage::Memory, KeyPainter, KeyboardImage, Resources},
        Layouts,
    },
    keyboard_view::Metrics,
    scene::{Arena, Command, Kind, Refresh, Scene},
};

/// Held in the incoming stable owner. The address published at freeze is
/// identity only. A replay during teardown borrows the same prepared rows.
pub struct Entry<R: Recipe> {
    previous: Rows<R>,
}

impl<R: Recipe> Entry<R> {
    pub fn new() -> Self {
        Self {
            previous: Rows::Empty,
        }
    }

    pub fn freeze(&mut self, host: &impl Host<Recipe = R>) {
        sleep::freeze(host, &mut self.previous);
    }

    pub fn replay(&mut self, use_rows: impl FnOnce(&mut Rows<R>)) -> bool {
        if !self.previous.prepare() {
            return false;
        }
        use_rows(&mut self.previous);
        true
    }

    pub fn enter(&mut self, host: &impl Host<Recipe = R>) {
        sleep::enter(host, &mut self.previous);
    }
}

/// The frame drops before the four commands it can still reference.
/// A parked source's Drop swaps it back before the frame is released.
pub struct Standby<F, P> {
    parked: Option<P>,
    frame: Option<F>,
    commands: Vec<Command>,
}

impl<F, P> Default for Standby<F, P> {
    fn default() -> Self {
        Self {
            parked: None,
            frame: None,
            commands: Vec::new(),
        }
    }
}

impl<F, P> Standby<F, P> {
    pub fn reserve(
        &mut self,
        layout: view::Layout,
        dark: bool,
        width: impl FnMut(u32, i32, u8) -> i32,
        install: impl FnOnce(&[Command], bool) -> Option<(F, P)>,
    ) -> bool {
        if !self.commands.is_empty() || self.commands.try_reserve_exact(4).is_err() {
            return false;
        }
        self.commands.resize(4, Command::default());
        let Some(scene) = (Boot::Sleep { dark }).build(layout, &mut self.commands, width) else {
            return false;
        };
        let Some((frame, parked)) = install(scene.commands, dark) else {
            return false;
        };
        self.frame = Some(frame);
        self.parked = Some(parked);
        true
    }

    pub fn swap(&mut self) {
        drop(self.parked.take());
    }
}

pub enum Boot {
    Sleep { dark: bool },
    Blank,
    Moon { bottom: i16, left: i16, radius: u8 },
}

impl Boot {
    pub fn build<'a>(
        &self,
        mut layout: view::Layout,
        commands: &'a mut [Command],
        mut width: impl FnMut(u32, i32, u8) -> i32,
    ) -> Option<Scene<'a>> {
        layout.view = match self {
            Self::Sleep { .. } => 1,
            Self::Blank => 2,
            Self::Moon { .. } => 3,
        };
        layout.flags = u16::from(matches!(self, Self::Sleep { dark: true }));
        layout.refresh = Refresh::None as u8;
        let mut arena = Arena::new(commands, &mut [], &mut []).ok()?;
        view::view(&mut arena, &layout, &mut width).ok()?;
        let count = arena.finish(Refresh::None, 1).ok()?.commands.len();
        if let Self::Moon {
            bottom,
            left,
            radius,
        } = *self
        {
            let [icon] = &commands[..count] else {
                return None;
            };
            if icon.resource != view::MOON {
                return None;
            }
            // ceil(r - sqrt(r²-d²)) == r - floor(sqrt(r²-d²)).
            let r = u32::from(radius);
            let d = r.saturating_sub(u32::try_from(bottom).ok()?);
            let mut command = *icon;
            command.rect.x = left.max((r - (r * r - d * d).isqrt()) as i16);
            command.rect.y = command.rect.y.checked_sub(bottom)?;
            commands[0] = command;
        }
        Some(Scene {
            commands: &commands[..count],
            text: &[],
            interactions: &[],
            generation: 1,
            refresh: Refresh::None,
        })
    }
}

/// A receipt records only the displayed operands. Rebuild can use the
/// renderer while the original control and its locks no longer exist.
pub trait Recorder<T> {
    type Pixels;
    fn orientation(&self) -> u8;
    fn set_orientation(&self, orientation: u8);
    /// Validate that the rebuilt plans reproduce the receipt before returning.
    fn record(&mut self, operands: &mut T) -> Option<Self::Pixels>;
    fn band(pixels: &mut Self::Pixels, first: i32, count: i32) -> Option<&[u8]>;
    fn release_underlay(&mut self, operands: &mut T);
}

/// T is the owned list or keyboard below. Device supplies a statically
/// selected recorder, never a function pointer from the outgoing screen.
pub struct Recorded<T, Device> {
    operands: T,
    device: Device,
    orientation: u8,
}

impl<T: 'static, Device: Recorder<T> + 'static> Recorded<T, Device> {
    pub fn capture(operands: T, device: Device) -> Self {
        let orientation = device.orientation();
        Self {
            operands,
            device,
            orientation,
        }
    }
}

impl<T, Device: Recorder<T>> Recipe for Recorded<T, Device> {
    type Pixels = Device::Pixels;
    fn rebuild(&mut self) -> Option<Self::Pixels> {
        let saved = self.device.orientation();
        self.device.set_orientation(self.orientation);
        let result = self.device.record(&mut self.operands);
        self.device.set_orientation(saved);
        result
    }
    fn release_pixels(&mut self, pixels: Self::Pixels) {
        drop(pixels);
        self.device.release_underlay(&mut self.operands);
    }
    fn band(pixels: &mut Self::Pixels, first: i32, count: i32) -> Option<&[u8]> {
        Device::band(pixels, first, count)
    }
}

/// The original resource handles are valid only while the outgoing owner
/// lives. Resolve in draw order, replacing them by one-based local indices.
/// L owns its labels, byte operands and any saved popup data.
pub struct List<L, Receipt> {
    pub receipt: Receipt,
    pub commands: Vec<Command>,
    pub leaves: Vec<L>,
}

impl<L: 'static, Receipt: 'static> List<L, Receipt> {
    pub fn capture(
        original: &[Command],
        count: u16,
        receipt: Receipt,
        mut describe: impl FnMut(&Command) -> Option<L>,
    ) -> Option<Self> {
        if count == 0 {
            return None;
        }
        let source = original.get(..usize::from(count))?;
        let mut commands = Vec::new();
        commands.try_reserve_exact(source.len()).ok()?;
        commands.extend_from_slice(source);
        let resource = |c: &Command| {
            matches!(
                Kind::from_byte(c.kind),
                Some(Kind::TextHandle | Kind::Bitmap | Kind::Page)
            )
        };
        if source.iter().any(|c| {
            matches!(
                Kind::from_byte(c.kind),
                None | Some(Kind::Text | Kind::HintText)
            )
        }) {
            return None;
        }
        let mut leaves = Vec::new();
        leaves
            .try_reserve_exact(source.iter().filter(|c| resource(c)).count())
            .ok()?;
        for c in commands.iter_mut().filter(|c| resource(c)) {
            leaves.push(describe(c)?);
            c.resource = leaves.len() as u32;
        }
        Some(Self {
            receipt,
            commands,
            leaves,
        })
    }
}

pub struct Keyboard<M: Memory, Receipt> {
    pub image: Box<KeyboardImage<M>>,
    pub receipt: Receipt,
}

impl<M: Memory, Receipt: 'static> Keyboard<M, Receipt> {
    pub fn capture<H: xp_ui::keyboard::owner::Host<Memory = M>>(
        keyboard: &xp_ui::keyboard::owner::Keyboard<H>,
        receipt: Option<Receipt>,
    ) -> Option<Self> {
        Some(Self {
            receipt: receipt?,
            image: keyboard.last_image()?,
        })
    }

    pub fn rebuild<T>(
        &self,
        layouts: &Layouts,
        metrics: &Metrics,
        painter: &impl KeyPainter,
        record: impl FnOnce(&Receipt, &Scene<'_>, &[u8], &mut dyn Resources) -> Option<T>,
    ) -> Option<T> {
        self.image
            .rebuild(layouts, metrics, painter, |scene, title, resources| {
                record(&self.receipt, scene, title, resources)
            })?
    }
}

/// A list (including keyboard chrome) replays its underlay first, then the
/// main plan and popups in order, with one inversion over the finished strip.
pub fn list_band<P>(
    plans: impl IntoIterator<Item = P>,
    strip: &mut [u8],
    underlay: Option<&[u8]>,
    invert: bool,
    mut replay: impl FnMut(P, &mut [u8]) -> bool,
) -> bool {
    if let Some(base) = underlay {
        if base.len() != strip.len() {
            return false;
        }
        strip.copy_from_slice(base);
    }
    let mut plans = plans.into_iter();
    let Some(main) = plans.next() else {
        return false;
    };
    if !replay(main, strip) || !plans.all(|p| replay(p, strip)) {
        return false;
    }
    if invert {
        for byte in strip {
            *byte = !*byte;
        }
    }
    true
}

/// One reference to a frozen page. A registry loan, if present, is released
/// before the page itself. Painting must not reopen the chapter or poll sensors.
pub trait Page {
    fn stride(&self) -> usize;
    fn height(&self) -> usize;
    fn paint(&self, bytes: &mut [u8], first: u16, count: u16);
}

pub trait SavedPage {
    type Page: Page;
    /// Reopen using the saved orientation, restoring it even on refusal.
    fn reopen(&self) -> Option<Self::Page>;
}

pub struct PagePixels<P> {
    strip: Vec<u8>,
    page: P,
}

impl<P: Page> PagePixels<P> {
    fn prepare(page: P) -> Option<Self> {
        let bytes = page.stride().checked_mul(80)?;
        let mut strip = Vec::new();
        strip.try_reserve_exact(bytes).ok()?;
        strip.resize(bytes, 0);
        Some(Self { strip, page })
    }
}

pub enum Epub<S: SavedPage> {
    Shared(Option<S::Page>),
    Reopen(S),
}

impl<S: SavedPage> Epub<S> {
    /// A repeatable receipt is optional. Failure to save operands must
    /// still allow the first popup over the original page.
    pub fn capture(
        page: S::Page,
        repeat: bool,
        shared_or_multiple_images: bool,
        save: impl FnOnce() -> Option<S>,
    ) -> Option<Rows<Self>> {
        let pixels = PagePixels::prepare(page)?;
        let recipe = if !repeat {
            None
        } else if shared_or_multiple_images {
            Some(Self::Shared(None))
        } else {
            save().map(Self::Reopen)
        };
        Some(match recipe {
            Some(recipe) => Rows::Repeatable {
                pixels: Some(pixels),
                recipe,
            },
            None => Rows::Fixed(pixels),
        })
    }
}

impl<S: SavedPage> Recipe for Epub<S> {
    type Pixels = PagePixels<S::Page>;
    fn rebuild(&mut self) -> Option<Self::Pixels> {
        let page = match self {
            Self::Shared(page) => page.take()?,
            Self::Reopen(saved) => saved.reopen()?,
        };
        PagePixels::prepare(page)
    }
    fn release_pixels(&mut self, pixels: Self::Pixels) {
        if let Self::Shared(page) = self {
            *page = Some(pixels.page);
        }
    }
    fn band(pixels: &mut Self::Pixels, first: i32, count: i32) -> Option<&[u8]> {
        let first = u16::try_from(first).ok()?;
        let count = u16::try_from(count).ok()?;
        if count == 0 || usize::from(first) + usize::from(count) > pixels.page.height() {
            return None;
        }
        let len = usize::from(count).checked_mul(pixels.page.stride())?;
        let bytes = pixels.strip.get_mut(..len)?;
        pixels.page.paint(bytes, first, count);
        Some(bytes)
    }
}

/// The registry lock and recording of an open page stay with the reader.
/// The registry can hand us its one retained reference instead of refreezing.
pub trait Reader {
    type Saved: SavedPage;
    /// # Safety
    /// Transfer exactly one retained reference from OpenReaderPage::borrow.
    unsafe fn adopt_retained_page(
        page: core::ptr::NonNull<core::ffi::c_void>,
    ) -> <Self::Saved as SavedPage>::Page;
    /// # Safety
    /// Caller holds the reader render guard for capture and registry updates.
    unsafe fn freeze_page_for_sleep(
        &self,
        lost_partial: &mut bool,
    ) -> Option<<Self::Saved as SavedPage>::Page>;
    /// # Safety
    /// Caller holds the reader render guard and the original page is current.
    unsafe fn save_page_for_sleep(&self) -> Option<Self::Saved>;
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub struct Plans {
    pub target: xp_core::glyph::GlyphTarget,
    pub main: Box<crate::ui_plan::Plan>,
    pub popups: Vec<Box<crate::ui_plan::Plan>>,
    pub scratch: Vec<u8>,
    pub invert: bool,
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
impl Plans {
    /// # Safety
    /// All recorded glyphs and masks must remain pinned through this call.
    pub unsafe fn band(&mut self, first: i32, count: i32, base: Option<&[u8]>) -> Option<&[u8]> {
        let target = &mut self.target;
        if first < 0 || count <= 0 || first.checked_add(count)? > target.height {
            return None;
        }
        let len = usize::try_from(count.checked_mul(target.stride)?).ok()?;
        let strip = self.scratch.get_mut(..len)?;
        target.origin_y = first;
        target.rows = count;
        target.strip = 1;
        target.buffer_len = len.try_into().ok()?;
        let plans = core::iter::once(&self.main).chain(&self.popups);
        list_band(plans, strip, base, self.invert, |plan, bytes| {
            target.buffer = bytes.as_mut_ptr();
            let painted = unsafe { crate::ui_plan::xp_ui_plan_replay(plan, target) };
            target.buffer = core::ptr::null_mut();
            painted
        })
        .then_some(strip)
    }
}
