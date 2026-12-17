extern crate alloc;

use super::{
    abi,
    resources::{Identity, Text},
};
use alloc::vec::Vec;
use core::fmt::Write;
use xp_core::i18n::ids::*;
use xp_ui::{
    home::{grid, resource::Text as TextResource, view},
    network::wifi_resources::{text, SmallZ},
    scene::Error,
};

pub struct PreparedTexts {
    wrapped: [Vec<Text>; 3],
    author: Text,
    menu: [Text; 6],
    pub keys: [u8; 6],
    pub count: usize,
    progress: [u8; 12],
    pub reading_progress: i32,
    pub body_bold: bool,
}

impl PreparedTexts {
    pub fn new(progress: i32) -> Self {
        let mut text = [0; 12];
        if progress >= 0 {
            struct Writer<'a>(&'a mut [u8], usize);
            impl Write for Writer<'_> {
                fn write_str(&mut self, value: &str) -> core::fmt::Result {
                    let end = self.1.checked_add(value.len()).ok_or(core::fmt::Error)?;
                    if end >= self.0.len() {
                        return Err(core::fmt::Error);
                    }
                    self.0[self.1..end].copy_from_slice(value.as_bytes());
                    self.1 = end;
                    Ok(())
                }
            }
            let _ = write!(Writer(&mut text, 0), "{progress}%");
        }
        Self {
            wrapped: core::array::from_fn(|_| Vec::new()),
            author: Text::default(),
            menu: core::array::from_fn(|_| Text::default()),
            keys: [0; 6],
            count: 0,
            progress: text,
            reading_progress: progress,
            body_bold: false,
        }
    }
}

pub struct Texts<'a> {
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    pub fits: Option<&'a mut xp_ui::scene::Command>,
    pub identities: &'a [Identity],
    pub prepared: &'a mut PreparedTexts,
    pub services: &'static abi::Resources,
}

// Home, like Wi-Fi, measures borrowed byte spans with the app font registry.
struct Fit<'a> {
    services: &'a abi::Resources,
    font: i32,
    bold: bool,
    width: i32,
}

impl Fit<'_> {
    fn measure(&self, bytes: &[u8]) -> i32 {
        // The provider reads only this span and retains no pointer.
        unsafe {
            self.services
                .text_width(abi::Text::from_bytes(bytes), self.font, self.bold.into())
        }
    }

    fn truncate(&self, bytes: &[u8], out: &mut Text) -> Result<(), Error> {
        let mut scratch: SmallZ = SmallZ::new();
        if self.width > 0 {
            scratch
                .try_reserve(bytes.len() + 3)
                .map_err(|_| Error::Capacity)?;
            text::truncate(&mut scratch, bytes, self.width, |z| {
                self.measure(&z[..z.len() - 1])
            })
            .map_err(|_| Error::Capacity)?;
        }
        out.assign(scratch.as_bytes()).map_err(|_| Error::Capacity)
    }

    fn wrap(&self, mut rest: &[u8], lines: &mut [Text]) -> Result<usize, Error> {
        let mut count = 0;
        while !rest.is_empty() && self.width > 0 && count < lines.len() {
            if count + 1 == lines.len() {
                self.truncate(rest, &mut lines[count])?;
                return Ok(count + 1);
            }
            let (line, next) = self.next_line(rest);
            if !line.is_empty() {
                lines[count].assign(line).map_err(|_| Error::Capacity)?;
                count += 1;
            }
            rest = next;
        }
        Ok(count)
    }

    // Until overflow, the accepted words and intervening spaces are one source span.
    fn next_line<'a>(&self, mut source: &'a [u8]) -> (&'a [u8], &'a [u8]) {
        let mut accepted = 0;
        let mut start = 0;
        while start < source.len() {
            let tail = &source[start..];
            let end = start + tail.iter().position(|&b| b == b' ').unwrap_or(tail.len());
            if self.measure(&source[..end]) <= self.width {
                accepted = end;
                start = end + 1;
                if accepted == 0 {
                    source = &source[1..];
                    start = 0;
                }
                continue;
            }
            // Requeue the word. A trailing separator was consumed if no text followed it.
            let rest = if end + 1 == source.len() {
                &source[start..end]
            } else {
                tail
            };
            if accepted != 0 {
                return (&source[..accepted], rest);
            }
            // Even a glyph wider than the line consumes one UTF-8 code point.
            let mut fit = 0;
            while fit < end {
                let mut next = fit + 1;
                while next < end && source[next] & 0xc0 == 0x80 {
                    next += 1;
                }
                if fit > 0 && self.measure(&source[..next]) > self.width {
                    break;
                }
                fit = next;
            }
            let next = if fit == end {
                source.get(end + 1..).unwrap_or_default()
            } else {
                &rest[fit..]
            };
            return (&source[..fit], next);
        }
        (&source[..accepted], &[])
    }
}

