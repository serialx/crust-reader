//! Exercise the shipping window with deterministic index reads. Index codecs
//! and physical file failures have separate coverage in library_oracle.
use super::abi;
use crate::settings::Bytes;
use core::{ffi::c_void, ptr, slice};
use xp_core::library::format::Header;

#[derive(Default)]
struct Index {
    header: Header,
    file: *mut c_void,
    failed: bool,
}
mod recent {
    use super::Bytes;
    pub const LIMIT: usize = 10;
    pub unsafe fn xp_recent_at(i: usize, out: *mut Bytes) -> usize {
        if i == 0 && !out.is_null() {
            for (n, b) in [b"/Apple.epub".as_slice(), b"Apple", b"Zoe Adams", b""]
                .iter()
                .enumerate()
            {
                out.add(n).write(Bytes {
                    data: b.as_ptr(),
                    len: b.len(),
                });
            }
        }
        1
    }
}
unsafe fn xp_library_list_pins(_: &mut Index, rows: *mut u16, count: &mut u8) -> bool {
    *rows = 2;
    *count = 1;
    true
}
unsafe fn xp_library_list_filter(
    _: &mut Index,
    _: u8,
    _: *mut u8,
    _: usize,
    out: *mut u16,
    _: *mut c_void,
    _: bool,
) -> i32 {
    *out = 2;
    1
}
use crate::app::{resources::Text, row_presenter};
use core::{ffi::CStr, mem};
use xp_core::i18n::ids::*;
use xp_ui::home::library::{self, Facts, State};

mod rows {
    include!("session/rows.rs");
}

fn label(_: u16) -> abi::Text {
    abi::Text::from_terminated(b"Unknown\0")
}
struct Physical {
    close: unsafe fn(*mut c_void, u8),
    icon: unsafe fn(*const u8, *mut i16) -> u8,
}
fn physical() -> Physical {
    Physical {
        close: |_, _| {},
        icon: |_, width| {
            unsafe { *width = 32 };
            4
        },
    }
}

#[derive(Default)]
struct Reads {
    calls: Vec<(u16, u8)>,
    failed: bool,
}

unsafe fn xp_library_list_row(
    index: &mut Index,
    _: u8,
    row: u16,
    op: u8,
    title: *mut c_void,
    author: *mut c_void,
    name: *mut c_void,
) -> u32 {
    let log = &mut *index.file.cast::<Reads>();
    log.calls.push((row, op));
    if log.failed {
        index.failed = true;
        return 0;
    }
    let (book, writer, letter) = [
        ("Apple", "Zoe Adams", 'a'),
        ("Apricot", "Zoe Adams", 'a'),
        ("Berry", "Eve Brown", 'b'),
    ][row as usize];
    if op == 3 {
        return letter as u32;
    }
    assert!(op <= 1);
    for (ptr, text) in [(title, book), (author, writer), (name, "book.epub")] {
        if !ptr.is_null() {
            (*ptr.cast::<Text>()).assign(text.as_bytes()).unwrap();
        }
    }
    1
}

fn fixture(log: &mut Reads) -> rows::Shelf {
    let mut shelf = rows::Shelf::default();
    shelf.index.file = ptr::from_mut(log).cast();
    shelf.index.header.books = 3;
    shelf
}

#[test]
fn window_is_bounded_and_a_reused_handle_loses_the_old_cut() {
    let mut log = Reads::default();
    let mut shelf = fixture(&mut log);
    let mut rows = Vec::new();
    let mut cuts = row_presenter::Cuts::read(Some(1), &[]);
    let state = State::default();
    assert_eq!(
        shelf.window(&state, 0, 1, &mut rows, &mut cuts, false),
        Ok(1)
    );
    cuts.measure(1, (1, 0), 200, Some(1), || Ok((40, Some((2, 2)))))
        .unwrap();
    assert!(cuts.has(1));
    assert_eq!(
        shelf.window(&state, 2, 30, &mut rows, &mut cuts, false),
        Ok(1)
    );
    assert_eq!(log.calls, [(0, 0), (2, 0)]);
    assert_eq!(rows.len(), 1);
    assert!(!cuts.has(1));
    assert_eq!(
        unsafe { CStr::from_ptr(rows[0].text(1).cast()) }.to_bytes(),
        b"Berry"
    );
    assert_eq!(rows[0].row(0).icon_size, 32);
}

#[test]
fn replay_reads_strictly_and_reconstructs_group_starts() {
    for sort in [2, 4] {
        let mut log = Reads::default();
        let mut shelf = fixture(&mut log);
        let mut state = State {
            sort,
            active_tab: sort / 2,
            ..Default::default()
        };
        assert!(shelf.groups(&state, true));
        assert_eq!(shelf.groups, [0, 2]);
        state.collapse(1);
        let mut rows = Vec::new();
        let mut cuts = row_presenter::Cuts::default();
        log.calls.clear();
        assert_eq!(
            shelf.window(&state, 1, 2, &mut rows, &mut cuts, true),
            Ok(1)
        );
        assert_eq!(log.calls[0], (2, 1));
        let title = unsafe { CStr::from_ptr(rows[0].text(1).cast()) };
        assert_eq!(
            title.to_str().unwrap(),
            if sort == 2 { "B" } else { "Brown, Eve" }
        );
        log.failed = true;
        assert!(shelf
            .window(&state, 1, 2, &mut rows, &mut cuts, true)
            .is_err());
        shelf.close();
        assert_eq!(shelf.count(), 0);
    }
}

#[test]
fn pinned_overlap_is_hidden_and_search_uses_only_filtered_rows() {
    let mut log = Reads::default();
    let mut shelf = fixture(&mut log);
    let mut state = State::default();
    assert!(shelf.resolve(&state));
    assert_eq!(shelf.facts(&state).count, 3);
    let mut rows = Vec::new();
    let mut cuts = row_presenter::Cuts::default();
    assert_eq!(
        shelf.window(&state, 0, 2, &mut rows, &mut cuts, false),
        Ok(2)
    );
    assert_eq!(log.calls, [(1, 0)]);
    shelf.query.assign(b"Berry").unwrap();
    shelf.filter(&mut state);
    assert_eq!(shelf.facts(&state).count, 1);
    assert_eq!(
        shelf.window(&state, 0, 2, &mut rows, &mut cuts, false),
        Ok(1)
    );
    assert_eq!(log.calls, [(1, 0), (2, 0)]);
}
