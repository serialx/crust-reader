// SAFETY(unsafe_code): The test links the recording C++ Wi-Fi and frontlight probes.
use std::cell::Cell;
use std::io::{self, BufRead, Write};
thread_local! {static SAMPLE: Cell<u8> = const {Cell::new(0)};}
struct Record;
fn record() -> Record {
    Record
}
impl Record {
    fn get(&self, _: u16) -> u8 {
        SAMPLE.get()
    }
}
#[allow(non_upper_case_globals)]
mod at {
    pub const slideSwitchAction: u16 = 429;
}
unsafe extern "C" {
    safe fn set_sample(n: u32);
    safe fn counts() -> u32;
    safe fn xp_settings_wifi_active() -> bool;
    safe fn xp_settings_disconnect();
}
include!("leaves.inc");
fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout());
    for n in 0..512 {
        SAMPLE.set(n as u8);
        set_sample(n);
        xp_panel_log(true);
        let owner = switch();
        let radio = disconnect();
        xp_panel_set_warmth((n % 101) as u8);
        xp_panel_promote();
        writeln!(
            out,
            "{}{}{} {} {} {} {} {} {} {}",
            (owner == Switch::Light) as u8,
            (owner == Switch::Night) as u8,
            (owner == Switch::Touch) as u8,
            radio as u8,
            xp_panel_has_warmth() as u8,
            xp_panel_has_touch() as u8,
            xp_panel_orientation(),
            xp_panel_brightness(),
            xp_panel_warmth(),
            counts()
        )?;
    }
    for line in io::stdin().lock().lines() {
        let mut template = line?;
        template.push('\n');
        for v in 0..=255 {
            let mut label = [0; 32];
            format_number(&mut label, template.as_bytes(), v);
            out.write_all(
                std::ffi::CStr::from_bytes_until_nul(&label)
                    .unwrap()
                    .to_bytes(),
            )?;
            writeln!(out)?;
        }
    }
    Ok(())
}
