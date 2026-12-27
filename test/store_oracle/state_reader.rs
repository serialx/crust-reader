// SAFETY(unsafe_code): The disposable host links the shipping reader save.
use crate::settings::save;

struct XpEpubLeaves;

mod log {
    unsafe extern "C" {
        safe fn oracle_reader_error();
    }
    pub(super) fn with_tail(
        _: &super::XpEpubLeaves,
        level: u8,
        tag: &[u8],
        message: core::fmt::Arguments<'_>,
        tail: &[&[u8]],
    ) {
        assert!(level == 1 && tag == b"PERSIST" && message.as_str() == Some("Failed to write "));
        assert!(tail == [b"/.crosspoint/state.json".as_slice()]);
        oracle_reader_error();
    }
}

#[no_mangle]
extern "C" fn oracle_reader_save() {
    save_state(&XpEpubLeaves)
}
