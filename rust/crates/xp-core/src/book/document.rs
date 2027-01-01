#![forbid(unsafe_code)]
//! Package pass sequencing over a borrowed parser and its output fields.
use crate::book::residual_abi::*;
use crate::epub::opf;

pub enum Assignment {
    Always,
    Nonempty,
    GuideImage,
}

impl Assignment {
    pub fn select(self, bytes: &[u8]) -> Option<&[u8]> {
        let selected = match self {
            Self::Always => return Some(bytes),
            Self::Nonempty => bytes,
            Self::GuideImage => super::residual::guide_image(bytes),
        };
        (!selected.is_empty()).then_some(selected)
    }
}

pub trait Services {
    fn call(&mut self, op: u32, arg: usize) -> usize;
    fn log(&mut self, event: u32);
    fn present(&mut self, field: u32) -> bool;
    /// Read once and copy the selected slice before the next operation.
    /// Report selection even if the owner records a failed allocation.
    fn assign(&mut self, field: u32, selection: Assignment) -> bool;
}

pub fn container(s: &mut dyn Services) -> bool {
    if s.call(XP_BOOK_DOCUMENT_SIZE, 0) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_CONTAINER_SIZE);
        return false;
    }
    if s.call(XP_BOOK_DOCUMENT_SETUP, 0) == 0 {
        return false;
    }
    if s.call(XP_BOOK_DOCUMENT_READ, 512) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_CONTAINER_READ);
        return false;
    }
    if !s.assign(XP_BOOK_DOCUMENT_CONTAINER_PATH, Assignment::Nonempty) {
        s.log(XP_BOOK_DOCUMENT_LOG_CONTAINER_ROOT);
        return false;
    }
    true
}
/// The owner holds the guide from load through release.
pub fn opf(s: &mut dyn Services, metadata_only: bool) -> bool {
    if s.call(XP_BOOK_DOCUMENT_FIND, 0) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_FIND_OPF);
        return false;
    }
    s.call(XP_BOOK_DOCUMENT_BASE, 0);
    s.log(XP_BOOK_DOCUMENT_LOG_PARSING_OPF);
    if s.call(XP_BOOK_DOCUMENT_SIZE, 0) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_OPF_SIZE);
        return false;
    }
    if s.call(XP_BOOK_DOCUMENT_SETUP, 0) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_OPF_SETUP);
        return false;
    }
    if s.call(XP_BOOK_DOCUMENT_READ, 1024) == 0 {
        s.log(XP_BOOK_DOCUMENT_LOG_OPF_READ);
        return false;
    }
    // Package field numbers are the existing XpPkgField ABI.
    for field in [opf::TITLE, opf::AUTHOR, opf::LANGUAGE] {
        s.assign(field, Assignment::Always);
    }
    if metadata_only {
        s.log(XP_BOOK_DOCUMENT_LOG_METADATA_PARSED);
        return true;
    }
    s.assign(opf::COVER, Assignment::Always);
    if !s.present(opf::COVER) && s.present(opf::GUIDE) {
        s.log(XP_BOOK_DOCUMENT_LOG_GUIDE_FALLBACK);
        if s.call(XP_BOOK_DOCUMENT_GUIDE_LOAD, 0) != 0 {
            if s.assign(XP_BOOK_DOCUMENT_AUXILIARY, Assignment::GuideImage) {
                s.call(XP_BOOK_DOCUMENT_GUIDE_ASSIGN, 0);
                s.log(XP_BOOK_DOCUMENT_LOG_GUIDE_FOUND);
            }
            s.call(XP_BOOK_DOCUMENT_GUIDE_RELEASE, 0);
        }
    }
    s.assign(opf::TEXT, Assignment::Always);
    for field in [opf::NCX, opf::NAV] {
        s.assign(field, Assignment::Nonempty);
    }
    s.call(XP_BOOK_DOCUMENT_CSS, 0);
    s.log(XP_BOOK_DOCUMENT_LOG_OPF_PARSED);
    true
}
pub fn toc(s: &mut dyn Services, nav: bool) -> bool {
    if !s.present(XP_BOOK_DOCUMENT_AUXILIARY) {
        s.log(if nav {
            XP_BOOK_DOCUMENT_LOG_NO_NAV
        } else {
            XP_BOOK_DOCUMENT_LOG_NO_NCX
        });
        return false;
    }
    s.log(if nav {
        XP_BOOK_DOCUMENT_LOG_PARSING_NAV
    } else {
        XP_BOOK_DOCUMENT_LOG_PARSING_NCX
    });
    if s.call(XP_BOOK_DOCUMENT_SIZE, 0) == 0 {
        s.log(if nav {
            XP_BOOK_DOCUMENT_LOG_NAV_SIZE
        } else {
            XP_BOOK_DOCUMENT_LOG_NCX_SIZE
        });
        return false;
    }
    s.call(XP_BOOK_DOCUMENT_BASE, 0);
    if s.call(XP_BOOK_DOCUMENT_SETUP, 0) == 0 {
        s.log(if nav {
            XP_BOOK_DOCUMENT_LOG_NAV_SETUP
        } else {
            XP_BOOK_DOCUMENT_LOG_NCX_SETUP
        });
        return false;
    }
    if s.call(XP_BOOK_DOCUMENT_READ, 1024) == 0 {
        s.log(if nav {
            XP_BOOK_DOCUMENT_LOG_NAV_READ
        } else {
            XP_BOOK_DOCUMENT_LOG_NCX_READ
        });
        return false;
    }
    s.log(if nav {
        XP_BOOK_DOCUMENT_LOG_NAV_PARSED
    } else {
        XP_BOOK_DOCUMENT_LOG_NCX_PARSED
    });
    true
}
