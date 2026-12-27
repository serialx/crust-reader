#![forbid(unsafe_code)]
//! Synchronous sleep presentation. The application owns the render guard and
//! outgoing activities. Only the detached rows survive across their teardown.
use super::{sleep_plan, SleepPlan, SleepRoute};

#[derive(Clone, Copy)]
pub struct Inputs {
    pub mode: u8,
    pub timeout: bool,
    pub quick_after_timeout: bool,
    pub reader: bool,
    pub inverted: bool,
}

impl Inputs {
    pub fn plan(self) -> SleepPlan {
        sleep_plan(
            self.mode,
            self.timeout,
            self.quick_after_timeout,
            self.reader,
            self.inverted,
        )
    }
}

#[path = "sleep_rows.rs"]
mod rows;
pub use rows::{Capture, Recipe, Rows, Source};

/// The installed source owns its scratch until the file has been closed
/// and any incomplete frame removed. Save logical rows in increasing order,
/// even on a panel whose physical transfer starts at the bottom.
pub trait Moon {
    fn logical_band(&mut self, first: usize, count: usize) -> Option<&[u8]>;
}

pub trait FrameFile {
    fn write(&mut self, bytes: &[u8]) -> usize;
    fn close(self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Fast,
    GrayBaseFast,
    Half,
    Full,
}

pub struct Panel {
    pub stride: usize,
    pub height: usize,
    pub band_rows: usize,
    pub x3: bool,
    pub metalio: bool,
}

impl Panel {
    fn clean(&self) -> Transfer {
        if self.metalio {
            Transfer::Full
        } else {
            Transfer::Half
        }
    }

    fn save(&self, source: &mut impl Moon, mut file: impl FrameFile) -> bool {
        let mut saved = self.band_rows != 0 && self.stride != 0 && self.height != 0;
        let mut first = 0;
        while saved && first < self.height {
            let count = self.band_rows.min(self.height - first);
            saved = source.logical_band(first, count).is_some_and(|bytes| {
                Some(bytes.len()) == count.checked_mul(self.stride)
                    && file.write(bytes) == bytes.len()
            });
            first += count;
        }
        file.close() && saved
    }
}

pub trait Host {
    type Moon<'a>: Moon
    where
        Self: 'a;
    type File: FrameFile;
    /// Dropping the loan uninstalls the source after the synchronous transfer.
    type Installed<'a>
    where
        Self: 'a;
    type Recipe: Recipe;
    /// A single retained reference, released by Drop under the render guard.
    type ReaderPage;
    type Guard;
    type Orientation;
    /// Owns the reserved screen until the last transfer, including partial reservations.
    type Standby: Default;

    fn panel(&self) -> Panel;
    fn transfer(&self, kind: Transfer);
    fn open_frame(&self) -> Option<Self::File>;
    fn banded(&self) -> bool;
    /// Sample the current inputs to boot::sleep_plan at each call.
    fn inputs(&self) -> Inputs;
    /// Capture only sleep operands. A refused capture retains no partial recipe.
    fn capture_for_sleep(&self, capture: Capture) -> Option<Rows<Self::Recipe>>;
    fn publish(&self, rows: &Rows<Self::Recipe>);
    /// Clear the registry's sleeping flag and transfer its retained reference.
    fn take_reader_page(&self) -> Option<Self::ReaderPage>;
    fn try_lock(&self) -> Option<Self::Guard>;
    fn displayed(&self) -> Option<Source>;
    fn published_source(&self, rows: &Rows<Self::Recipe>) -> Source;
    fn unpublish(&self, rows: &Rows<Self::Recipe>);

    fn normalize(&self);
    fn invert_frame(&self);
    fn orientation(&self) -> Self::Orientation;
    fn restore(&self, orientation: Self::Orientation);
    fn was_reading(&self) -> bool;
    fn portrait(&self);
    fn reader_orientation(&self);
    fn refresh_vcom_if_usb(&self);
    fn reserve(&self, standby: &mut Self::Standby, dark: bool) -> bool;
    fn swap_reserved(&self, standby: &mut Self::Standby);
    fn message<'a>(
        &'a self,
        rows: &'a mut Rows<Self::Recipe>,
        invert: bool,
    ) -> Option<Self::Installed<'a>>;
    fn buffered_popup(&self, preserve: bool);
    fn release_fonts(&self);

