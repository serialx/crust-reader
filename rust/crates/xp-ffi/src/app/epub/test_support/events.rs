use super::super::{abi::XpEpubSessionEvent, app_abi::Text as XpAppText, events};

#[no_mangle]
pub(super) unsafe extern "C" fn xp_test_sleep_connect() -> bool {
    crate::plugin::drain::wants_connect()
}

#[no_mangle]
pub(super) unsafe extern "C" fn xp_test_sleep_drain() {
    crate::plugin::drain::before_sleep();
}

// Calls the feature-independent shipping payload and resource implementation.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_epub_test_events(
    ports: *const events::Ports,
    kind: u8,
    path: XpAppText,
    document: XpAppText,
    event: *const XpEpubSessionEvent,
    percent: i32,
    end_percent: i32,
) {
    match kind {
        0 => events::open(&*ports, path),
        1 => events::session(&*ports, path, document, &*event),
        2 => events::exit(&*ports, path, percent, end_percent),
        3 => events::sleep(&*ports, Some((path, percent, end_percent))),
        4 => events::sleep(&*ports, None),
        _ => panic!("unexpected fixture event"),
    }
}
