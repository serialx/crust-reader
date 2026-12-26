/// ListBandPresentation::Popup.
#[repr(C)]
struct Entry {
    message: *const u8,
    value: i16,
    kind: u8,
}
/// How the viewer records one label.
#[repr(C)]
struct Recording {
    entry: *const Entry,
    budget: u32,
    generation: *mut u32,
    /// A recorded scene is below, not an image or a white page.
    list: bool,
}

/// Record one label above a picture of the viewer. Null means that the plan or a font was refused.
#[no_mangle]
unsafe extern "C" fn xp_popup_record(request: *const Recording) -> *mut Plan {
    let request = &*request;
    let entry = &*request.entry;
    let Some(app) = crate::app::app() else {
        return ptr::null_mut();
    };
    const MESSAGE: u8 = 1;
    let page = target();
    let mut partial = false;
    record::popup(
        &page,
        request.budget as usize,
        &record::Below {
            font: ui_font(),
            keep_list: false,
            header: request.list.then_some(c"0"),
        },
        &mut *request.generation,
        &mut partial,
        |message| super::list::log_failure(message),
        &mut |plan| {
            if entry.kind == MESSAGE {
                popup::label(app, entry.message, entry.value, plan)
            }
        },
    )
    .map_or(ptr::null_mut(), Box::into_raw)
}
