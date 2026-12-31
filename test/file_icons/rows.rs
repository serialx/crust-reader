// SAFETY(unsafe_code): This host fixture lends terminated names to the frozen C++ callbacks
// and reads the static masks synchronously while the row owns its labels.
// Row methods and both draw paths see the same label and stable mask loans.
#![allow(dead_code)]
use std::{
    ffi::{CStr, CString},
    ptr,
};

extern "C" {
    fn oldFiles(name: *const u8, width: *mut i16) -> u8;
    fn oldLibrary(name: *const u8, width: *mut i16) -> u8;
    fn xp_browser_mask(id: u8, size: u16) -> *const u8;
    fn bytesAvailable(bits: *const u8) -> i32;
    fn libraryBits(id: u8) -> *const u8;
}

struct Fonts;
#[derive(Clone, Copy)]
struct View<'a>(&'a [u8]);
impl<'a> View<'a> {
    fn get(self, i: usize) -> Option<&'a [u8]> {
        (i == 0).then_some(self.0)
    }
}
struct Wire {
    data: *const u8,
}
struct Text(Vec<u8>);
impl Text {
    fn bytes(&self) -> &[u8] {
        &self.0[..self.0.len() - 1]
    }
    fn is_empty(&self) -> bool {
        self.bytes().is_empty()
    }
    fn wire(&self) -> Wire {
        Wire {
            data: self.0.as_ptr(),
        }
    }
}
struct Book {
    path: Text,
    title: Text,
    author: Text,
}
struct Entry {
    book: Book,
    heading: Text,
    icon: u8,
    width: i16,
    subtitle: bool,
}
#[derive(Default)]
struct Row {
    label: u32,
    subtitle: u32,
    heading: u32,
    icon: u32,
    icon_size: i16,
    value: u32,
}
include!(concat!(env!("OUT_DIR"), "/row.inc"));

fn record(
    screen: &str,
    path: &str,
    id: u8,
    width: i16,
    label: &[u8],
    value: &[u8],
    bits: *const u8,
) {
    let count = match screen {
        "Files" => 72,
        "Library" if id != 0 => 128,
        _ => 0,
    };
    let mask = if count == 0 {
        assert!(bits.is_null());
        &[][..]
    } else {
        assert!(!bits.is_null());
        // SAFETY: The native masks are static 24x24 and 32x32 one-bit assets.
        unsafe {
            assert_eq!(bytesAvailable(bits) as usize, count);
            std::slice::from_raw_parts(bits, count)
        }
    };
    println!("{screen} {path} {id} {width} {label:?} {value:?} {mask:02x?}");
}
fn main() {
    for (id, size) in [(0, 24), (6, 32), (255, 24), (1, 0), (5, 31), (1, 33)] {
        assert!(numbered_icon(id, size).is_null());
    }
    let legacy = std::env::args().nth(1).as_deref() == Some("legacy");
    for name in [
        "/",
        "folder/book.epub/",
        "EPUB",
        ".epub",
        "a.EpuB",
        "b.xtc",
        "b.XTCH",
        "c.TXT",
        "a.Md",
        "a.markdown",
        "a.bmp",
        "d.PNG",
        "a.JPG",
        ".jpeg",
        "a.gif",
        "é.epub.bak",
        "x",
        "update.bin",
        "é.MD",
        ".hidden.txt",
        " .txt",
        "한글.jpeg",
        "a.txt.epub",
        "a.epub.txt",
        "",
        "x.epub\0.txt",
    ] {
        if let Some(s) = CString::new(name).ok().filter(|s| !s.as_bytes().is_empty()) {
            let view = View(s.as_bytes());
            let data = s.as_ptr().cast();
            let mut width = Fonts.icon_width(view.0);
            let id = if legacy {
                // SAFETY: s pins a nonempty terminated name. Width is an immediate output.
                unsafe { oldFiles(data, &mut width) }
            } else {
                Fonts.icon(view.0).unwrap()[0]
            };
            for icons in [true, false] {
                let mut buf = [0; 512];
                let n = view.label(0, icons, &mut buf).unwrap();
                for show in [true, false] {
                    let ext = view.extension(0, show).unwrap();
                    // SAFETY: s pins the name for both synchronous draw calls.
                    unsafe {
                        record(
                            "Files",
                            "retained",
                            id,
                            width,
                            &buf[..n],
                            ext,
                            if legacy {
                                numbered_icon(id, 24)
                            } else {
                                icon_bits(data, 24)
                            },
                        );
                        record(
                            "Files",
                            "buffered",
                            id,
                            width,
                            &buf[..n],
                            ext,
                            if legacy {
                                numbered_icon(id, 24)
                            } else {
                                buffered(Wire { data })
                            },
                        );
                    }
                }
            }
        }
        let mut row = Entry {
            book: Book {
                path: Text([name.as_bytes(), &[0]].concat()),
                title: Text(format!("Title {name}\0").into_bytes()),
                author: Text(b"Author\0".to_vec()),
            },
            heading: Text(vec![0]),
            icon: 4,
            width: 32,
            subtitle: true,
        };
        for folded in [false, true] {
            if folded {
                row.book.title = Text(b"T\0".to_vec());
            }
            if legacy {
                row.icon = 0;
                row.width = 0;
                if !folded && !row.book.path.is_empty() {
                    // SAFETY: path owns the trailing NUL throughout this synchronous read.
                    row.icon = unsafe { oldLibrary(row.book.path.wire().data, &mut row.width) };
                }
            } else {
                populate(&mut row, folded, false);
            }
            let entry = row.row(3);
            let screen = if folded { "Folded" } else { "Library" };
            // SAFETY: Text owns terminated names and the icon handle points at one byte in row.
            unsafe {
                let label = CStr::from_ptr(row.text(entry.label).cast()).to_bytes();
                let id = if entry.icon == 0 {
                    0
                } else {
                    *row.text(entry.icon)
                };
                assert!(id <= 5);
                let bits = if id == 0 {
                    ptr::null()
                } else {
                    libraryBits(id)
                };
                record(
                    screen,
                    "retained",
                    id,
                    entry.icon_size,
                    label,
                    &[],
                    numbered_icon(id, 32),
                );
                record(screen, "buffered", id, entry.icon_size, label, &[], bits);
            }
        }
    }
}
