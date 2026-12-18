use super::abi;

// Share the word and ellipsis walkers between resource layout and the live glyph run.
pub(super) enum Measure<'a> {
    Resources(&'a abi::Resources),
    #[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
    Run(&'a crate::text_run::Run<'a>),
}

pub(super) struct Fit<'a> {
    pub services: Measure<'a>,
    pub font: i32,
    pub bold: bool,
    pub width: i32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Wrap {
    Title,
    // FreeInkUICore.h layoutText bounds each range and narrows measured widths.
    Box,
}

pub(super) const MAX_LINE_BYTES: usize = 220;

impl Fit<'_> {
    pub(super) fn measure(&self, bytes: &[u8]) -> i32 {
        let style = self.bold.into();
        match self.services {
            Measure::Resources(services) => unsafe {
                services.text_width(abi::Text::from_bytes(bytes), self.font, style)
            },
            #[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
            Measure::Run(run) => run.width_styled(self.font, bytes, style),
        }
    }

    // Match SDK layoutText: preserve blank lines, skip leading spaces, and
    // consume at most one hard break after the fitted range.
    pub(super) fn box_line<'a>(&self, source: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let source = skip_spaces(source);
        let (line, rest) = match source.first()? {
            b'\n' => (&source[..0], source),
            _ => self.next_line(source, Wrap::Box),
        };
        let rest = skip_spaces(rest);
        Some((line, skip_spaces(rest.strip_prefix(b"\n").unwrap_or(rest))))
    }

    fn fits(&self, bytes: &[u8], wrap: Wrap) -> bool {
        match wrap {
            Wrap::Title => self.measure(bytes) <= self.width,
            Wrap::Box => {
                bytes.len() <= MAX_LINE_BYTES && i32::from(self.measure(bytes) as i16) <= self.width
            }
        }
    }

    // Until overflow, the accepted words and intervening spaces are one source span.
    pub(super) fn next_line<'a>(&self, mut source: &'a [u8], wrap: Wrap) -> (&'a [u8], &'a [u8]) {
        let mut accepted = 0;
        let mut start = 0;
        while start < source.len() {
            let tail = &source[start..];
            let end = start
                + tail
                    .iter()
                    .position(|&b| b == b' ' || (wrap == Wrap::Box && b == b'\n'))
                    .unwrap_or(tail.len());
            if self.fits(&source[..end], wrap) {
                accepted = end;
                start = end + 1;
                if wrap == Wrap::Box {
                    while source.get(start) == Some(&b' ') {
                        start += 1;
                    }
                    if source.get(end) != Some(&b' ')
                        || matches!(source.get(start), None | Some(b'\n'))
                    {
                        return source.split_at(accepted);
                    }
                } else if accepted == 0 {
                    source = &source[1..];
                    start = 0;
                }
                continue;
            }
            // Title wrapping requeues only the word when the final separator was consumed.
            let rest = if wrap == Wrap::Title && end + 1 == source.len() {
                &source[start..end]
            } else {
                tail
            };
            if accepted != 0 {
                return (&source[..accepted], rest);
            }
            // Even a glyph wider than the line consumes one UTF-8 code point.
            let fit =
                xp_core::utf8::fitting_prefix(&source[..end], false, |span| self.fits(span, wrap));
            let next = if wrap == Wrap::Title && fit == end {
                source.get(end + 1..).unwrap_or_default()
            } else {
                &rest[fit..]
            };
            return (&source[..fit], next);
        }
        (&source[..accepted], &[])
    }
}

pub(super) fn skip_spaces(mut bytes: &[u8]) -> &[u8] {
    while let Some(rest) = bytes.strip_prefix(b" ") {
        bytes = rest;
    }
    bytes
}

impl abi::Resources {
    /// The text span and font owner must remain live throughout measurement.
    #[inline(never)]
    pub unsafe fn wrapped_height(
        &self,
        text: abi::Text,
        font: i32,
        width: i16,
        style: u8,
        lines: u8,
    ) -> i16 {
        if width <= 0 {
            return 0;
        }
        let fit = Fit {
            services: Measure::Resources(self),
            font,
            bold: style & 1 != 0,
            width: width.into(),
        };
        let bytes = unsafe { text.bytes() }.unwrap_or_default();
        let mut rest = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let mut count = 0;
        // Ellipsizing the last range cannot change its height. No line copies are needed.
        while count < lines.clamp(1, 16) {
            let Some((_, next)) = fit.box_line(rest) else {
                break;
            };
            rest = next;
            count += 1;
        }
        (i32::from(count) * unsafe { self.line_height(font) }) as i16
    }
}

// The renderer searches by code point and requires a strict fit with the ellipsis.
// The caller supplies the full UTF-8 label plus room for an ellipsis and a terminator.
#[inline(never)]
pub(super) fn fit_label(
    source: &[u8],
    out: &mut [u8],
    width: i32,
    measure: impl Fn(&[u8]) -> i32,
) -> usize {
    if measure(source) <= width {
        out[..source.len()].copy_from_slice(source);
        out[source.len()] = 0;
        return source.len();
    }
    let mut lo = 0;
    let mut hi = source.iter().filter(|b| **b & 0xc0 != 0x80).count();
    let mut kept = 0;
    fn write<'a>(out: &'a mut [u8], source: &[u8], n: usize) -> &'a [u8] {
        out[..n].copy_from_slice(&source[..n]);
        out[n..n + 3].copy_from_slice("…".as_bytes());
        out[n + 3] = 0;
        &out[..n + 3]
    }
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let mut n = 0;
        for _ in 0..mid {
            n += 1;
            while n < source.len() && source[n] & 0xc0 == 0x80 {
                n += 1;
            }
        }
        if measure(write(out, source, n)) < width {
            kept = n;
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    write(out, source, kept);
    kept + 3
}
