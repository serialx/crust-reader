use super::{
    abi, app_abi,
    book_owner::{queries, xml_error, ReaderBook},
    progress_mapping::{self, Chapter, Diagnostic, Source},
    section_owner::CachedSection,
    EpubSession, ResourceAccess, Text,
};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::sync::mapping::{Position, Query};

#[path = "progress_sync.rs"]
pub(super) mod sync;

enum Owner<'a, 'lock> {
    Reader(&'a EpubSession, &'a ResourceAccess<'lock>),
    Sync(&'a ReaderBook),
    Sleep(&'a ReaderBook),
}
struct Native<'a, 'lock> {
    owner: Owner<'a, 'lock>,
    book: &'a ReaderBook,
    section: Option<CachedSection>,
    section_spine: i32,
}
struct Loan<'a, 'parent, 'lock> {
    source: &'a Native<'parent, 'lock>,
    href: Text,
}
unsafe extern "C" fn receive_href(context: *mut c_void, row: *const abi::XpEpubSpine) -> u8 {
    let out = unsafe { &mut *context.cast::<Option<Text>>() };
    *out = unsafe { (*row).href.bytes() }.and_then(|bytes| Text::copy(bytes).ok());
    u8::from(out.is_some())
}

unsafe extern "C" fn consume_chunk(context: *mut c_void, bytes: *const u8, length: usize) -> u8 {
    let consume = unsafe { &mut *context.cast::<&mut dyn FnMut(&[u8])>() };
    let bytes = if length == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(bytes, length) }
    };
    consume(bytes);
    1
}

impl Native<'_, '_> {
    fn book_handle(&self) -> NonNull<c_void> {
        NonNull::from(self.book).cast()
    }

