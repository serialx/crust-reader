#![forbid(unsafe_code)]

#[derive(Debug, PartialEq, Eq)]
pub enum BookKind {
    Reflowable,
    Xtc,
}

pub fn book_kind(path: &[u8]) -> Option<BookKind> {
    let suffix = |ending: &[u8]| {
        path.get(path.len().saturating_sub(ending.len())..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(ending))
    };
    if [b".epub".as_slice(), b".txt", b".md"]
        .iter()
        .any(|s| suffix(s))
    {
        Some(BookKind::Reflowable)
    } else if suffix(b".xtc") || suffix(b".xtch") {
        Some(BookKind::Xtc)
    } else {
        None
    }
}

pub fn image_path(path: &[u8]) -> bool {
    [b".bmp".as_slice(), b".png", b".jpg", b".jpeg"]
        .iter()
        .any(|extension| {
            path.get(path.len().saturating_sub(extension.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(extension))
        })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Destination<'a> {
    Files(&'a [u8]),
    Bitmap(&'a [u8]),
    Xtc(&'a [u8]),
    Reflowable(&'a [u8]),
}

impl<'a> Destination<'a> {
    pub fn for_path(path: &'a [u8]) -> Self {
        if path.is_empty() {
            Self::Files(b"/")
        } else if image_path(path) {
            Self::Bitmap(path)
        } else if book_kind(path) == Some(BookKind::Xtc) {
            Self::Xtc(path)
        } else {
            Self::Reflowable(path)
        }
    }
}

#[test]
fn classification_and_launch_are_distinct() {
    assert_eq!(Destination::for_path(b""), Destination::Files(b"/"));
    assert_eq!(book_kind(b"book.Md"), Some(BookKind::Reflowable));
    assert_eq!(book_kind(b"x.XTCH"), Some(BookKind::Xtc));
    assert_eq!(
        Destination::for_path(b"x.XTCH"),
        Destination::Xtc(b"x.XTCH")
    );
    assert_eq!(
        Destination::for_path(b"a.Jpeg"),
        Destination::Bitmap(b"a.Jpeg")
    );
    assert_eq!(book_kind(b"a.Jpeg"), None);
    assert_eq!(Destination::for_path(b"x"), Destination::Reflowable(b"x"));
}