fn measured_lines(
    services: &abi::Resources,
    lines: &[Text],
    book: usize,
    font: i32,
    bold: bool,
) -> Result<view::Lines, Error> {
    let mut max_width = 0;
    for text in lines {
        max_width =
            max_width.max(unsafe { services.text_width(text.wire(), font, u8::from(bold)) });
    }
    Ok(view::Lines {
        book: book as u8,
        count: lines.len() as u8,
        max_width: i16::try_from(max_width).map_err(|_| Error::Invalid)?,
    })
}

impl Texts<'_> {
    pub fn lookup(&self, resource: TextResource) -> Option<abi::Text> {
        let string_id = match resource {
            TextResource::Title(book) => {
                return self
                    .identities
                    .get(usize::from(book))
                    .map(|book| book.title.wire())
            }
            TextResource::Author(book) => {
                return self
                    .identities
                    .get(usize::from(book))
                    .map(|book| book.author.wire())
            }
            TextResource::WrappedTitle { book, line } => {
                return self
                    .prepared
                    .wrapped
                    .get(usize::from(book))?
                    .get(usize::from(line))
                    .map(Text::wire)
            }
            TextResource::ClippedAuthor => return Some(self.prepared.author.wire()),
            TextResource::ClippedMenu(index) => {
                return (usize::from(index) < self.prepared.count)
                    .then(|| self.prepared.menu[usize::from(index)].wire())
            }
            TextResource::Progress if self.prepared.reading_progress >= 0 => {
                let length = self
                    .prepared
                    .progress
                    .iter()
                    .position(|b| *b == 0)
                    .unwrap_or(11);
                return Some(abi::Text::from_terminated(
                    &self.prepared.progress[..=length],
                ));
            }
            TextResource::Menu(index) if usize::from(index) < self.prepared.count => {
                match self.prepared.keys[usize::from(index)] {
                    0 => STR_CONTINUE_READING,
                    1 => STR_BROWSE_FILES,
                    2 => STR_LIBRARY,
                    3 => STR_PLUGINS,
                    4 => STR_OPDS_BROWSER,
                    5 => STR_FILE_TRANSFER,
                    6 => STR_SETTINGS_TITLE,
                    _ => return None,
                }
            }
            TextResource::NoOpenBook => STR_NO_OPEN_BOOK,
            TextResource::StartReading => STR_START_READING,
            TextResource::Continue => STR_CONTINUE_READING,
            _ => return None,
        };
        Some(unsafe { self.services.translate(string_id) })
    }

    fn measure(&self, handle: TextResource, font: i32, bold: bool) -> Result<i16, Error> {
        let text = self.lookup(handle).ok_or(Error::Invalid)?;
        i16::try_from(unsafe { self.services.text_width(text, font, u8::from(bold)) })
            .map_err(|_| Error::Invalid)
    }

    fn line_height(&self, font: i32) -> Result<i16, Error> {
        i16::try_from(unsafe { self.services.line_height(font) }).map_err(|_| Error::Invalid)
    }

    fn is_empty(&self, handle: TextResource) -> bool {
        self.lookup(handle).is_none_or(|text| {
            text.len == 0 || unsafe { text.bytes() }.is_none_or(|b| b.first() == Some(&0))
        })
    }
}

