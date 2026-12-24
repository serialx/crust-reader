use super::{abi, NativeHost};
use crate::app::text_fit::{fit_label, skip_spaces, Fit, Measure, Wrap};
use core::ffi::{c_char, CStr};
use xp_ui::{
    network::{
        wifi_owner::Host,
        wifi_physical::{DrawKind, PaintData},
    },
    scene::{Command, Rect},
};

const ELLIPSIS: &[u8] = "…".as_bytes();

unsafe fn label_text(p: *const c_char) -> abi::Text {
    abi::Text::from_terminated(CStr::from_ptr(p).to_bytes_with_nul())
}

#[inline(always)]
pub(super) unsafe fn label(host: &NativeHost, c: &Command, clip: Rect, data: &PaintData) {
    match data.kind {
        DrawKind::Header | DrawKind::Subheader | DrawKind::Footer | DrawKind::Help => {
            chrome(host, c, clip, data)
        }
        _ => text(host.app.resources, c, clip, data),
    }
}

// Keep chrome's theme facts and footer labels off the glyph raster stack.
#[inline(never)]
unsafe fn chrome(host: &NativeHost, c: &Command, clip: Rect, data: &PaintData) {
    let services = host.app.resources;
    match data.kind {
        #[cfg(any(test, feature = "app-test"))]
        DrawKind::Header | DrawKind::Subheader => (services.header_draw)(
            c.rect,
            label_text(data.labels[0]),
            label_text(data.labels[1]),
            if matches!(data.kind, DrawKind::Header) {
                1
            } else {
                2
            },
        ),
        // SimpleBands::freeze intercepts the main header on band-only boards.
        #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
        DrawKind::Header => crate::app::header::with_right_label(
            c.rect,
            label_text(data.labels[0]),
            label_text(data.labels[1]),
        ),
        #[cfg(not(any(test, feature = "app-test")))]
        DrawKind::Subheader => subheader(
            services,
            &host.screen_facts(),
            c.rect,
            clip,
            CStr::from_ptr(data.labels[0]),
        ),
        DrawKind::Footer => {
            // All footer variants borrow static catalog strings or the empty literal.
            let labels = data
                .labels
                .map(|p| abi::TerminatedText::from_cstr(CStr::from_ptr(p)));
            services.draw_footer(&labels);
        }
        DrawKind::Help => {
            let base = host.screen_facts().base;
            let mut help = *c;
            help.font = base.help_font;
            help.rect.x = 0;
            help.rect.w = base.list.screen.w;
            let width = c.rect.w - 2 * base.side_padding;
            status(services, &help, clip, data, width);
        }
        _ => {}
    }
}

// The selector always supplies an empty, non-null right label. Both themes
// reserve its gap, even when there are no glyphs to draw on the right.
#[cfg(not(test))]
#[inline(never)]
unsafe fn subheader(
    services: &abi::Resources,
    layout: &xp_ui::network::wifi_view::Layout,
    r: Rect,
    clip: Rect,
    mac: &CStr,
) {
    let lyra = matches!(layout.theme, 1 | 2);
    let pad = layout.base.side_padding;
    let font = if lyra {
        layout.base.fixed_font
    } else {
        layout.legacy_body_font
    };
    let width = r.w - 2 * pad - if lyra { 8 } else { 10 };
    if width > 0 {
        let fit = Fit {
            services: Measure::Resources(services),
            font,
            bold: false,
            width: width.into(),
        };
        let mut line = [0; 64 + 3];
        let bytes = mac.to_bytes();
        if bytes.len() < 64 {
            let n = fit_label(bytes, &mut line, fit.width, |v| fit.measure(v));
            let c = Command {
                font,
                rect: Rect {
                    x: r.x + pad,
                    y: r.y + if lyra { 6 } else { 0 },
                    ..Rect::default()
                },
                ..Command::default()
            };
            services.draw_text(&c, clip, abi::Text::from_terminated(&line[..=n]));
        }
    }
    if lyra {
        crate::app::scene::shape(&underline(r));
    }
}

