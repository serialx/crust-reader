// Crash and keyboard use the command rectangle, no subtitle and no saved cut.
#[no_mangle]
unsafe extern "C" fn xp_native_header_measure(
    facts: &mut Measured,
    title: *const i8,
    trailing: *const i8,
    percent: *const i8,
    _: *const i8,
    theme_rect: bool,
    _: Rect,
) {
    assert!(!theme_rect && trailing.is_null());
    event(format_args!(
        "header {} {}",
        CStr::from_ptr(title).to_str().unwrap(),
        CStr::from_ptr(percent).to_str().unwrap()
    ));
    facts.rect = Rect {
        x: 0,
        y: 0,
        w: 528,
        h: 84,
    };
    facts.line = 20;
    facts.label_line = 16;
    facts.touch = true;
}

pub fn xp_native_header_actions(
    back: Rect,
    search: Rect,
    refresh: Rect,
    library: bool,
    record: bool,
) {
    assert_eq!((search.w, refresh.w, library, record), (0, 0, false, false));
    event(format_args!("back{}", u8::from(back.w > 0)));
}
