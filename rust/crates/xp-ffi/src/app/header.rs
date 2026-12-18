//! Buffered Home, Wi-Fi and reader headers. Band presentations intercept the resource
//! before painting and keep their own HeaderSample for both uploads and replay.
use super::abi;
use crate::{
    font_registry::Owner,
    hal::{clock, power},
    page_render::direct::xp_native_render_target,
    text_run::Run,
};
use core::{ffi::c_void, mem::MaybeUninit, ptr, slice};
use xp_core::glyph::Surface;
use xp_ui::{
    network::wifi_resources::{text, SmallZ},
    scene::{Command, Rect},
};

#[repr(C)]
#[derive(Default)]
struct Facts {
    title_font: i32,
    label_font: i32,
    left: i16,
    right: i16,
    corner: i16,
    offset: i16,
    top: i16,
    height: i16,
    content_strip: i16,
    padding: i16,
    align: u8,
    underline: u8,
    show_percent: bool,
    twelve: bool,
    back: *const u8,
}
#[repr(C)]
struct Services {
    facts: unsafe extern "C" fn(*mut c_void, *mut Facts, *mut Rect),
    battery: unsafe extern "C" fn(*mut power::BatteryServices, *mut bool) -> *mut power::Battery,
    charging: unsafe extern "C" fn() -> bool,
    clock: unsafe extern "C" fn(*mut clock::Services) -> *mut clock::Clock,
    local: unsafe extern "C" fn(i64, *mut u8, *mut u8),
    hit: unsafe extern "C" fn(Rect),
}
#[cfg(not(feature = "app-test"))]
extern "C" {
    static XP_HEADER_SERVICES: Services;
}

// None distinguishes the untitled Home band from a titled band with an empty string.
#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn home(rect: Rect, title: Option<abi::Text>) {
    compose(&XP_HEADER_SERVICES, rect, title, None, false, false);
}

#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn reader(rect: Rect, title: abi::Text, list: bool) {
    compose(&XP_HEADER_SERVICES, rect, Some(title), None, true, list);
}