// Saved Wi-Fi rebuilds LyraTheme::drawSubHeader. Its operation signature
// includes the line opcode and inclusive deltas, even for a single row.
pub(in crate::app) fn underline(r: Rect) -> Command {
    Command {
        kind: xp_ui::scene::Kind::Line as u8,
        rect: Rect {
            x: r.x,
            y: r.y + r.h - 1,
            w: r.w - 1,
            h: 0,
        },
        width: 1,
        corners: 15,
        ..Command::default()
    }
}

#[test]
fn lyra_underline_matches_the_saved_draw_line_record() {
    let c = underline(Rect {
        x: 3,
        y: 90,
        w: 472,
        h: 34,
    });
    assert_eq!(c.kind, xp_ui::scene::Kind::Line as u8);
    assert_eq!((c.rect.x, c.rect.y, c.rect.w, c.rect.h), (3, 123, 471, 0));
    assert_eq!((c.paint, c.width, c.radius, c.corners), (0, 1, 0, 15));
}

#[cfg(all(not(test), feature = "app-test"))]
#[no_mangle]
unsafe extern "C" fn xp_app_test_wifi_subheader(
    services: &abi::Resources,
    layout: &xp_ui::network::wifi_view::Layout,
    r: Rect,
    mac: *const c_char,
) {
    subheader(services, layout, r, r, CStr::from_ptr(mac));
}

// The same commands are resolved for live paint and for the saved list's synchronous stamp.
#[inline(always)]
unsafe fn text(services: &abi::Resources, c: &Command, clip: Rect, data: &PaintData) {
    match data.kind {
        DrawKind::FlowText => flow(services, c, clip, data),
        DrawKind::Centered => centered(services, c, clip, label_text(data.labels[0])),
        DrawKind::Wrapped | DrawKind::WrappedBottom => status(services, c, clip, data, c.rect.w),
        DrawKind::Text => services.draw_text(c, clip, label_text(data.labels[0])),
        _ => {}
    }
}

#[inline(never)]
unsafe fn centered(services: &abi::Resources, command: &Command, clip: Rect, line: abi::Text) {
    let mut c = *command;
    let width = services.text_width(line, c.font, c.style);
    c.rect.x += ((i32::from(c.rect.w) - width) / 2) as i16;
    c.max_lines = 0;
    c.align = 0;
    services.draw_text(&c, clip, line);
}

// Layout borrows the retired header buffers. Drop the fitting scratch before painting.
#[inline(never)]
unsafe fn flow(services: &abi::Resources, c: &Command, clip: Rect, data: &PaintData) {
    let mut lines = [Rect::default(); 2];
    let count = layout(services, c, data, &mut lines);
    let mut line = *c;
    line.max_lines = 1;
    line.align = 0;
    if count > 0 {
        line.rect = lines[0];
        services.draw_text(&line, clip, label_text(data.labels[1]));
    }
    if count > 1 {
        line.rect = lines[1];
        services.draw_text(&line, clip, label_text(data.labels[2]));
    }
}

// The SDK fits words first, then removes whole code points for the last line's ellipsis.
#[inline(never)]
unsafe fn layout(
    services: &abi::Resources,
    c: &Command,
    data: &PaintData,
    lines: &mut [Rect; 2],
) -> usize {
    let r = c.rect;
    if r.w <= 0 || r.h <= 0 {
        return 0;
    }
    let fit = Fit {
        services: Measure::Resources(services),
        font: c.font,
        bold: c.style & 1 != 0,
        width: r.w.into(),
    };
    let mut rest = skip_spaces(CStr::from_ptr(data.labels[0]).to_bytes());
    let mut count = 0;
    let height = services.line_height(c.font) as i16;
    let limit = usize::from(c.max_lines.clamp(1, 2));
    while count < limit && !rest.is_empty() {
        let (line, tail) = fit.next_line(rest, Wrap::Box);
        rest = skip_spaces(tail);
        rest = skip_spaces(rest.strip_prefix(b"\n").unwrap_or(rest));
        let out = &mut *data.labels[count + 1].cast_mut().cast::<[u8; 64]>();
        if line.len() + 4 > out.len() {
            return 0;
        }
        out[..line.len()].copy_from_slice(line);
        let mut n = line.len();
        if count + 1 == limit && !rest.is_empty() {
            loop {
                out[n..n + 3].copy_from_slice(ELLIPSIS);
                if n == 0 || fit.measure(&out[..n + 3]) as i16 <= r.w {
                    break;
                }
                n -= 1;
                while n != 0 && out[n] & 0xc0 == 0x80 {
                    n -= 1;
                }
            }
            n += 3;
        }
        out[n] = 0;
        let w = fit.measure(&out[..n]) as i16;
        let slack = (r.w - w).max(0);
        let x = r.x
            + match c.align {
                1 => slack / 2,
                2 => slack,
                _ => 0,
            };
        lines[count] = Rect {
            x,
            y: 0,
            w,
            h: height,
        };
        count += 1;
    }
    let mut y = r.y + (r.h - count as i16 * height).max(0) / 2;
    for rect in &mut lines[..count] {
        rect.y = y;
        y += height;
    }
    count
}

