#[cfg(not(feature = "app-test"))]
pub(super) use super::page_owner::Page;
#[cfg(feature = "app-test")]
pub(super) use super::test_support::legacy_page::{Page, Pending};
#[cfg(feature = "app-test")]
pub(super) enum Factory<'a> {
    Footnote {
        left: i32,
        top: i32,
    },
    Dictionary {
        left: i32,
        top: i32,
        initial: super::app_abi::Text,
    },
    Selection(&'a super::abi::XpEpubSelectionArgs),
}

impl super::EpubSession {
    pub(super) unsafe fn load_page(
        &self,
        section: super::session_section::Handle,
        index: i32,
    ) -> Option<Page> {
        #[cfg(feature = "app-test")]
        if let (super::session_section::Handle::Reader(raw), Some(services)) =
            (section, self.legacy_pages.get())
        {
            return unsafe {
                super::section_owner::ReaderSection::with_page_file(
                    raw,
                    index,
                    |file, bytes, visible| file.load_legacy_page(services, bytes, visible),
                )
            };
        }
        unsafe { super::session_section::Section::load_page(section, index) }
    }

    pub(super) unsafe fn page_text(
        &self,
        section: super::session_section::Handle,
        index: i32,
    ) -> Option<super::Text> {
        #[cfg(feature = "app-test")]
        if let (super::session_section::Handle::Reader(_), Some(_)) =
            (section, self.legacy_pages.get())
        {
            let Some(page) = (unsafe { self.load_page(section, index) }) else {
                return Some(super::Text::default());
            };
            return super::test_support::legacy_page::page_text(&page, self.leaves);
        }
        unsafe { super::session_section::Section::page_text(section, index) }
    }
}
