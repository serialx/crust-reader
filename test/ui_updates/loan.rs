// SAFETY(unsafe_code): The host visitor uses the borrowed bank synchronously while the renderer holds its lock and releases it after replay.
// The renderer consumes a borrowed bank. Keep the real Rust replay and drop
// order, replacing the list painter alone with the synchronous test visitor.
use std::mem::MaybeUninit;
use xp_ui::ffi::Buffer;
type Raw = *mut core::ffi::c_void;
type Use = unsafe extern "C" fn(Raw, Raw, *const Buffer) -> bool;
struct Lock(Raw);
extern "C" {
    fn xp_update_lock(canvas: Raw);
    fn xp_update_unlock(canvas: Raw);

    fn xp_update_loan(canvas: Raw, bank: *mut Buffer, replay: bool) -> Raw;
}
unsafe fn deliver(
    canvas: Raw,
    record: Raw,
    bank: MaybeUninit<Buffer>,
    visit: Use,
    _: Raw,
    _: Raw,
    _: bool,
) -> bool {
    !record.is_null() && visit(canvas, record, bank.as_ptr())
}

struct Screen {
    canvas: Raw,
}
#[no_mangle]
unsafe extern "C" fn setup(canvas: Raw) {
    let mut c = Content::new([c"Getting".as_ptr(); 45]);
    c.catalogue.strings.extend_from_slice(b"Public\0");
    c.catalogue.families.push(manifest::Family::default());
    let p = &mut c.view.painting;
    p.kind = FONTS;
    p.phase = font::PROGRESS;
    p.family_index = 0;
    p.file_index = 1;
    p.file_count = 3;
    canvas.cast::<Content>().write(c);
}
#[no_mangle]
unsafe extern "C" fn label(canvas: Raw, id: u32) -> *const c_char {
    (*canvas.cast::<Content>()).view.text(id)
}
#[no_mangle]
unsafe extern "C" fn installed(canvas: Raw) -> bool {
    (*canvas.cast::<Content>()).catalogue.families.as_slice()[0].installed
}
#[no_mangle]
extern "C" fn install(canvas: Raw) {
    Screen { canvas }.status(0, true);
}
#[no_mangle]
unsafe extern "C" fn finish(canvas: Raw) {
    ptr::drop_in_place(canvas.cast::<Content>());
}
