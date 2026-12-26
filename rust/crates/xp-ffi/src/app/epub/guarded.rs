extern crate alloc;

use super::children::{ToolbarSlot, ToolbarTarget};
use super::session_section::{Handle, SectionSlot};
use super::{
    app_abi, selection_metadata::SelectionMetadata, state::RenderFrame, EpubSession,
    ResourceAccess, Text,
};
use alloc::vec::Vec;
use core::{cell::UnsafeCell, ffi::c_void, ptr::NonNull};

pub(super) struct Guarded {
    pub(super) render_resources: super::render_resources::PageResources,
    #[cfg(feature = "app-test")]
    pub(super) native: Option<NonNull<c_void>>,
    pub(super) page_metadata: super::page_owner::Metadata,
    pub(super) book: Option<NonNull<c_void>>,
    pub(super) section: Option<SectionSlot>,
    pub(super) toolbar: Option<ToolbarSlot>,
    pub(super) overlay_popup: Option<NonNull<c_void>>,
    pub(super) failure_popup: Option<NonNull<c_void>>,
    pub(super) end_options: Option<super::end_menu::Menu>,
    // Loop is the sole writer; mutations and render reads hold ResourceAccess.
    pub(super) bookmarks: Vec<super::bookmark_storage::Row>,
    pub(super) active_frame: Option<NonNull<RenderFrame>>,
    pub(super) anchor: Text,
    pub(super) more_actions: [u8; 19],
    pub(super) more_count: u8,
    // Loop-only retained popup payload; render never reads these choices.
    pub(super) font_sizes: Vec<u8>,
    pub(super) selection_metadata: SelectionMetadata,
    #[cfg(target_os = "none")]
    pub(super) vocabulary: Option<alloc::boxed::Box<super::vocabulary::Series>>,
}

#[repr(transparent)]
pub(super) struct GuardedCell(UnsafeCell<Guarded>);

impl GuardedCell {
    pub(super) unsafe fn initialize(out: *mut Self) {
        let data = out.cast::<Guarded>();
        super::render_resources::PageResources::initialize(core::ptr::addr_of_mut!(
            (*data).render_resources
        ));
        #[cfg(feature = "app-test")]
        core::ptr::addr_of_mut!((*data).native).write(None);
        core::ptr::addr_of_mut!((*data).page_metadata).write(Default::default());
        core::ptr::addr_of_mut!((*data).book).write(Default::default());
        core::ptr::addr_of_mut!((*data).section).write(Default::default());
        core::ptr::addr_of_mut!((*data).toolbar).write(Default::default());
        core::ptr::addr_of_mut!((*data).overlay_popup).write(Default::default());
        core::ptr::addr_of_mut!((*data).failure_popup).write(Default::default());
        core::ptr::addr_of_mut!((*data).end_options).write(Default::default());
        core::ptr::addr_of_mut!((*data).bookmarks).write(Default::default());
        core::ptr::addr_of_mut!((*data).active_frame).write(Default::default());
        core::ptr::addr_of_mut!((*data).anchor).write(Default::default());
        core::ptr::addr_of_mut!((*data).more_actions).write(Default::default());
        core::ptr::addr_of_mut!((*data).more_count).write(Default::default());
        core::ptr::addr_of_mut!((*data).font_sizes).write(Default::default());
        #[cfg(target_os = "none")]
        core::ptr::addr_of_mut!((*data).vocabulary).write(None);
        core::ptr::addr_of_mut!((*data).selection_metadata).write(Default::default());
    }

    #[cfg(feature = "app-test")]
    pub(super) fn get_mut(&mut self) -> &mut Guarded {
        self.0.get_mut()
    }

    // Fixtures call only between operations or while holding ResourceAccess.
    #[cfg(feature = "app-test")]
    pub(super) unsafe fn fixture(&self) -> &Guarded {
        &*self.0.get()
    }
}

