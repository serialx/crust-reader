// SAFETY(unsafe_code): The C++ fixture supplies static C strings for the selected board.
#[path = "../../rust/crates/xp-ffi/src/app/settings/section/about/hardware.rs"]
mod hardware;
use std::ffi::CStr;
unsafe extern "C" {
    safe fn selectSample(n: u32);
}

fn main() {
    for n in 0..512 {
        selectSample(n);
        let mut h = hardware::Hardware::default();
        h.sample();
        for p in [h.title, h.device, h.version, h.display, h.panel, h.touch] {
            // SAFETY: the HAL fixture returns static C strings or a null panel.
            let text = if p.is_null() {
                c""
            } else {
                unsafe { CStr::from_ptr(p) }
            };
            print!("{}|", text.to_str().unwrap());
        }
        for bytes in [&h.chip[..], &h.flash, &h.resolution, &h.mac, &h.uid] {
            print!(
                "{}|",
                CStr::from_bytes_until_nul(bytes).unwrap().to_str().unwrap()
            );
        }
        println!("{}{}{}", h.frontlight as u8, h.rtc as u8, h.tilt as u8);
    }
}
