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

/// The displayed source stays installed through the save and cleanup.
/// Save streams the same logical bands and closes the file on every path.
pub trait Moon {
    fn save(&mut self) -> bool;
}

pub trait Host {
    type Moon<'a>: Moon
    where
        Self: 'a;
    type Recipe: Recipe;
    /// A single retained reference, released by Drop under the render guard.
    type ReaderPage;
    type Guard;
    type Orientation;
    /// Owns the reserved screen until the last transfer, including partial reservations.
    type Standby: Default;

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
    fn show_reserved(&self, standby: &mut Self::Standby);
    fn message(&self, rows: &mut Rows<Self::Recipe>, invert: bool);
    fn buffered_popup(&self, preserve: bool);
    fn release_fonts(&self);

    fn moon<'a>(&'a self, rows: &'a mut Rows<Self::Recipe>) -> Option<Self::Moon<'a>>;
    fn frame_exists(&self) -> bool;
    fn remove_frame(&self);
    fn buffered_moon(&self);
    fn blank(&self) -> bool;
    fn buffered_default(&self, dark: bool);
    fn custom(&self) -> bool;
    /// An admitted cover owns its overlay attempt, including plain-cover retry.
    fn cover(&self, overlay: bool, background: Option<&mut Rows<Self::Recipe>>) -> Cover;
    fn overlay(&self, background: Option<&mut Rows<Self::Recipe>>, invert: bool) -> bool;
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
    let orientation = host.orientation();
    if host.was_reading() {
        host.portrait();
    }
    let reserved = host.reserve(&mut standby, plan.dark_default != 0);
    host.restore(orientation);
    if host.was_reading() {
        host.reader_orientation();
    }
    if reserved {
        previous.prepare();
        host.message(previous, plan.invert_frame != 0);
    }
    if plan.preserve_frame != 0 {
        previous.release_pixels_into(&mut background);
    }
    previous.reset();
    finish_message(host);
    let fallback = paint_needs_default(host, &plan, Some(&mut background));
    // Overlay transfer can still rebuild the reader's status with SD glyphs.
    if plan.release_fonts != 0 {
        host.release_fonts();
    }
    if reserved && fallback {
        host.show_reserved(&mut standby);
    }
}

fn show_moon<H: Host>(host: &H, previous: &mut Rows<H::Recipe>) -> bool {
    let Some(mut moon) = host.moon(previous) else {
        return false;
    };
    // A failed save changes wake handling, but the screen is already visible.
    if !moon.save() {
        host.remove_frame();
    }
    true
}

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
    let mut standby = H::Standby::default();
    if host.reserve(&mut standby, true) {
        host.show_reserved(&mut standby);
    }
}

fn buffered(host: &impl Host, plan: &SleepPlan) {
    if plan.normalize_polarity != 0 {
        host.normalize();
    }
    if plan.invert_frame != 0 {
        host.invert_frame();
    }
    if plan.route == SleepRoute::Quick as u8 {
        return host.buffered_moon();
    }
    if host.was_reading() {
        host.reader_orientation();
    }
    host.buffered_popup(plan.preserve_frame != 0);
    finish_message(host);
    if plan.release_fonts != 0 {
        host.release_fonts();
    }
    if paint_needs_default(host, plan, None) {
        host.buffered_default(plan.dark_default != 0);
    }
}

fn finish_message(host: &impl Host) {
    if host.was_reading() {
        host.portrait();
    }
    host.refresh_vcom_if_usb();
}

// Returns true when the caller must present the plain sleep screen.
// A failed explicit blank falls back only on the band path.
fn paint_needs_default<H: Host>(
    host: &H,
    plan: &SleepPlan,
    mut background: Option<&mut Rows<H::Recipe>>,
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
        return !host.blank() && background.is_some();
    }
    if route == SleepRoute::Custom as u8 && host.custom() {
        return false;
    }
    if route == SleepRoute::Overlay as u8 && host.overlay(background, plan.invert_frame != 0) {
        return false;
    }
    if plan.preserve_frame == 0 {
        host.blank();
    }
    true
}