// Status strings are static translations. Keep the two terminated fragments in one buffer.
#[inline(never)]
unsafe fn status(services: &abi::Resources, c: &Command, clip: Rect, data: &PaintData, width: i16) {
    let help = matches!(data.kind, DrawKind::Help);
    let height = services.line_height(c.font) as i16;
    if width <= 0 || height <= 0 || (!help && height > c.rect.h) {
        return;
    }
    let source = CStr::from_ptr(data.labels[0]).to_bytes();
    let fit = Fit {
        services: Measure::Resources(services),
        font: c.font,
        bold: c.style & 1 != 0,
        width: width.into(),
    };
    let mut buf = [0u8; 80];
    if source.len() + 5 > buf.len() {
        return;
    }
    let (first, last) =
        if !help && c.max_lines > 1 && c.rect.h / height >= 2 && fit.measure(source) > fit.width {
            fit.next_line(source, Wrap::Title)
        } else {
            (&[][..], source)
        };
    let (a, b) = buf.split_at_mut(first.len() + 1);
    a[..first.len()].copy_from_slice(first);
    let n = fit_label(last, b, fit.width, |v| fit.measure(v));
    let mut line = *c;
    if !help {
        let spare = c.rect.h
            - height
                * if first.is_empty() || last.is_empty() {
                    1
                } else {
                    2
                };
        line.rect.y += if matches!(data.kind, DrawKind::WrappedBottom) {
            spare
        } else {
            spare / 2
        };
    }
    if !first.is_empty() {
        centered(services, &line, clip, abi::Text::from_terminated(a));
        line.rect.y += height;
    }
    if !last.is_empty() {
        centered(services, &line, clip, abi::Text::from_terminated(&b[..=n]));
    }
}

/// Paint one terminated text of a recorded view. FlowText gets its two line buffers here.
///
/// # Safety
/// `label` ends with a NUL. The renderer records into the plan of the caller.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(super) unsafe fn recorded(
    services: &abi::Resources,
    c: &Command,
    clip: Rect,
    label: *const c_char,
    kind: DrawKind,
) {
    let empty = c"".as_ptr();
    let mut data = PaintData {
        labels: [label, empty, empty, empty],
        kind,
    };
    if matches!(kind, DrawKind::FlowText) {
        flow_recorded(services, c, clip, &mut data);
    } else {
        text(services, c, clip, &data);
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline(never)]
unsafe fn flow_recorded(services: &abi::Resources, c: &Command, clip: Rect, data: &mut PaintData) {
    let mut lines = [[0u8; 64]; 2];
    let [first, second] = &mut lines;
    data.labels[1] = first.as_mut_ptr().cast();
    data.labels[2] = second.as_mut_ptr().cast();
    flow(services, c, clip, data);
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The host lends a renderer, terminated label and two writable 64-byte line buffers for this call.
unsafe extern "C" fn xp_app_test_wifi_flow(
    services: &abi::Resources,
    c: &Command,
    clip: Rect,
    data: &PaintData,
) {
    flow(services, c, clip, data);
}