#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn wifi(rect: Rect, title: abi::Text, count: abi::Text) {
    compose(
        &XP_HEADER_SERVICES,
        rect,
        Some(title),
        Some(count),
        true,
        false,
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_app_test_header(
    s: &Services,
    rect: Rect,
    title: abi::Text,
    count: abi::Text,
    back: bool,
    list: bool,
) {
    compose(
        s,
        rect,
        (!title.data.is_null()).then_some(title),
        (!count.data.is_null()).then_some(count),
        back,
        list,
    );
}

unsafe fn time(s: &Services, twelve: bool, out: &mut [u8; 10]) {
    let mut rtc = MaybeUninit::uninit();
    let state = (s.clock)(rtc.as_mut_ptr());
    let mut utc = 0;
    if !state.is_null() && clock::xp_hal_clock_read(state, rtc.as_ptr(), &mut utc) {
        let (mut h, mut m) = (0, 0);
        (s.local)(utc, &mut h, &mut m);
        clock::xp_hal_clock_format(out.as_mut_ptr(), out.len(), twelve, h, m);
    }
}

unsafe fn capital(run: &Run<'_>, font: i32) -> i16 {
    let Some(face) = Owner::data(run.target.fonts, font, 0).as_ref() else {
        return 0;
    };
    let cell = i32::from(face.advance_y);
    if cell == 0 {
        return 0;
    }
    let raw = crate::font::xp_font_lookup(face, b'H'.into());
    if raw.is_null() {
        return 0;
    }
    let g = face.decode(raw);
    let drop = 2 * (face.ascender - i32::from(g.top)) + i32::from(g.height) - cell;
    ((drop * cell + cell) / (2 * cell)) as i16
}

// FreeInkUI uses the whole line box for non-ASCII labels.
unsafe fn ink(run: &Run<'_>, font: i32, bold: u8, value: &[u8]) -> (i16, i16) {
    let h = run.height(font) as i16;
    let Some(face) = Owner::data(run.target.fonts, font, bold).as_ref() else {
        return (0, h);
    };
    let Some(regular) = Owner::data(run.target.fonts, font, 0).as_ref() else {
        return (0, h);
    };
    let (mut top, mut bottom) = (h, 0);
    for &b in value {
        if !b.is_ascii() {
            return (0, h);
        }
        let raw = crate::font::xp_font_lookup(face, b.into());
        if raw.is_null() {
            continue;
        }
        let glyph = face.decode(raw);
        if glyph.height > 0 {
            let y = regular.ascender as i16 - glyph.top;
            top = top.min(y);
            bottom = bottom.max(y + i16::from(glyph.height));
        }
    }
    if top < bottom {
        (top, bottom - top)
    } else {
        (0, h)
    }
}

// The catalog bound is checked for every language. Keep this scratch off
// the Home and reader paths, whose titles can be arbitrarily long.
#[inline(never)]
unsafe fn wifi_title(run: &Run<'_>, f: &Facts, r: Rect, value: &[u8]) {
    let mut line = [0; 80];
    if r.w <= 0 || value.len() + 4 > line.len() {
        return;
    }
    let n = super::text_fit::fit_label(value, &mut line, r.w.into(), |v| {
        run.width_styled(f.title_font, v, 1)
    });
    draw_title(run, f, r, &line[..n]);
}

unsafe fn title(run: &Run<'_>, f: &Facts, r: Rect, value: &[u8]) {
    if r.w <= 0 || r.h <= 0 || value.is_empty() {
        return;
    }
    let width = |v: &[u8]| run.width_styled(f.title_font, v, 1);
    let mut fitted: SmallZ = SmallZ::new();
    let value = if width(value) > r.w.into() {
        if fitted.try_reserve(value.len() + 3).is_err()
            || text::truncate(&mut fitted, value, r.w.into(), |z| width(&z[..z.len() - 1])).is_err()
        {
            return;
        }
        fitted.as_bytes()
    } else {
        value
    };
    draw_title(run, f, r, value);
}

unsafe fn draw_title(run: &Run<'_>, f: &Facts, r: Rect, value: &[u8]) {
    let mut x = i32::from(r.x);
    let mut y = i32::from(r.y) + ((i32::from(r.h) - run.height(f.title_font)) / 2).max(0);
    if f.align != 0 {
        let slack = (i32::from(r.w) - run.width_styled(f.title_font, value, 1)).max(0);
        x += if f.align == 1 { slack / 2 } else { slack };
        if f.align == 1 && value.len() == 1 && value[0].is_ascii_digit() {
            let cmd = Command {
                font: f.title_font,
                style: 1,
                rect: r,
                ..Command::default()
            };
            if let Some(origin) = super::text_paint::digit(run.target.fonts, &cmd, value[0]) {
                (x, y) = origin
            }
        }
    }
    run.draw_styled(f.title_font, x, y, value, 1, true);
}

fn battery(surface: &mut Surface<'_>, x: i32, y: i32, percent: u16, charging: bool) {
    surface.fill(x, y, 16, 1, true);
    surface.fill(x, y + 11, 16, 1, true);
    surface.fill(x, y + 1, 1, 10, true);
    surface.fill(x + 15, y + 1, 1, 10, true);
    surface.fill(x + 16, y + 3, 2, 6, true);
    let w = i32::from(percent.min(100)) * 12 / 100;
    surface.fill(x + 2, y + 2, if charging { w.max(10) } else { w }, 8, true);
    if charging {
        // The SDK centers this 5x8 white bolt in the 12x8 cavity.
        for (row, bits) in [0x18, 0x30, 0x60, 0xf8, 0x30, 0x60, 0xc0, 0x80]
            .into_iter()
            .enumerate()
        {
            for i in 0..5 {
                if bits & (128 >> i) != 0 {
                    surface.pixel(x + 5 + i, y + 2 + row as i32, false);
                }
            }
        }
    }
}

fn percent_label(buf: &mut [u8; 7], mut percent: u16) -> &[u8] {
    buf[5] = b'%';
    let mut i = 5;
    loop {
        i -= 1;
        buf[i] = b'0' + (percent % 10) as u8;
        percent /= 10;
        if percent == 0 {
            return &buf[i..6];
        }
    }
}

#[inline(never)]
unsafe fn compose(
    s: &Services,
    mut r: Rect,
    label: Option<abi::Text>,
    count: Option<abi::Text>,
    back: bool,
    list: bool,
) {
    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr(), ptr::null_mut()) != 0;
    let target = target.assume_init_mut();
    if cache {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts)
    }
    let run = Run::new(target, cache);
    let mut f = Facts::default();
    (s.facts)(
        target.native,
        &mut f,
        if list { &mut r } else { ptr::null_mut() },
    );
    let mut services = MaybeUninit::uninit();
    let mut gauge = false;
    let filter = (s.battery)(services.as_mut_ptr(), &mut gauge);
    let percent = power::xp_hal_power_battery(filter, services.as_ptr(), gauge);
    let charging = (s.charging)();
    let drop = capital(&run, f.title_font);
    let mut clock = [0; 10];
    time(s, f.twelve, &mut clock);
    let clock = clock.split(|b| *b == 0).next().unwrap();
    let mut buf = [0; 7];
    let level = if f.show_percent {
        percent_label(&mut buf, percent)
    } else {
        &[]
    };
    // BaseTheme::headerBand bleeds the background through both bezel insets.
    // The SDK reserves the battery only when the title shares its 20px strip.
    let shift = 10 - f.top;
    let y = r.y + f.offset + shift;
    let h = r.y + r.h - y;
    let left = r.x + f.left;
    let right = r.x + r.w - f.right;
    let edge = 22 + (f.corner - f.left.min(f.right)).max(0);
    let button = back && label.is_some() && !f.back.is_null();
    let hit = if button {
        Rect {
            x: left + 4,
            y: y + f.content_strip + (f.height - f.content_strip - 48) / 2 + drop - shift,
            w: 48,
            h: 48,
        }
    } else {
        Rect::default()
    };
    (s.hit)(hit);
    let g = &target.glyphs;
    if g.buffer.is_null() || !g.valid() {
        return;
    }
    // End each exclusive pixel loan before a text run borrows the same target.
    let surface = || {
        Surface::from_validated(
            g,
            slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize),
        )
    };
    {
        let mut pixels = surface();
        pixels.fill(r.x.into(), y.into(), r.w.into(), h.into(), false);
        if label.is_some() && f.underline != 0 {
            let rule = i32::from(f.underline);
            pixels.fill(r.x.into(), i32::from(y + h) - rule, r.w.into(), rule, true);
        }
        if button {
            for row in 0..32 {
                for col in 0..32 {
                    if *f.back.add((row * 4 + col / 8) as usize) & (128 >> (col % 8)) == 0 {
                        pixels.pixel(i32::from(hit.x) + 8 + col, i32::from(hit.y) + 8 + row, true);
                    }
                }
            }
        }
    }
    let width = run.width(f.label_font, level) as i16;
    let battery_width = 18 + if f.show_percent { 4 + width } else { 0 };
    let clock_width = run.width(f.label_font, clock);
    let (clock_top, clock_height) = ink(&run, f.label_font, 0, clock);
    let clock_y = y + (20 - clock_height) / 2;
    if let Some(label) = label {
        let value = label
            .bytes()
            .unwrap_or_default()
            .split(|b| *b == 0)
            .next()
            .unwrap();
        let short = r.h < f.height;
        let line = run.height(f.title_font) as i16;
        let mut offset = if short {
            0
        } else {
            f.content_strip / 2 + (f.offset - shift) / 2
        };
        let compact = short && f.align == 0;
        if compact && !clock.is_empty() {
            let (top, height) = ink(&run, f.title_font, 1, value);
            let desired = (clock_y + clock_height + 12).min(y + h - height - 6);
            offset = (desired - y - (h - line) / 2 - top).max(0);
        }
        let pad = if compact { edge } else { f.padding };
        let x = left
            + if button && f.align != 1 {
                pad.max(50)
            } else {
                pad
            };
        let reserve = if (h - line) / 2 + offset < 20 {
            battery_width + 8
        } else {
            0
        };
        let mut bounds = Rect {
            x,
            y: y + offset,
            w: right - pad - x - reserve,
            h,
        };
        if let Some(count) = count {
            let count = count.bytes().unwrap_or_default();
            let width = run.width(f.label_font, count) as i16;
            // FreeInkUI bottom-aligns the count with the title line and reserves
            // the gap even for an empty label. Centered titles lose both sides.
            run.draw(
                f.label_font,
                (bounds.x + bounds.w - width).into(),
                i32::from(bounds.y + (h - line) / 2 + line) - run.height(f.label_font),
                count,
            );
            bounds.w -= width + 6;
            if f.align == 1 {
                bounds.x += width + 6;
                bounds.w -= width + 6;
            }
            wifi_title(&run, &f, bounds, value);
        } else {
            title(&run, &f, bounds, value);
        }
    }
    let x = right - edge;
    battery(
        &mut surface(),
        (x - 18).into(),
        (y + 4).into(),
        percent,
        charging,
    );
    if f.show_percent {
        let (top, height) = ink(&run, f.label_font, 0, level);
        run.draw(
            f.label_font,
            (x - battery_width).into(),
            (y + 4 + (12 - height) / 2 - top).into(),
            level,
        );
    }
    if clock_width > 0 {
        run.draw(
            f.label_font,
            (left + edge).into(),
            (clock_y - clock_top).into(),
            clock,
        )
    }
}
