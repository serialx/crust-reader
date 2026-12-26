//! Section preparation reads real book rows after the cache guard has been released.
extern crate alloc;
use super::{
    super::{
        abi::XpEpubLeaves,
        book_owner::{css, queries},
        page_owner::LoadError,
        Text,
    },
    services::Paths,
};
use crate::{app::abi, css::Css};
use alloc::{boxed::Box, vec::Vec};
use core::{ffi::c_void, ptr::NonNull};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CssStatus {
    Complete,
    LowMemory,
    Invalid,
}

pub(super) fn load_css(
    owner: &mut Option<Box<Css>>,
    cache: &Text,
    resources: &'static abi::Resources,
    leaves: &'static XpEpubLeaves,
) -> CssStatus {
    let cache = css::CssCache {
        directory: cache,
        resources,
        leaves,
    };
    match cache.load(owner) {
        Ok(()) => CssStatus::Complete,
        Err(css::LoadError::LowMemory) => CssStatus::LowMemory,
        Err(css::LoadError::Invalid) => CssStatus::Invalid,
    }
}

pub(super) unsafe fn toc(book: NonNull<c_void>, spine: i32) -> Result<Vec<Text>, LoadError> {
    let (_, first) = unsafe { queries::chapter_spine(book.as_ptr(), spine) }?;
    let first = i32::from(first);
    let mut result = Vec::new();
    if first < 0 {
        return Ok(result);
    }
    let total = unsafe { queries::toc_count(book.as_ptr()) };
    let mut end = first;
    let mut capacity = 0;
    while end < total {
        let row = unsafe { queries::chapter_toc(book.as_ptr(), end) }?;
        if i32::from(row.spine_index) != spine {
            break;
        }
        capacity += usize::from(!row.anchor.is_empty());
        end += 1;
    }
    result
        .try_reserve_exact(capacity)
        .map_err(|_| LoadError::Memory)?;
    for index in first..end {
        let row = unsafe { queries::chapter_toc(book.as_ptr(), index) }?;
        if !row.anchor.is_empty() {
            if result.len() == result.capacity() {
                return Err(LoadError::Source);
            }
            result.push(Text::copy(&row.anchor).map_err(|_| LoadError::Memory)?);
        }
    }
    Ok(result)
}

impl Paths {
    pub(super) unsafe fn prepare(
        book: NonNull<c_void>,
        spine: i32,
    ) -> Result<(Self, Text), LoadError> {
        let href = {
            let (bytes, _) = unsafe { queries::chapter_spine(book.as_ptr(), spine) }?;
            Text::copy(&bytes).map_err(|_| LoadError::Memory)?
        };
        let cache = unsafe { queries::cache_bytes(book.as_ptr()) };
        let mut digits = [0; 20];
        let decimal = queries::decimal(u64::from(spine.unsigned_abs()), &mut digits);
        let sign = if spine < 0 { &b"-"[..] } else { &b""[..] };
        fn join(parts: &[&[u8]]) -> Result<Text, LoadError> {
            let mut text = Text::default();
            text.assign_parts(parts).map_err(|_| LoadError::Memory)?;
            Ok(text)
        }
        let final_cache = join(&[cache, b"/sections/", sign, decimal, b".bin"])?;
        let temporary_cache = join(&[final_cache.bytes(), b".part"])?;
        let html = join(&[cache, b"/html/", sign, decimal, b".html"])?;
        let temporary_html = join(&[cache, b"/html/.tmp_", sign, decimal, b".html"])?;
        let content_end = href
            .bytes()
            .iter()
            .rposition(|&c| c == b'/')
            .map_or(0, |at| at + 1);
        let content = Text::copy(&href.bytes()[..content_end]).map_err(|_| LoadError::Memory)?;
        let image = join(&[cache, b"/img_", sign, decimal, b"_"])?;
        Ok((
            Self {
                parse: Text::default(),
                content,
                image,
                final_cache,
                temporary_cache,
                html,
                temporary_html,
            },
            href,
        ))
    }

    pub(super) fn select_html(&mut self, cached: bool) -> Result<(), ()> {
        self.parse
            .assign(if cached {
                self.html.bytes()
            } else {
                self.temporary_html.bytes()
            })
            .map_err(|_| ())
    }
}