    /// Install with the current panel polarity. The icon and saved bands
    /// remain logical pixels even when the transfer is inverted.
    fn moon<'a>(&'a self, rows: &'a mut Rows<Self::Recipe>) -> Option<Self::Moon<'a>>;
    fn frame_exists(&self) -> bool;
    fn remove_frame(&self);
    fn buffered_moon(&self) -> bool;
    fn blank(&self) -> Option<Self::Installed<'_>>;
    fn buffered_default(&self) -> bool;
    fn custom(&self) -> bool;
    /// An admitted cover owns its overlay attempt, including plain-cover retry.
    fn cover(&self, overlay: bool, background: Option<&mut Rows<Self::Recipe>>) -> Cover;
    fn overlay(
        &self,
        background: Option<&mut Rows<Self::Recipe>>,
        invert: bool,
        standby: Option<&mut Self::Standby>,
    ) -> bool;
}

pub enum Cover {
    Shown,
    Unavailable,
    Default,
}

/// Called by freeze_sleep_background under the application render guard.
/// The incoming owner keeps previous at a stable address until enter.
pub fn freeze<H: Host>(host: &H, previous: &mut Rows<H::Recipe>) {
    if !host.banded() {
        return;
    }
    let plan = host.inputs().plan();
    if capture(host, previous, &plan) {
        host.publish(previous);
    }
    drop(host.take_reader_page());
}

fn capture<H: Host>(host: &H, rows: &mut Rows<H::Recipe>, plan: &SleepPlan) -> bool {
    let Some(captured) = host.capture_for_sleep(Capture::from_plan(plan)) else {
        return false;
    };
    *rows = captured;
    !matches!(rows, Rows::Empty)
}

#[inline(never)]
fn recheck<H: Host>(host: &H, previous: &mut Rows<H::Recipe>, plan: &SleepPlan) {
    let guard = host.try_lock();
    let frozen = guard.is_some() && host.displayed() == Some(host.published_source(previous));
    host.unpublish(previous);
    if !frozen {
        previous.reset();
        if guard.is_some() {
            capture(host, previous, plan);
        }
    }
}

/// Called after publication and unlock. Bootstrap can enter without a prior freeze.
#[inline(never)]
pub fn enter<H: Host>(host: &H, previous: &mut Rows<H::Recipe>) {
    let plan = host.inputs().plan();
    if !host.banded() {
        return buffered(host, &plan);
    }
    recheck(host, previous, &plan);
    if plan.route == SleepRoute::Quick as u8 {
        return quick(host, previous);
    }
    if plan.normalize_polarity != 0 {
        host.normalize();
    }

    let mut standby = H::Standby::default();
    let mut background = Rows::default();
    let reserved = prepare_artwork(host, previous, &plan, &mut standby, &mut background);
    let fallback = paint_needs_default(host, &plan, Some(&mut background), Some(&mut standby));
    // Overlay transfer can still rebuild the reader's status with SD glyphs.
    if plan.release_fonts != 0 {
        host.release_fonts();
    }
    if !fallback {
        return;
    }
    if reserved {
        show_reserved(host, &mut standby);
    } else {
        // The first attempt ran beside the outgoing page. The page is gone now, and so is
        // the background of a picture that failed. The orientation is the same.
        background.reset();
        show_default(host, plan.dark_default != 0);
    }
}

/// Reserve the plain screen and show it at once.
#[inline(never)]
fn show_default<H: Host>(host: &H, dark: bool) {
    let mut standby = H::Standby::default();
    if host.reserve(&mut standby, dark) {
        show_reserved(host, &mut standby);
    }
}

fn show_reserved<H: Host>(host: &H, standby: &mut H::Standby) {
    host.swap_reserved(standby);
    host.transfer(host.panel().clean());
}

