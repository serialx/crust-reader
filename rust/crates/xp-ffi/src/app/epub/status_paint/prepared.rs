//! Footer operands that can be replayed after the hardware sample without font or storage access.
extern crate alloc;
use super::*;
pub(crate) use crate::app::status_glyphs::Alphabet;
use alloc::{boxed::Box, vec::Vec};

impl Alphabet {
    pub(crate) unsafe fn prepare(target: &Target, id: i32) -> Option<Box<Self>> {
        Self::from_fonts(target.fonts, id)
    }
}

// Cropped, byte-aligned ink from the fallible native text run, at its final logical position.
struct Ink {
    start: usize,
    width: usize,
    bytes: Vec<u8>,
}
impl Ink {
    #[optimize(speed)]
    unsafe fn take(target: &GlyphTarget) -> Option<Self> {
        let stride = target.stride as usize;
        let bits = slice::from_raw_parts(target.buffer, target.buffer_len as usize);
        let mut left = stride;
        let (mut right, mut top, mut end) = (0, bits.len(), 0);
        for (i, &b) in bits.iter().enumerate() {
            if b != 255 {
                left = left.min(i % stride);
                right = right.max(i % stride + 1);
                top = top.min(i / stride);
                end = i / stride + 1;
            }
        }
        let mut bytes = Vec::new();
        let width = right.saturating_sub(left);
        if width != 0 {
            bytes.try_reserve_exact(width * (end - top)).ok()?;
            for row in top..end {
                bytes.extend_from_slice(&bits[row * stride + left..row * stride + right]);
            }
        }
        Some(Self {
            start: if width != 0 { top * stride + left } else { 0 },
            width,
            bytes,
        })
    }
    #[optimize(speed)]
    unsafe fn paint(&self, target: &GlyphTarget) {
        if self.width == 0 {
            return;
        }
        for (y, row) in self.bytes.chunks_exact(self.width).enumerate() {
            let dst = target.buffer.add(self.start + y * target.stride as usize);
            for (x, &byte) in row.iter().enumerate() {
                *dst.add(x) &= byte;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TitleSpace {
    Centered(i32),
    Truncated(i32, i32),
}
fn space(layout: &Layout, facts: &Facts, title_width: i32) -> TitleSpace {
    let (margin, available) = layout.title_space(facts, title_width);
    if title_width <= available {
        TitleSpace::Centered(margin + (available - title_width) / 2)
    } else {
        TitleSpace::Truncated(margin, available)
    }
}

fn unique(widths: &mut Vec<i32>, width: i32) -> Option<()> {
    if !widths.contains(&width) {
        widths.try_reserve(1).ok()?;
        widths.push(width);
    }
    Some(())
}

// These steps end before a title is painted. Their locals must not lie under that paint.
#[inline(never)]
fn percent_widths(alphabet: &Alphabet, widths: &mut Vec<i32>) -> Option<()> {
    for n in 0..=100 {
        let s = status::progress_text(0, 0, n as f32, false, true);
        unique(widths, alphabet.width(s.as_z()))?;
    }
    Some(())
}

#[inline(never)]
fn time_widths(alphabet: &Alphabet, twelve: bool, widths: &mut Vec<i32>) -> Option<()> {
    use crate::hal::clock::xp_hal_clock_format;

    for hour in 0..24 {
        for minute in 0..60 {
            let mut s = [0; 9];
            // SAFETY: the formatter writes at most nine bytes including NUL
            // and does not retain the pointer to this local array.
            unsafe { xp_hal_clock_format(s.as_mut_ptr(), s.len(), twelve, hour, minute) };
            unique(widths, alphabet.width(&s))?;
        }
    }
    Some(())
}

unsafe fn clear(target: &GlyphTarget) {
    target.buffer.write_bytes(255, target.buffer_len as usize);
}

#[inline(never)]
fn measure_title(run: &Run, font: i32, text: &[u8]) -> Option<i32> {
    // The native measure consumes NUL-terminated text.
    let mut whole: SmallZ = SmallZ::new();
    whole.try_reserve(text.len()).ok()?;
    whole.write_joined(&[text]).ok()?;
    Some(run.width(font, whole.as_z()))
}

fn title_layouts(
    f: &Facts,
    initial: &Layout,
    alphabet: Option<&Alphabet>,
    battery: Option<&Alphabet>,
    width: i32,
    bookmark: bool,
    mut record: impl FnMut(&Layout, TitleSpace, usize) -> Option<()>,
) -> Option<()> {
    let battery = battery.or(alphabet);
    let percent = f.show_battery != 0 && f.show_battery_percent != 0;
    let clock = f.clock_available != 0 && f.clock_mode != 0;
    // Short titles have exactly the same centered pixels for every possible sample.
    let mut layout = *initial;
    if f.show_battery != 0 {
        let bw = if percent { battery?.max_width(4) } else { 0 };
        layout.battery(f.battery_width, bw, percent);
    }
    if clock {
        layout.clock(
            alphabet?.max_width(if f.clock_12h != 0 { 8 } else { 5 }),
            f.clock_mode,
        );
    }
    if bookmark {
        layout.bookmark();
    }
    let screen = f.screen_width - 2 * f.horizontal_margin - f.margin_left - f.margin_right;
    if width <= screen - 2 * (layout.left_width.max(layout.right_width) + 30) {
        return record(&layout, space(&layout, f, width), 0);
    }

    let mut battery_widths = Vec::new();
    let mut clock_widths = Vec::new();
    if percent {
        percent_widths(battery?, &mut battery_widths)?;
    } else {
        unique(&mut battery_widths, 0)?;
    }
    unique(&mut clock_widths, -1)?; // Includes a first RTC read that fails.
    if clock {
        time_widths(alphabet?, f.clock_12h != 0, &mut clock_widths)?;
    }
    let workspace =
        (battery_widths.capacity() + clock_widths.capacity()) * core::mem::size_of::<i32>() + 16;
    for bw in battery_widths {
        for &cw in &clock_widths {
            layout = *initial;
            if f.show_battery != 0 {
                layout.battery(f.battery_width, bw, percent);
            }
            if cw >= 0 {
                layout.clock(cw, f.clock_mode);
            }
            if bookmark {
                layout.bookmark();
            }
            let key = space(&layout, f, width);
            record(&layout, key, workspace)?;
        }
    }
    Some(())
}

pub(crate) struct Prepared {
    progress: Ink,
    layout: Layout,
    alphabet: Option<Box<Alphabet>>,
    battery_y: i32,
    title_width: i32,
    titles: Vec<(TitleSpace, Ink)>,
    bookmark: bool,
}

impl Prepared {
    #[inline(always)]
    pub(crate) unsafe fn new(f: &Facts, v: &XpEpubStatus, target: &mut Target) -> Option<Self> {
        let mut out = None;
        if !Self::fill(&mut out, f, v, target) {
            out = None;
        }
        out
    }

    /// Prepare the footer in the caller's empty slot. After a failure the slot has no use.
    #[inline(never)]
    pub(crate) unsafe fn fill(
        out: &mut Option<Self>,
        f: &Facts,
        v: &XpEpubStatus,
        target: &mut Target,
    ) -> bool {
        let run = Run::new(target, true);
        Self::without_titles(out, &run, f, v).is_some()
            && out
                .as_mut()
                .is_some_and(|status| status.add_titles(&run, f, v).is_some())
    }

    #[inline(never)]
    unsafe fn without_titles(
        out: &mut Option<Self>,
        run: &Run,
        f: &Facts,
        v: &XpEpubStatus,
    ) -> Option<()> {
        let mut layout = Layout::new(f);
        clear(&run.target.glyphs);
        progress(run, f, v, &mut layout);
        let progress = Ink::take(&run.target.glyphs)?;
        let percent = f.show_battery != 0 && f.show_battery_percent != 0;
        let clock = f.clock_available != 0 && f.clock_mode != 0;
        let alphabet = if percent || clock {
            Some(Alphabet::prepare(run.target, f.font)?)
        } else {
            None
        };
        *out = Some(Self {
            progress,
            layout,
            alphabet,
            battery_y: if f.show_battery != 0 {
                run.battery_y(f.font, layout.text_y, f.battery_height)
            } else {
                0
            },
            title_width: 0,
            titles: Vec::new(),
            bookmark: f.text_lane() && v.bookmarked != 0,
        });
        Some(())
    }

    #[inline(never)]
    unsafe fn add_titles(&mut self, run: &Run, f: &Facts, v: &XpEpubStatus) -> Option<()> {
        let text = v.title.bytes().unwrap_or_default();
        let len = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        if len == 0 {
            return Some(());
        }
        self.title_width = measure_title(run, f.font, &text[..len])?;
        let titles = &mut self.titles;
        title_layouts(
            f,
            &self.layout,
            self.alphabet.as_deref(),
            None,
            self.title_width,
            self.bookmark,
            |layout, key, _| {
                if titles.iter().any(|(k, _)| *k == key) {
                    return Some(());
                }
                clear(&run.target.glyphs);
                if !title(run, f, layout, v.title, v.y_offset) {
                    return None;
                }
                titles.try_reserve(1).ok()?;
                titles.push((key, Ink::take(&run.target.glyphs)?));
                Some(())
            },
        )
    }

    pub(crate) fn has_title_ink(&self) -> bool {
        self.titles.iter().any(|(_, ink)| !ink.bytes.is_empty())
    }

    pub(crate) unsafe fn paint(&self, f: &Facts, target: &GlyphTarget) {
        self.paint_with_layout_percent(f, target, f.battery_percent);
    }

    unsafe fn paint_with_layout_percent(
        &self,
        f: &Facts,
        target: &GlyphTarget,
        layout_percent: u16,
    ) {
        self.progress.paint(target);
        let mut layout = self.layout;
        shapes(target, |s| {
            if f.show_battery != 0 {
                let width = if f.show_battery_percent != 0 {
                    let percent =
                        status::progress_text(0, 0, f32::from(f.battery_percent), false, true);
                    let alphabet = self.alphabet.as_ref().unwrap();
                    alphabet.draw(
                        s,
                        layout.left + f.battery_width + 4,
                        layout.text_y,
                        percent.as_z(),
                    );
                    if layout_percent == f.battery_percent {
                        alphabet.width(percent.as_z())
                    } else {
                        let measured =
                            status::progress_text(0, 0, f32::from(layout_percent), false, true);
                        alphabet.width(measured.as_z())
                    }
                } else {
                    0
                };
                battery(s, f, layout.left, self.battery_y);
                layout.battery(f.battery_width, width, f.show_battery_percent != 0);
            }
            if f.clock_available != 0 && f.clock_mode != 0 && f.clock_valid != 0 {
                let alphabet = self.alphabet.as_ref().unwrap();
                let x = layout.clock(alphabet.width(&f.clock), f.clock_mode);
                alphabet.draw(s, x, layout.text_y, &f.clock);
            }
            if self.bookmark {
                let x = layout.bookmark();
                // The prepared bookmark uses the same live status snapshot.
                bookmark(s, &*f.bookmark.cast::<[u8; 28]>(), x, layout.text_y);
            }
        });
        if !self.titles.is_empty() {
            let key = space(&layout, f, self.title_width);
            self.titles
                .iter()
                .find(|(k, _)| *k == key)
                .expect("preflight covers all sensor widths")
                .1
                .paint(target);
        }
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_committed_status(
    f: *mut Facts,
    v: *const XpEpubStatus,
    sample: unsafe extern "C" fn(*mut Facts),
    background: u8,
) -> bool {
    let mut target = MaybeUninit::uninit();
    xp_native_render_target(target.as_mut_ptr());
    let mut target = target.assume_init();
    let Some(status) = Prepared::new(&*f, &*v, &mut target) else {
        return false;
    };
    sample(f);
    target
        .glyphs
        .buffer
        .write_bytes(background, target.glyphs.buffer_len as usize);
    status.paint(&*f, &target.glyphs);
    true
}

mod preview;
pub(crate) mod recorded;
