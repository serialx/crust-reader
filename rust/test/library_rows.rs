// SAFETY(unsafe_code): ListDataTest lends its HalFile, five std::strings and fixed replay output for this call.
use super::*;

extern "C" {
    fn xp_test_list_snapshot(metadata: bool);
    fn xp_test_list_close(file: *mut c_void) -> bool;
}

pub(super) unsafe fn resize(output: *mut c_void, n: usize, fixed: bool) -> *mut u8 {
    if fixed {
        let p = output.cast::<u8>();
        *p.add(n) = 0;
        p
    } else {
        (XP_LIBRARY_STORAGE.resize.unwrap())(output, n)
    }
}

/// The C++ fixture checks file effects, strings and the snapshot after this
/// Rust scenario has exercised both entry and replay. No test dispatch table.
/// # Safety
/// file is an exclusive HalFile. The strings are live and distinct. The
/// replay output holds three non-overlapping 256 byte buffers.
#[no_mangle]
unsafe extern "C" fn xp_test_library_rows(
    metadata: bool,
    file: *mut c_void,
    title: *mut c_void,
    author: *mut c_void,
    name: *mut c_void,
    book: *mut c_void,
    scratch: *mut c_void,
    replay: &mut [[u8; 256]; 3],
) -> bool {
    let mut index = Index::default();
    let mut refusal = 0;
    let mut stats = Stats::default();
    if xp_library_list_open(&mut index, file, true, metadata, &mut refusal)
        || !xp_library_rebuild(&mut stats, metadata)
    {
        return false;
    }
    xp_test_list_snapshot(metadata);
    if !xp_library_list_open(&mut index, file, true, metadata, &mut refusal)
        || xp_library_list_row(&mut index, 2, 0, 0, title, author, name) == 0
        || xp_library_list_row(&mut index, 1, 0, 2, book, ptr::null_mut(), ptr::null_mut()) == 0
    {
        return false;
    }
    let mut query = *b"ONE";
    let mut rows = [0; recent::LIMIT];
    let [t, a, f] = replay;
    if xp_library_list_filter(
        &mut index,
        2,
        query.as_mut_ptr(),
        query.len(),
        rows.as_mut_ptr(),
        scratch,
        false,
    ) != i32::from(metadata)
        || xp_library_list_row(
            &mut index,
            2,
            0,
            1,
            t.as_mut_ptr().cast(),
            a.as_mut_ptr().cast(),
            f.as_mut_ptr().cast(),
        ) == 0
    {
        return false;
    }
    let path = c"/Shelf/A.epub";
    recent::add([path.to_bytes(), b"Book", b"Author", b""]);
    let mut count = 0;
    if !xp_library_list_pins(&mut index, &mut rows, &mut count)
        || count != 1
        || rows[0] != 0
        || !xp_library_list_remove(
            abi::Text::from_terminated(path.to_bytes_with_nul()),
            ptr::null_mut(),
            abi::Text::from_bytes(b""),
        )
    {
        return false;
    }
    xp_test_list_close(file);
    if xp_library_list_open(&mut index, file, true, !metadata, &mut refusal) {
        return false;
    }
    xp_test_list_close(file);
    crate::library::builder::mark_dirty();
    if xp_library_list_open(&mut index, file, true, metadata, &mut refusal)
        || xp_test_list_close(file)
        || !xp_library_list_open(&mut index, file, false, !metadata, &mut refusal)
    {
        return false;
    }
    xp_test_list_close(file);
    xp_library_rebuild(&mut stats, metadata)
}
