//! Sample boot hardware once. Complete the loading popup before reading the FAT.
//! These values and strings stay in the row bank until presentation teardown.
use super::*;
use xp_ui::settings::menu::storage;

#[repr(C)]
struct Hardware {
    title: *const c_char,
    device: *const c_char,
    version: *const c_char,
    display: *const c_char,
    panel: *const c_char,
    touch: *const c_char,
    chip: [c_char; 32],
    flash: [c_char; 16],
    resolution: [c_char; 16],
    mac: [c_char; 18],
    uid: [c_char; 12],
    frontlight: bool,
    rtc: bool,
    tilt: bool,
}
pub(super) struct About {
    hardware: Hardware,
    total: [u8; 24],
    used: [u8; 24],
    free: [u8; 24],
}
extern "C" {
    fn xp_settings_hardware(out: *mut Hardware);
    fn xp_settings_sd_usage(total: *mut u64, used: *mut u64) -> bool;
}

#[inline(never)]
pub(super) unsafe fn enter(editor: &Editor, bank: &mut rows::Bank) -> bool {
    if bank.about.try_reserve_exact(1).is_err() {
        return false;
    }
    let p = bank.about.as_mut_ptr();
    p.write_bytes(0, 1);
    xp_settings_hardware(ptr::addr_of_mut!((*p).hardware));
    bank.about.set_len(1);
    let h = &(*p).hardware;
    let count = 14 + usize::from(!h.panel.is_null()) + usize::from(h.uid[0] != 0);
    let Some(rows) = bank.fixed(count) else {
        return false;
    };
    {
        let _guard = editor.app.render_lock();
        let r = editor.app.resources;
        r.popup_draw(r.translate(STR_LOADING_POPUP));
    }
    let (mut total, mut used) = (0, 0);
    let ok = xp_settings_sd_usage(&mut total, &mut used);
    (*p).total = storage(total);
    let (used, free) = if ok {
        (*p).used = storage(used);
        (*p).free = storage(total.saturating_sub(used));
        ((*p).used.as_ptr().cast(), (*p).free.as_ptr().cast())
    } else {
        (c"Error.".as_ptr(), c"Error.".as_ptr())
    };
    let mut items = rows.iter_mut();
    let mut add = |label: &'static CStr, value| {
        let row = items.next().unwrap();
        row.label = label.as_ptr();
        row.value = value;
    };
    let yes = |v| if v { c"Yes".as_ptr() } else { c"No".as_ptr() };
    // Support reads About screenshots in every UI language.
    add(c"Device", h.device);
    add(c"Firmware", h.version);
    add(c"Chip", h.chip.as_ptr());
    add(c"Flash", h.flash.as_ptr());
    add(c"SD Size", (*p).total.as_ptr().cast());
    add(c"SD Used", used);
    add(c"SD Free", free);
    add(c"Display Controller", h.display);
    if !h.panel.is_null() {
        add(c"Display Panel", h.panel);
    }
    add(c"Resolution", h.resolution.as_ptr());
    add(c"Touch", h.touch);
    add(c"Frontlight", yes(h.frontlight));
    add(c"RTC", yes(h.rtc));
    add(c"Tilt Sensor (IMU)", yes(h.tilt));
    add(c"MAC Address", h.mac.as_ptr());
    if h.uid[0] != 0 {
        add(c"UID", h.uid.as_ptr());
    }
    bank.paint.get_mut().list.title = h.title;
    true
}