    fn resources(&self) -> (&'static app_abi::Resources, &'static abi::XpEpubLeaves) {
        match self.owner {
            Owner::Reader(session, access) => {
                session.check_resources(access);
                (session.resources, session.leaves)
            }
            Owner::Sync(book) | Owner::Sleep(book) => book.sync_resources(),
        }
    }
    fn href(&self, spine: i32) -> Option<Text> {
        let mut href: Option<Text> = None;
        unsafe {
            queries::spine(
                self.book_handle().as_ptr(),
                spine,
                receive_href,
                (&mut href as *mut Option<Text>).cast(),
            )
        };
        href.filter(|text| !text.is_empty())
    }
    fn read(&self, href: &Text, consume: &mut dyn FnMut(&[u8])) -> bool {
        let mut consume = consume;
        unsafe {
            queries::stream(
                self.book_handle().as_ptr(),
                href.wire(),
                1024,
                0,
                consume_chunk,
                (&mut consume as *mut &mut dyn FnMut(&[u8])).cast(),
            ) != 0
        }
    }
}
impl Chapter for Loan<'_, '_, '_> {
    fn read(&self, consume: &mut dyn FnMut(&[u8])) -> bool {
        self.source.read(&self.href, consume)
    }
}
impl<'parent, 'lock> Source for Native<'parent, 'lock> {
    type Chapter<'a>
        = Loan<'a, 'parent, 'lock>
    where
        Self: 'a;
    fn spine_count(&self) -> i32 {
        super::session_book::reader_spine_count(self.book)
    }
    fn chapter(&self, spine: i32) -> Option<Self::Chapter<'_>> {
        Some(Loan {
            source: self,
            href: self.href(spine)?,
        })
    }
    #[inline(never)]
    fn query(&mut self, kind: u32, spine: i32, arg: usize, text: &[u8]) -> i64 {
        match kind {
            x if x == Query::BookSize as u32 => {
                return super::session_book::reader_size(self.book).into()
            }
            x if x == Query::SpineCount as u32 => return self.spine_count().into(),
            x if x == Query::SpineForSize as u32 => {
                return unsafe {
                    queries::spine_for_size(self.book_handle().as_ptr(), arg as u32).into()
                }
            }
            x if x == Query::CumulativeSize as u32 => {
                return unsafe {
                    // The sync facade reports an unreadable window as zero.
                    let missing = if matches!(self.owner, Owner::Sync(_)) {
                        0
                    } else {
                        -1
                    };
                    queries::cumulative_size(self.book_handle().as_ptr(), spine)
                        .map_or(missing, i64::from)
                };
            }
            x if x == Query::ItemSize as u32 => {
                let Some(href) = self.href(spine) else {
                    return -1;
                };
                let mut size = 0;
                return if unsafe {
                    queries::item_size(self.book_handle().as_ptr(), href.wire(), &mut size)
                } != 0
                {
                    size.into()
                } else {
                    -1
                };
            }
            _ => {}
        }
        if self.section.is_none() || self.section_spine != spine {
            self.section = None;
            let (resources, leaves) = self.resources();
            self.section =
                unsafe { CachedSection::open(self.book_handle(), spine, resources, leaves) };
            self.section_spine = spine;
        }
        let Some(section) = &self.section else {
            return -1;
        };
        use crate::section_cache::Query as Cache;
        let result = match kind {
            x if x == Query::CachedPages as u32 => section.query(Cache::PageCount),
            x if x == Query::PageForOffset as u32 => text.try_into().ok().and_then(|bytes| {
                section.query(Cache::PageForVisible {
                    offset: u32::from_ne_bytes(bytes),
                    first: arg != 0,
                })
            }),
            x if x == Query::PageForParagraph as u32 => {
                section.query(Cache::PageForParagraph(arg as u16 as u32))
            }
            x if x == Query::PageForList as u32 => {
                section.query(Cache::PageForList(arg as u16 as u32))
            }
            x if x == Query::PageForAnchor as u32 => section.anchor(text),
            _ => None,
        };
        result.map_or(-1, i64::from)
    }
    fn progress(&self, spine: i32, fraction: f32) -> Option<f32> {
        if let Owner::Sleep(book) = self.owner {
            return Some(book.sleep_progress(spine, fraction));
        }
        let progress = unsafe { queries::progress(self.book_handle().as_ptr(), spine, fraction) };
        if let (None, Owner::Reader(parent, _)) = (progress, &self.owner) {
            parent.loop_log_parts(1, &[b"Unreadable size window while saving mapped progress"]);
        }
        progress
    }
    fn entity(data: &[u8]) -> i32 {
        let Some(entity) = crate::book_policy::entity(data) else {
            return -1;
        };
        let (mut offset, mut count) = (0, 0);
        while xp_core::utf8::next(entity.to_bytes(), &mut offset).is_some() {
            count += 1;
        }
        count
    }
    fn log(&self, diagnostic: Diagnostic<'_>) {
        let severity = u8::from(matches!(
            diagnostic,
            Diagnostic::ParserAllocation | Diagnostic::Xml { .. }
        ));
        let (_, leaves) = self.resources();
        if unsafe { leaves.log_on(severity) } == 0 {
            return;
        }
        progress_mapping::diagnostics::emit(
            super::logging::compiled(0),
            diagnostic,
            xml_error,
            |severity, origin, message| unsafe {
                leaves.log_line(
                    severity,
                    app_abi::Text::from_bytes(origin),
                    app_abi::Text::from_bytes(message),
                );
            },
        );
    }
    fn reverse(&mut self, spine: i32, consume: &mut dyn FnMut(&[u8])) -> bool {
        let href = self.href(spine);
        self.section = None;
        href.is_some_and(|href| self.read(&href, consume))
    }
}
#[inline(never)]
pub(super) fn input(value: &abi::XpEpubPosition) -> Position {
    Position {
        spine: value.spine,
        page: value.page,
        pages: value.count,
        offset: value.visible_offset,
        has_offset: value.has_visible_offset,
        paragraph: value.paragraph,
        has_paragraph: value.has_paragraph,
        li: value.list_item,
        has_li: value.has_list_item,
        anchor: value.anchor,
        resolved: value.resolved_spine,
        mapped: value.mapped_page,
    }
}
impl EpubSession {
    /// The session retains the Rust book and excludes render for the complete mapping loan.
    #[inline(never)]
    pub(super) unsafe fn saved_progress(
        &self,
        access: &ResourceAccess<'_>,
        book: NonNull<c_void>,
        position: &abi::XpEpubPosition,
    ) -> Option<progress_mapping::Saved> {
        self.check_resources(access);
        progress_mapping::save(
            &mut Native {
                owner: Owner::Reader(self, access),
                // SAFETY: The caller retains the real ReaderBook under render
                // exclusion through this synchronous mapping operation.
                book: unsafe { book.cast::<ReaderBook>().as_ref() },
                section: None,
                section_spine: -1,
            },
            &input(position),
        )
    }
    /// The caller retains the real ReaderBook and XPath through mapping under
    /// render exclusion. All loans end before the resource guard is released.
    #[inline(never)]
    pub(super) unsafe fn mapped_progress(
        &self,
        access: &ResourceAccess<'_>,
        book: NonNull<c_void>,
        saved: &abi::XpEpubSavedProgress,
        current: i32,
        pages: i32,
    ) -> Option<Position> {
        self.check_resources(access);
        progress_mapping::map(
            &mut Native {
                owner: Owner::Reader(self, access),
                // SAFETY: The caller retains the real ReaderBook under render
                // exclusion through this synchronous mapping operation.
                book: unsafe { book.cast::<ReaderBook>().as_ref() },
                section: None,
                section_spine: -1,
            },
            unsafe { saved.xpath.bytes() }.unwrap_or_default(),
            saved.percentage,
            current,
            pages,
        )
    }
}

#[cfg(feature = "app-test")]
#[path = "progress_native_tests.rs"]
mod tests;