impl EpubSession {
    pub(super) fn page_resources<'a>(
        &'a self,
        access: &'a ResourceAccess<'_>,
    ) -> core::pin::Pin<&'a super::render_resources::PageResources> {
        let data = self.guarded_ptr(access);
        // Session storage stays fixed from member initialization through destruction.
        unsafe { core::pin::Pin::new_unchecked(&*core::ptr::addr_of!((*data).render_resources)) }
    }

    #[cfg(feature = "app-test")]
    fn fixture_book_pointer(&self, book: Option<NonNull<c_void>>) -> Option<NonNull<c_void>> {
        // Box reclamation may retag the fixture allocation. Derive the inline
        // pointer from this owner borrow rather than reusing its published tag.
        let slot = self.legacy_fixture.get().cast::<c_void>();
        book.map(|book| {
            if book.as_ptr() == slot {
                NonNull::new(slot).expect("inline fixture storage")
            } else {
                book
            }
        })
    }

    // Keep raw storage private to this module. Every field loan ends before a
    // caller can invoke a native callback or update another resource.
    fn guarded_ptr(&self, access: &ResourceAccess<'_>) -> *mut Guarded {
        self.check_resources(access);
        self.guarded.0.get()
    }

    #[cfg(feature = "app-test")]
    pub(super) fn set_native(&self, access: &ResourceAccess<'_>, value: Option<NonNull<c_void>>) {
        unsafe { (*self.guarded_ptr(access)).native = value };
    }

    #[cfg(feature = "app-test")]
    pub(super) fn take_native(&self, access: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        unsafe { (*self.guarded_ptr(access)).native.take() }
    }

    pub(super) fn book(&self, access: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        let book = unsafe { (*self.guarded_ptr(access)).book };
        #[cfg(feature = "app-test")]
        let book = self.fixture_book_pointer(book);
        book
    }

    pub(super) fn set_book(&self, access: &ResourceAccess<'_>, value: Option<NonNull<c_void>>) {
        unsafe { (*self.guarded_ptr(access)).book = value };
    }

    pub(super) fn take_book(&self, access: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        #[cfg(target_os = "none")]
        unsafe {
            (*self.guarded_ptr(access)).vocabulary = None
        };
        let book = unsafe { (*self.guarded_ptr(access)).book.take() };
        #[cfg(feature = "app-test")]
        let book = self.fixture_book_pointer(book);
        book
    }

    pub(super) fn section(&self, access: &ResourceAccess<'_>) -> Option<Handle> {
        unsafe {
            (*self.guarded_ptr(access))
                .section
                .as_ref()
                .map(SectionSlot::pointer)
        }
    }

    pub(super) fn set_section(&self, access: &ResourceAccess<'_>, value: Option<Handle>) {
        let slot = unsafe { &mut (*self.guarded_ptr(access)).section };
        assert!(slot.is_none());
        *slot = value.map(|raw| unsafe { SectionSlot::new(raw) });
    }

    pub(super) fn take_section(&self, access: &ResourceAccess<'_>) -> Option<SectionSlot> {
        unsafe { (*self.guarded_ptr(access)).section.take() }
    }

    pub(super) fn toolbar(&self, access: &ResourceAccess<'_>) -> Option<ToolbarTarget> {
        unsafe {
            (*self.guarded_ptr(access))
                .toolbar
                .as_ref()
                .map(ToolbarSlot::target)
        }
    }

    pub(super) fn take_toolbar(&self, access: &ResourceAccess<'_>) -> Option<ToolbarSlot> {
        unsafe { (*self.guarded_ptr(access)).toolbar.take() }
    }

    pub(super) fn overlay_popup(&self, access: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        unsafe { (*self.guarded_ptr(access)).overlay_popup }
    }

    pub(super) fn set_overlay_popup(
        &self,
        access: &ResourceAccess<'_>,
        value: Option<NonNull<c_void>>,
    ) {
        unsafe { (*self.guarded_ptr(access)).overlay_popup = value };
    }

    pub(super) fn take_overlay_popup(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Option<NonNull<c_void>> {
        unsafe { (*self.guarded_ptr(access)).overlay_popup.take() }
    }

    pub(super) fn failure_popup(&self, access: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        unsafe { (*self.guarded_ptr(access)).failure_popup }
    }

    pub(super) fn set_failure_popup(
        &self,
        access: &ResourceAccess<'_>,
        value: Option<NonNull<c_void>>,
    ) {
        unsafe { (*self.guarded_ptr(access)).failure_popup = value };
    }

    pub(super) fn take_failure_popup(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Option<NonNull<c_void>> {
        unsafe { (*self.guarded_ptr(access)).failure_popup.take() }
    }

    pub(super) fn end_options(&self, access: &ResourceAccess<'_>) -> Option<super::end_menu::Menu> {
        unsafe { (*self.guarded_ptr(access)).end_options }
    }

    pub(super) fn set_end_options(
        &self,
        access: &ResourceAccess<'_>,
        value: Option<super::end_menu::Menu>,
    ) {
        unsafe { (*self.guarded_ptr(access)).end_options = value };
    }

    pub(super) fn take_end_options(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Option<super::end_menu::Menu> {
        unsafe { (*self.guarded_ptr(access)).end_options.take() }
    }

    pub(super) fn with_bookmarks<R>(
        &self,
        access: &ResourceAccess<'_>,
        apply: impl FnOnce(&[super::bookmark_storage::Row]) -> R,
    ) -> R {
        apply(unsafe { &(*self.guarded_ptr(access)).bookmarks })
    }

    pub(super) fn mutate_bookmarks<R>(
        &self,
        access: &ResourceAccess<'_>,
        apply: impl FnOnce(&mut Vec<super::bookmark_storage::Row>) -> R,
    ) -> R {
        apply(unsafe { &mut (*self.guarded_ptr(access)).bookmarks })
    }

    #[cfg(feature = "app-test")]
    pub(super) fn native(&self, access: &ResourceAccess<'_>) -> *mut c_void {
        unsafe {
            (*self.guarded_ptr(access))
                .native
                .expect("reader resources")
                .as_ptr()
        }
    }

    pub(super) fn active_frame(&self, access: &ResourceAccess<'_>) -> Option<NonNull<RenderFrame>> {
        unsafe { (*self.guarded_ptr(access)).active_frame }
    }

    pub(super) fn set_active_frame(
        &self,
        access: &ResourceAccess<'_>,
        frame: Option<NonNull<RenderFrame>>,
    ) {
        unsafe { (*self.guarded_ptr(access)).active_frame = frame };
    }

    // The wire borrow lasts until the next anchor mutation under this resource lock.
    pub(super) fn anchor(&self, access: &ResourceAccess<'_>) -> app_abi::Text {
        unsafe { (*self.guarded_ptr(access)).anchor.wire() }
    }

    pub(super) fn anchor_is_empty(&self, access: &ResourceAccess<'_>) -> bool {
        unsafe { (*self.guarded_ptr(access)).anchor.bytes().is_empty() }
    }

    pub(super) fn set_anchor(&self, access: &ResourceAccess<'_>, anchor: Text) {
        unsafe { (*self.guarded_ptr(access)).anchor = anchor };
    }

    pub(super) fn clear_anchor(&self, access: &ResourceAccess<'_>) {
        unsafe { (*self.guarded_ptr(access)).anchor.clear() };
    }

    pub(super) fn set_more_actions(
        &self,
        access: &ResourceAccess<'_>,
        actions: [u8; 19],
        count: u8,
    ) {
        let data = self.guarded_ptr(access);
        unsafe {
            (*data).more_actions = actions;
            (*data).more_count = count;
        }
    }

    pub(super) fn more_count(&self, access: &ResourceAccess<'_>) -> u8 {
        unsafe { (*self.guarded_ptr(access)).more_count }
    }

    pub(super) fn more_action(&self, access: &ResourceAccess<'_>, row: i32) -> Option<u8> {
        self.check_resources(access);
        self.more_action_at(row)
    }

    pub(super) fn set_font_sizes(&self, access: &ResourceAccess<'_>, sizes: Vec<u8>) {
        unsafe { (*self.guarded_ptr(access)).font_sizes = sizes };
    }

    pub(super) fn clear_selection_metadata(&self, access: &ResourceAccess<'_>) {
        unsafe { (*self.guarded_ptr(access)).selection_metadata = SelectionMetadata::default() };
    }

    // Loop is the only writer of these slots. Render borrows their values under
    // ResourceAccess; these field-only reads never borrow the whole storage.

    pub(super) fn loop_book(&self) -> Option<NonNull<c_void>> {
        let book = unsafe { core::ptr::addr_of!((*self.guarded.0.get()).book).read() };
        #[cfg(feature = "app-test")]
        let book = self.fixture_book_pointer(book);
        book
    }

    // Only the loop mutates the vector; render only borrows it under ResourceAccess.
    pub(super) fn loop_bookmark_count(&self) -> usize {
        unsafe { (*self.guarded.0.get()).bookmarks.len() }
    }

    pub(super) fn loop_toolbar(&self) -> Option<ToolbarTarget> {
        unsafe {
            (*self.guarded.0.get())
                .toolbar
                .as_ref()
                .map(ToolbarSlot::target)
        }
    }

    pub(super) fn install_toolbar(
        &self,
        access: &ResourceAccess<'_>,
        value: ToolbarSlot,
    ) -> ToolbarTarget {
        unsafe {
            let slot = &mut (*self.guarded_ptr(access)).toolbar;
            assert!(slot.is_none());
            *slot = Some(value);
            slot.as_ref().expect("installed toolbar").target()
        }
    }

    pub(super) fn loop_overlay_popup(&self) -> Option<NonNull<c_void>> {
        unsafe { core::ptr::addr_of!((*self.guarded.0.get()).overlay_popup).read() }
    }

    pub(super) fn loop_failure_popup(&self) -> Option<NonNull<c_void>> {
        unsafe { core::ptr::addr_of!((*self.guarded.0.get()).failure_popup).read() }
    }

    // Render installs this slot before publishing end_ready; only loop removes it.
    pub(super) fn published_end_options(&self) -> Option<super::end_menu::Menu> {
        unsafe { core::ptr::addr_of!((*self.guarded.0.get()).end_options).read() }
    }

    pub(super) fn loop_more_count(&self) -> u8 {
        unsafe { core::ptr::addr_of!((*self.guarded.0.get()).more_count).read() }
    }

    pub(super) fn loop_more_action(&self, row: i32) -> Option<u8> {
        self.more_action_at(row)
    }

    fn more_action_at(&self, row: i32) -> Option<u8> {
        if row < 0 || row >= i32::from(self.loop_more_count()) {
            return None;
        }
        unsafe { Some((*self.guarded.0.get()).more_actions[row as usize]) }
    }

    // Font choices and selection payload are loop-owned; render never reads them.
    pub(super) fn loop_font_size(&self, index: usize) -> Option<u8> {
        let sizes = unsafe { &(*self.guarded.0.get()).font_sizes };
        sizes.get(index).copied()
    }

    #[cfg(target_os = "none")]
    pub(super) fn with_vocabulary<R>(
        &self,
        edit: impl FnOnce(&mut Option<alloc::boxed::Box<super::vocabulary::Series>>) -> R,
    ) -> R {
        // Only the loop accesses the book's vocabulary cache.
        unsafe { edit(&mut (*self.guarded.0.get()).vocabulary) }
    }

    pub(super) fn set_selection_metadata(&self, metadata: SelectionMetadata) {
        unsafe { (*self.guarded.0.get()).selection_metadata = metadata };
    }

    pub(super) fn take_selection_metadata(&self) -> SelectionMetadata {
        unsafe { core::mem::take(&mut (*self.guarded.0.get()).selection_metadata) }
    }
}

impl EpubSession {
    pub(super) fn clear_page_metadata(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            unsafe { (services.metadata_clear)(self.native(access)) };
            return;
        }
        unsafe { (*self.guarded_ptr(access)).page_metadata.clear() };
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(super) fn try_assign_page_metadata(
        &self,
        access: &ResourceAccess<'_>,
        page: &super::page::Page,
    ) -> Result<(), super::page_owner::LoadError> {
        unsafe {
            (*self.guarded_ptr(access))
                .page_metadata
                .try_assign(self.resources, self.leaves, page)
        }
    }

    pub(super) fn assign_page_metadata(
        &self,
        access: &ResourceAccess<'_>,
        page: &super::page::Page,
    ) -> bool {
        #[cfg(feature = "app-test")]
        if let super::page_view::View::Legacy(raw, services) = page.borrow() {
            assert!(core::ptr::eq(
                self.legacy_pages.get().expect("named legacy Page fixture"),
                services
            ));
            return unsafe { (services.metadata_assign)(self.native(access), raw.as_ptr()) } != 0;
        }
        #[cfg(feature = "app-test")]
        let page = {
            assert!(self.legacy_pages.get().is_none());
            page.reader()
        };
        unsafe {
            (*self.guarded_ptr(access))
                .page_metadata
                .assign(self.resources, self.leaves, page)
        }
    }

    pub(super) fn metadata_footnotes(&self, access: &ResourceAccess<'_>) -> u16 {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            return unsafe { (services.metadata_footnotes)(self.native(access)) };
        }
        unsafe { (*self.guarded_ptr(access)).page_metadata.footnote_count() }
    }

    pub(super) fn metadata_links(&self, access: &ResourceAccess<'_>) -> u16 {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            return unsafe { (services.metadata_links)(self.native(access)) };
        }
        unsafe { (*self.guarded_ptr(access)).page_metadata.link_count() }
    }

    // Returned text borrows metadata until its next mutation under ResourceAccess.
    pub(super) fn metadata_link(
        &self,
        access: &ResourceAccess<'_>,
        index: u16,
    ) -> Option<super::page_records::XpEpubLink> {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            unsafe extern "C" fn capture(
                raw: *mut c_void,
                value: *const super::page_records::XpEpubLink,
            ) -> u8 {
                unsafe {
                    *raw.cast::<Option<super::page_records::XpEpubLink>>() =
                        value.as_ref().copied();
                }
                1
            }
            let mut value = None;
            unsafe {
                (services.metadata_link)(
                    self.native(access),
                    index,
                    capture,
                    (&mut value as *mut Option<super::page_records::XpEpubLink>).cast(),
                )
            };
            return value;
        }
        let link = unsafe { (*self.guarded_ptr(access)).page_metadata.link(index) }?;
        Some(super::page_records::XpEpubLink {
            href: metadata_text(link.href),
            x: i32::from(link.x),
            y: i32::from(link.y),
            width: i32::from(link.width),
            height: i32::from(link.height),
        })
    }

    pub(super) fn metadata_link_href(
        &self,
        access: &ResourceAccess<'_>,
        index: u16,
    ) -> Option<Text> {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            struct Sink {
                sink: app_abi::TextSink,
                context: *mut c_void,
            }
            unsafe extern "C" fn capture(
                raw: *mut c_void,
                row: *const super::page_records::XpEpubLink,
            ) -> u8 {
                let sink = unsafe { &*raw.cast::<Sink>() };
                let Some(row) = (unsafe { row.as_ref() }) else {
                    return 0;
                };
                unsafe { (sink.sink)(sink.context, row.href) }
            }
            return Text::receive(|sink, context| {
                let mut sink = Sink { sink, context };
                unsafe {
                    (services.metadata_link)(
                        self.native(access),
                        index,
                        capture,
                        (&mut sink as *mut Sink).cast(),
                    )
                }
            });
        }
        let link = unsafe { (*self.guarded_ptr(access)).page_metadata.link(index) }?;
        Text::copy(unsafe { metadata_text(link.href).bytes() }?).ok()
    }

    pub(super) fn metadata_footnote_href(
        &self,
        access: &ResourceAccess<'_>,
        index: u16,
    ) -> Option<Text> {
        #[cfg(feature = "app-test")]
        if let Some(services) = self.legacy_pages.get() {
            struct Sink {
                sink: app_abi::TextSink,
                context: *mut c_void,
            }
            unsafe extern "C" fn capture(
                raw: *mut c_void,
                row: *const super::page_records::XpEpubFootnote,
            ) -> u8 {
                let sink = unsafe { &*raw.cast::<Sink>() };
                let Some(row) = (unsafe { row.as_ref() }) else {
                    return 0;
                };
                unsafe { (sink.sink)(sink.context, row.href) }
            }
            return Text::receive(|sink, context| {
                let mut sink = Sink { sink, context };
                unsafe {
                    (services.metadata_footnote)(
                        self.native(access),
                        index,
                        capture,
                        (&mut sink as *mut Sink).cast(),
                    )
                }
            });
        }
        let (_, href) = unsafe { (*self.guarded_ptr(access)).page_metadata.footnote(index) }?;
        Text::copy(unsafe { metadata_text(href).bytes() }?).ok()
    }

    pub(super) fn release_page_metadata(&self, access: &ResourceAccess<'_>) {
        unsafe {
            (*self.guarded_ptr(access))
                .page_metadata
                .clear_for_shutdown()
        };
    }
}

fn metadata_text(record: &[u8]) -> app_abi::Text {
    let length = record
        .iter()
        .position(|byte| *byte == 0)
        .expect("terminated Page metadata");
    app_abi::Text::from_terminated(&record[..=length])
}
