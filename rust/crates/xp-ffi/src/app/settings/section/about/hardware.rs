// SAFETY(unsafe_code): The HAL lends a static NUL-terminated chip model in the probe result.
//! The HAL returns static identity strings and raw probe values. The row
//! bank owns all formatted strings for the lifetime of the About screen.
use core::ffi::{c_char, CStr};

#[repr(C)]
struct Probes {
    title: *const c_char,
    device: *const c_char,
    version: *const c_char,
    display: *const c_char,
    panel: *const c_char,
    model: *const c_char,
    flash_bytes: u32,
    uid: u32,
    revision: u16,
    width: u16,
    height: u16,
    controller: u8,
    touch: u8,
    mac: [u8; 6],
    frontlight: bool,
    rtc: bool,
    tilt: bool,
    picco: bool,
    eego: bool,
    uid_valid: bool,
}

unsafe extern "C" {
    safe fn xp_settings_hardware() -> Probes;
}

#[derive(Default)]
pub(super) struct Hardware {
    pub title: *const c_char,
    pub device: *const c_char,
    pub version: *const c_char,
    pub display: *const c_char,
    pub panel: *const c_char,
    pub touch: *const c_char,
    pub chip: [u8; 32],
    pub flash: [u8; 16],
    pub resolution: [u8; 16],
    pub mac: [u8; 18],
    pub uid: [u8; 12],
    pub frontlight: bool,
    pub rtc: bool,
    pub tilt: bool,
}

// BoardConfig::DisplayController skips 1. These are chip part numbers.
const DISPLAY: [&CStr; 9] = [
    c"SSD1677",
    c"?",
    c"UC8253",
    c"ED2208",
    c"LovyanGFX EPD",
    c"IT8951",
    c"UC8279",
    c"UC8179",
    c"UC8279C",
];
const TOUCH: [&CStr; 8] = [
    c"No", c"CHSC6X", c"GT911", c"FT5x06", c"FT6336U", c"GSLX680", c"CST816S", c"TMA525C",
];

fn decimal(out: &mut [u8], mut value: u32) -> usize {
    let mut digits = [0; 10];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let len = out.len().min(digits.len() - start);
    out[..len].copy_from_slice(&digits[start..start + len]);
    len
}

impl Hardware {
    // Called once, on a zeroed bank. Leave the last byte of each label NUL.
    pub(super) fn sample(&mut self) {
        let p = xp_settings_hardware();
        self.title = p.title;
        self.device = p.device;
        self.version = p.version;
        self.display = if p.display.is_null() {
            DISPLAY
                .get(usize::from(p.controller))
                .unwrap_or(&c"?")
                .as_ptr()
        } else {
            p.display
        };
        self.panel = if p.picco && p.panel.is_null() {
            c"Unknown".as_ptr()
        } else {
            p.panel
        };
        self.touch = TOUCH.get(usize::from(p.touch)).unwrap_or(&c"?").as_ptr();
        self.frontlight = p.frontlight;
        self.rtc = p.rtc;
        self.tilt = p.tilt;
        if p.eego {
            if p.uid_valid {
                decimal(&mut self.uid, p.uid);
            } else {
                self.uid[..6].copy_from_slice(b"Error.");
            }
        }
        // SAFETY: ESP.getChipModel returns a static terminated string.
        let model = unsafe { CStr::from_ptr(p.model) }.to_bytes();
        let mut chip = self.chip[..31].iter_mut();
        for (byte, out) in model.iter().chain(b" rev ").zip(chip.by_ref()) {
            *out = *byte;
        }
        decimal(chip.into_slice(), u32::from(p.revision));
        let n = decimal(&mut self.flash, p.flash_bytes >> 20);
        self.flash[n..n + 3].copy_from_slice(b" MB");
        let n = decimal(&mut self.resolution, p.width.into());
        self.resolution[n] = b'x';
        decimal(&mut self.resolution[n + 1..], p.height.into());
        const HEX: &[u8] = b"0123456789ABCDEF";
        for (chunk, byte) in self.mac.chunks_exact_mut(3).zip(p.mac) {
            chunk[0] = HEX[usize::from(byte >> 4)];
            chunk[1] = HEX[usize::from(byte & 15)];
            chunk[2] = b':';
        }
        self.mac[17] = 0;
    }
}
