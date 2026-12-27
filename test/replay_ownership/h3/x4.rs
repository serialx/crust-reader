use super::{Rows, Wire};
use xp_display::constants::{INVALID, SSD1677_X4};
use xp_display::frame::{Frame, Source};
use xp_display::ssd1677::{Refresh, Ssd1677};
use xp_display::ultrachip::x4::{bands::Bands, Config, Kind, X4};

// C3 defaults from the pinned SDK RustPanelDriver.cpp:94-96,134-198.
const UC8179_CONFIG: Config = Config {
    psr0: 0x3f,
    psr1: 0x0a,
    pfs: 0x20,
    pll: 0,
    booster: [0x25, 0x25, 0x3c, 0x25],
    gate_scan: 2,
    ccset: 2,
    temp_full: 0x1e,
    temp_fast: 0x5a,
    cdi_active: 0x29,
    cdi_idle: 0xa9,
    cdi_fast: 0x29,
    power_save: 0x22,
    controller_height: 600,
    gate_offset: 0,
    psram: 0,
    classic: 0,
    row_reverse: 1,
    mirror: 0,
};

const UC8279_CONFIG: Config = Config {
    psr0: 0x37,
    psr1: 0x4d,
    pll: 0x0e,
    booster: [0; 4],
    cdi_active: 0x97,
    cdi_idle: 0x97,
    cdi_fast: 0xd7,
    power_save: 0,
    gate_offset: 120,
    row_reverse: 0,
    ..UC8179_CONFIG
};

pub fn ultra(name: &str, kind: Kind) {
    let config = if kind == Kind::Uc8179 {
        &UC8179_CONFIG
    } else {
        &UC8279_CONFIG
    };
    let mut panel = X4::new(800, 480, kind, 0, config);
    let mut bus = Wire::default();
    let mut rows = Rows::new(100);
    for (case, rect, fail) in [
        ("cold", None, None),
        ("fast", None, None),
        ("window", Some([40, 72, 80, 24]), None),
        ("unaligned", Some([41, 72, 80, 24]), None),
        ("window-refused", Some([40, 72, 80, 24]), Some(240)),
        ("refused", None, Some(240)),
    ] {
        bus.step(name, case);
        rows.fail_at = fail;
        let mut data = Bands {
            prepared: false,
            scratch: &mut [0; 8000],
            paint: |plane: Option<u8>, dst: &mut [u8], y, n| {
                assert_eq!(plane, None);
                dst.copy_from_slice(rows.paint(y, n)?);
                Ok(())
            },
        };
        let result = match rect {
            Some(window) => panel.display_window(&mut bus, &mut data, window, false),
            None => panel.display(&mut bus, &mut data, 2, false),
        };
        println!("result {result:?}");
        // Only a selected UC8279 window retries a failed upload as full FAST.
        let retry = kind == Kind::Uc8279 && rect.is_some();
        assert_eq!(
            result,
            if fail.is_some() && !retry {
                Err(INVALID)
            } else {
                Ok(())
            }
        );
        assert!(rows.fail_at.is_none() && !bus.selected);
    }
}

pub fn ssd1677(strips: bool) {
    let mut panel = Ssd1677::new(800, 480, SSD1677_X4, 0).unwrap();
    let mut bus = Wire::default();
    let mut rows = Rows::new(100);
    let name = if strips {
        "ssd1677-strips"
    } else {
        "ssd1677-plane"
    };
    bus.step(name, "base");
    let mut frame = Frame::streamed(&mut rows).unwrap();
    frame.set_resident();
    panel
        .begin_overlay_frame(&mut bus, &mut frame, Refresh::Fast, false)
        .unwrap();
    bus.step(name, "gray");
    for msb in [false, true] {
        rows.salt = if msb { 0x55 } else { 0x33 };
        if strips {
            for y in (0..480).step_by(80) {
                panel.gray_strip(&mut bus, msb, rows.paint(y, 80).unwrap(), y, 80);
            }
        } else {
            let mut frame = Frame::streamed(&mut rows).unwrap();
            frame.set_resident();
            panel
                .resident_gray_plane(&mut bus, &mut frame, msb)
                .unwrap();
        }
    }
    panel.gray_display(&mut bus, false, None, false);
    bus.step(name, "refused");
    rows.fail_at = Some(80);
    let mut frame = Frame::streamed(&mut rows).unwrap();
    frame.set_resident();
    assert_eq!(
        panel.resident_gray_plane(&mut bus, &mut frame, false),
        Err(INVALID)
    );
    assert!(rows.fail_at.is_none() && !bus.selected);
}