impl view::Texts for Texts<'_> {
    fn width(&mut self, handle: TextResource, font: i32, bold: bool) -> Result<i16, Error> {
        self.measure(handle, font, bold)
    }
    fn line(&mut self, font: i32) -> Result<i16, Error> {
        self.line_height(font)
    }
    fn empty(&mut self, handle: TextResource) -> bool {
        self.is_empty(handle)
    }

    fn progress(&self, font: i32, width: i16) -> Option<i32> {
        let progress = self.prepared.reading_progress;
        if progress < 0 {
            return None;
        }
        let widest = abi::Text::from_terminated(b"100%\0");
        let min_width = unsafe { self.services.text_width(widest, font, 1) };
        (i32::from(width) >= min_width).then_some(progress.clamp(0, 100))
    }

    fn wrap(
        &mut self,
        handle: TextResource,
        font: i32,
        width: i16,
        max: u8,
        bold: bool,
    ) -> Result<view::Lines, Error> {
        let book = match handle {
            TextResource::Title(book) => book,
            // Empty Home can reuse the first two title slots.
            TextResource::NoOpenBook => 0,
            TextResource::StartReading => 1,
            _ => return Err(Error::Invalid),
        };
        let text = self.lookup(handle).ok_or(Error::Invalid)?;
        let book = usize::from(book);
        let lines = &mut self.prepared.wrapped[book];
        // The three covers use the same font and wrap rule. The clear command's
        // unused alignment byte marks which prepared titles share that fit.
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if let Some(key) = self
            .fits
            .as_deref_mut()
            .filter(|_| matches!(handle, TextResource::Title(_)))
        {
            if key.font != font
                || key.text_start != width as u16
                || key.style != u8::from(bold)
                || key.max_lines != max
            {
                key.font = font;
                key.text_start = width as u16;
                key.style = u8::from(bold);
                key.max_lines = max;
                key.align = 0;
                key.text_len = 0;
                key.resource = 0;
            }
            if key.align & (1 << book) != 0 {
                return measured_lines(self.services, lines, book, font, bold);
            }
        }
        lines
            .try_reserve_exact(usize::from(max).saturating_sub(lines.len()))
            .map_err(|_| Error::Capacity)?;
        lines.resize_with(usize::from(max), Text::default);
        let fit = Fit {
            services: self.services,
            font,
            bold,
            width: width.into(),
        };
        // Lookup lends an identity or translation, disjoint from the prepared lines.
        let bytes = unsafe { text.bytes() }.ok_or(Error::Invalid)?;
        let count = fit.wrap(bytes.split(|&b| b == 0).next().unwrap_or_default(), lines)?;
        lines.truncate(count);
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if let Some(key) = self.fits.as_deref_mut() {
            key.align |= 1 << book;
        }
        measured_lines(self.services, lines, book, font, bold)
    }

    fn truncate(
        &mut self,
        handle: TextResource,
        font: i32,
        width: i16,
        bold: bool,
    ) -> Result<TextResource, Error> {
        let source = self.lookup(handle).ok_or(Error::Invalid)?;
        // Classic and Lyra fit the first author to the title width, one regular line.
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if let Some(key) = self
            .fits
            .as_deref_mut()
            .filter(|_| matches!(handle, TextResource::Author(0)))
        {
            if !bold && key.text_start == width as u16 && key.align & 1 != 0 {
                if font != 0 && key.resource == font as u32 {
                    return Ok(TextResource::ClippedAuthor);
                }
                key.resource = font as u32;
            } else {
                key.resource = 0;
            }
        }
        let (out, clipped) = match handle {
            TextResource::Author(0) => (&mut self.prepared.author, TextResource::ClippedAuthor),
            TextResource::Menu(index) if usize::from(index) < self.prepared.count => (
                &mut self.prepared.menu[usize::from(index)],
                TextResource::ClippedMenu(index),
            ),
            _ => return Err(Error::Invalid),
        };
        let fit = Fit {
            services: self.services,
            font,
            bold,
            width: width.into(),
        };
        // Author and menu sources remain live independently of their clipped copies.
        let bytes = unsafe { source.bytes() }.ok_or(Error::Invalid)?;
        fit.truncate(bytes.split(|&b| b == 0).next().unwrap_or_default(), out)?;
        Ok(clipped)
    }
}

