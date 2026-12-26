// SAFETY(unsafe_code): OptionPopup calls these exported C entry points with integer and Boolean values.
//! C++ OptionPopup owns the SDK table and the retained selection callback.
use xp_ui::utility::options::{self, Decision};

#[no_mangle]
pub extern "C" fn xp_option_buttons(
    selected: i32,
    count: i32,
    previous: bool,
    next: bool,
    confirm: bool,
    back: bool,
) -> Decision {
    options::buttons(selected, count, previous, next, confirm, back)
}

#[no_mangle]
pub extern "C" fn xp_option_touch(
    selected: i32,
    ready: bool,
    release: bool,
    inside_screen: bool,
    option: i32,
    chrome: bool,
    pressed: i32,
) -> Decision {
    options::touch(
        selected,
        ready,
        release,
        inside_screen,
        option,
        chrome,
        pressed,
    )
}

#[no_mangle]
pub extern "C" fn xp_option_window(
    first: i32,
    selected: i32,
    visible: i32,
    count: i32,
    follow: bool,
    scroll: i32,
) -> i32 {
    options::window(first, selected, visible, count, follow, scroll)
}
