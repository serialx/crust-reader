// SAFETY(unsafe_code): Only host fixtures use this C ABI. Each span is borrowed
// for the call, and the observer excludes mutation until its views expire.
#[no_mangle]
pub extern "C" fn xp_recent_prune() -> bool {
    prune_missing()
}
#[no_mangle]
pub extern "C" fn xp_recent_save() -> bool {
    save_current()
}

/// # Safety
/// The four spans are readable through return and independent of live rows.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_add(path: Bytes, title: Bytes, author: Bytes, cover: Bytes) {
    add([slice(path), slice(title), slice(author), slice(cover)])
}
/// # Safety
/// The path is readable through return and independent of live rows.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_remove(path: Bytes) -> bool {
    remove(slice(path))
}
/// # Safety
/// A non-null output accepts four spans. The caller excludes mutations
/// until it has finished using all returned views.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_at(index: usize, out: *mut Bytes) -> usize {
    with_rows(|rows| {
        if let Some(row) = rows.get(index) {
            if !out.is_null() {
                for i in 0..4 {
                    out.add(i).write(bytes(row.get(i)));
                }
            }
        }
        rows.len()
    })
}

#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_read(json: &JsonOps) -> bool {
    let Ok(next) = parse(json) else { return false };
    with_rows(|rows| *rows = next);
    true
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_emit(json: &JsonOps) {
    with_rows(|rows| emit(json, rows));
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_update(
    path: Bytes,
    title: Bytes,
    author: Bytes,
    cover: Bytes,
) {
    update([slice(path), slice(title), slice(author), slice(cover)])
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_move(from: Bytes, to: Bytes, old: Bytes, new: Bytes) {
    update_path(slice(from), slice(to), slice(old), slice(new))
}