impl grid::Texts for Texts<'_> {
    fn width(&mut self, handle: TextResource, font: i32) -> Result<i16, Error> {
        self.measure(handle, font, false)
    }
    fn line(&mut self, font: i32) -> Result<i16, Error> {
        self.line_height(font)
    }
    fn empty(&mut self, handle: TextResource) -> bool {
        self.is_empty(handle)
    }
    fn height(
        &mut self,
        handle: TextResource,
        font: i32,
        width: i16,
        lines: u8,
    ) -> Result<i16, Error> {
        let text = self.lookup(handle).ok_or(Error::Invalid)?;
        let layout = abi::TextLayout {
            font,
            width: width.into(),
            lines,
            style: u8::from(self.prepared.body_bold),
        };
        i16::try_from(unsafe { (self.services.text_box_height)(text, layout) })
            .map_err(|_| Error::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{home_test_allocator::Probe, test_resources};
    use core::alloc::Layout;

    unsafe extern "C" fn width(text: abi::Text, font: i32, bold: u8) -> i32 {
        let bytes = unsafe { text.bytes().unwrap() };
        let count = bytes.iter().filter(|&&b| b & 0xc0 != 0x80).count();
        count as i32 * (font + i32::from(bold))
    }

    #[test]
    fn native_line_boundaries() {
        let mut services = test_resources::resources();
        services.text_width = width;
        let cases: &[(&str, i32, usize, &[&str])] = &[
            ("", 8, 1, &[]),
            ("abc", 0, 3, &[]),
            ("abc", 4, 0, &[]),
            ("  a  b ", 8, 3, &["a  b"]),
            ("  a  b ", 14, 1, &["  a  b "]),
            ("a bbb ", 6, 2, &["a", "bbb"]),
            ("a  b", 4, 2, &["a ", "b"]),
            ("a b cdef", 6, 2, &["a b", "c…"]),
            ("abc", 6, 1, &["abc"]),
            ("abcd", 6, 1, &["a…"]),
            ("가🙂字אב", 4, 3, &["가🙂", "字א", "ב"]),
            ("🙂한글", 1, 2, &["🙂", "…"]),
            ("e\u{301}אב", 2, 3, &["e", "\u{301}", "…"]),
        ];
        let mut lines: [Text; 3] = Default::default();
        for &(input, width, max, expected) in cases {
            let fit = Fit {
                services: &services,
                font: 1,
                bold: true,
                width,
            };
            let n = fit.wrap(input.as_bytes(), &mut lines[..max]).unwrap();
            assert_eq!(n, expected.len(), "{input:?}");
            for (line, wanted) in lines[..n].iter().zip(expected) {
                assert_eq!(line.bytes(), wanted.as_bytes(), "{input:?}");
            }
        }
    }

    #[test]
    fn stop_on_first_failed_line_or_scratch_allocation() {
        let mut services = test_resources::resources();
        services.text_width = width;
        let fit = Fit {
            services: &services,
            font: 1,
            bold: false,
            width: 3,
        };
        let mut lines = [Text::default(), Text::copy(b"untouched").unwrap()];
        let probe = Probe::new(Layout::array::<u8>(4).unwrap());
        probe.fail_next();
        assert_eq!(fit.wrap(b"abc def", &mut lines), Err(Error::Capacity));
        assert_eq!(probe.counts(), (1, 0, 0, 0, 1));
        assert_eq!(lines[1].bytes(), b"untouched");
        drop(probe);

        let source = b"this needs scratch";
        let probe = Probe::new(Layout::array::<u8>(source.len() + 4).unwrap());
        probe.fail_next();
        assert_eq!(fit.truncate(source, &mut lines[1]), Err(Error::Capacity));
        assert_eq!(probe.counts(), (1, 0, 0, 0, 1));
        assert_eq!(lines[1].bytes(), b"untouched");
    }
}