#[inline(never)]
fn prepare_artwork<H: Host>(
    host: &H,
    previous: &mut Rows<H::Recipe>,
    plan: &SleepPlan,
    standby: &mut H::Standby,
    background: &mut Rows<H::Recipe>,
) -> bool {
    let orientation = host.orientation();
    if host.was_reading() {
        host.portrait();
    }
    let reserved = host.reserve(standby, plan.dark_default != 0);
    host.restore(orientation);
    if host.was_reading() {
        host.reader_orientation();
    }
    if reserved {
        previous.prepare();
        if let Some(_frame) = host.message(previous, plan.invert_frame != 0) {
            host.transfer(Transfer::Fast);
        }
    }
    if plan.preserve_frame != 0 {
        previous.release_pixels_into(background);
    }
    previous.reset();
    finish_message(host);
    reserved
}

#[inline(never)]
fn show_moon<H: Host>(host: &H, previous: &mut Rows<H::Recipe>) -> bool {
    let Some(mut moon) = host.moon(previous) else {
        return false;
    };
    // A failed save changes wake handling, but the screen is already visible.
    host.transfer(Transfer::GrayBaseFast);
    if !host
        .open_frame()
        .is_some_and(|file| host.panel().save(&mut moon, file))
    {
        host.remove_frame();
    }
    true
}

#[inline(never)]
fn quick<H: Host>(host: &H, previous: &mut Rows<H::Recipe>) {
    let shown = previous.prepare() && show_moon(host, previous);
    previous.reset();
    if shown {
        return;
    }
    if host.frame_exists() {
        host.remove_frame();
    }
    host.normalize();
    show_default(host, true);
}

fn buffered(host: &impl Host, plan: &SleepPlan) {
    if plan.normalize_polarity != 0 {
        host.normalize();
    }
    if plan.invert_frame != 0 {
        host.invert_frame();
    }
    if plan.route == SleepRoute::Quick as u8 {
        if host.buffered_moon() {
            host.transfer(if host.panel().x3 {
                Transfer::GrayBaseFast
            } else {
                Transfer::Fast
            });
        }
        return;
    }
    if host.was_reading() {
        host.reader_orientation();
    }
    host.buffered_popup(plan.preserve_frame != 0);
    finish_message(host);
    if plan.release_fonts != 0 {
        host.release_fonts();
    }
    if paint_needs_default(host, plan, None, None) && host.buffered_default() {
        if plan.dark_default != 0 {
            host.invert_frame();
        }
        host.transfer(host.panel().clean());
    }
}

fn finish_message(host: &impl Host) {
    if host.was_reading() {
        host.portrait();
    }
    host.refresh_vcom_if_usb();
}

pub fn blank(host: &impl Host) -> bool {
    let Some(_frame) = host.blank() else {
        return false;
    };
    host.transfer(if host.banded() {
        Transfer::Half
    } else {
        host.panel().clean()
    });
    true
}

// Returns true when the caller must present the plain sleep screen.
// A failed explicit blank falls back only on the band path.
#[inline(never)]
fn paint_needs_default<H: Host>(
    host: &H,
    plan: &SleepPlan,
    mut background: Option<&mut Rows<H::Recipe>>,
    standby: Option<&mut H::Standby>,
) -> bool {
    let mut route = plan.route;
    if route == SleepRoute::Cover as u8 {
        match host.cover(plan.overlay_cover != 0, background.as_deref_mut()) {
            Cover::Shown => return false,
            Cover::Default => return true,
            Cover::Unavailable => route = plan.fallback,
        }
    }
    if route == SleepRoute::Blank as u8 {
        return !blank(host) && background.is_some();
    }
    if route == SleepRoute::Custom as u8 && host.custom() {
        return false;
    }
    if route == SleepRoute::Overlay as u8
        && host.overlay(background, plan.invert_frame != 0, standby)
    {
        return false;
    }
    if plan.preserve_frame == 0 {
        blank(host);
    }
    true
}
