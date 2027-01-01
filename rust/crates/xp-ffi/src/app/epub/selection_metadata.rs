extern crate alloc;

use super::{app_abi, book::with_book_text, EpubSession};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr::NonNull};

// Loop-owned data retained by one Selection result; render never borrows it.
#[derive(Default)]
pub(super) struct SelectionMetadata {
    bytes: Vec<u8>,
    chapter_end: usize,
    title_end: usize,
    #[cfg(crust_shipping)]
    pub(super) location: Option<(u16, u16, u32)>,
}

impl SelectionMetadata {
    fn copy(chapter: &[u8], title: &[u8], author: &[u8]) -> Option<Self> {
        let length = chapter
            .len()
            .checked_add(title.len())?
            .checked_add(author.len())?
            .checked_add(3)?;
        let mut bytes = Vec::new();
        // One checked allocation replaces the three native callback-captured strings.
        bytes.try_reserve_exact(length).ok()?;
        bytes.extend_from_slice(chapter);
        bytes.push(0);
        let chapter_end = bytes.len();
        bytes.extend_from_slice(title);
        bytes.push(0);
        let title_end = bytes.len();
        bytes.extend_from_slice(author);
        bytes.push(0);
        Some(Self {
            bytes,
            chapter_end,
            title_end,
            #[cfg(crust_shipping)]
            location: None,
        })
    }

    fn from_chapter(_owner: &EpubSession, book: NonNull<c_void>, chapter: &[u8]) -> Option<Self> {
        // Copy all three loans before returning from the row visitor.
        with_book_text(book, super::session_book::Field::Title, |title| {
            with_book_text(book, super::session_book::Field::Author, |author| {
                Self::copy(chapter, title, author)
            })
            .flatten()
        })
        .flatten()
    }

    pub(super) fn capture(owner: &EpubSession, book: NonNull<c_void>, toc: i32) -> Option<Self> {
        if toc < 0 {
            return Self::from_chapter(owner, book, &[]);
        }
        let mut result = None;
        super::session_book::with_toc(book, toc, |row| {
            result = row
                .title
                .and_then(|chapter| Self::from_chapter(owner, book, chapter));
            true
        });
        result
    }

    fn part(&self, begin: usize, end: usize) -> app_abi::Text {
        if end <= begin {
            return app_abi::Text::from_bytes(&b"\0"[..0]);
        }
        app_abi::Text::from_terminated(&self.bytes[begin..end])
    }

    pub(super) fn chapter(&self) -> app_abi::Text {
        self.part(0, self.chapter_end)
    }
    pub(super) fn title(&self) -> app_abi::Text {
        self.part(self.chapter_end, self.title_end)
    }
    pub(super) fn author(&self) -> app_abi::Text {
        self.part(self.title_end, self.bytes.len())
    }
}
