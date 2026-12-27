"""Link the shipping Rust sampler to deterministic HAL calls and the frozen parent."""
from pathlib import Path
import subprocess
import tempfile
import sys

here = Path(__file__).resolve().parent
root = here.parents[1]
crates = root / "rust/crates"
reader = crates / "xp-ffi/src/app/epub"
facts = (crates / "xp-ui/src/reader/status.rs").read_text().split("impl Facts {")[0]
phase = (reader / "abi.rs").read_text().split("pub enum StatusPhase {")[1].split("}")[0]
sys.path.insert(0, str(root / "test/reader_lifecycle"))
from extract import definition

# Exercise the caller as well as the generic sampler. Bypassing the reader
# wrapper previously produced a zero battery only in the definition header.
page = (reader / "children/definition_bands.rs").read_text()
transfer = definition((reader / "children/lookup_bands.rs").read_text(), "unsafe fn transfer(")
hardware = (root / "src/activities/reader/RustEpubResources.cpp").read_text()
header = definition(page, "pub(super) unsafe fn sample(&mut self, leaves: &XpEpubLeaves")
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)
    signatures = ("bool xp_reader_format_clock(", "uint16_t xp_reader_battery(", "bool xp_reader_charging(")
    wrappers = [definition(hardware, 'extern "C" ' + signature) for signature in signatures]
    (path / "reader_hal.inc").write_text("\n".join(wrappers))
    # Exercise the two distinct publication points. Back is set even if
    # preparation fails. The scene is published only in the transfer commit.
    prepare = definition(page, "unsafe fn prepare_input(")
    start = prepare.index("let measured = native.prepare")
    measure = prepare[start:prepare.index("if body.data.is_null()", start)]
    present = definition(page, "unsafe fn present_page(")
    commit = present[present.index("transfer("):present.index("let sample = Sample")]
    (path / "measured.rs").write_text("{\n" + measure + "}\n")
    (path / "commit.rs").write_text("{\n" + commit.replace("&mut frame,", "frame,") + "}\n")
    (path / "transfer.rs").write_text(transfer)
    (path / "definition_events.rs").write_text((here / "definition_events.rs").read_text())
    source = path / "sample.rs"
    source.write_text('''
#![allow(unused, dead_code)]
extern crate self as xp_ui;
pub mod reader { pub mod status { FACTS } }
mod app {
    mod abi {
        use crate::reader::status::Facts;
        #[repr(u8)]
        #[derive(Clone, Copy)]
        pub enum StatusPhase { PHASE }
        pub struct XpEpubLeaves {
            pub status_facts: unsafe extern "C" fn(*mut Facts, StatusPhase),
            pub render_margins: unsafe extern "C" fn(*mut i32),
        }
    }
    #[path = "MODULE"] mod readings;
    pub mod epub {
        pub mod abi { pub use super::super::abi::StatusPhase; }
        pub mod band_geometry {
            pub struct BandGeometry { pub width: usize, pub stride: usize }
            impl BandGeometry {
                pub fn current() -> Self { Self { width: 528, stride: 66 } }
                pub fn first(&self) -> usize { 0 }
                pub fn first_rows(&self) -> usize { super::super::ROWS }
            }
        }
        pub mod render_resources { pub mod renderer { pub fn source_lost() -> ! { unreachable!() } } }
    }
    use abi::*;
    include!("definition_events.rs");
    struct Style { clock: bool, twelve_hour: bool }
    struct Header { style: Style, percent: u16, charging: bool, clock: [u8; 9], paints: usize }
    impl Header {
        HEADER_METHOD
        fn raster_sample(&mut self, _: &XpEpubLeaves, _: &Buffer) { self.paints += 1; }
    }
    #[no_mangle]
    unsafe extern "C" fn definition_status(out: &mut Facts) {
        let leaves = XpEpubLeaves { status_facts: layout, render_margins: unused };
        let mut h = Header { style: Style { clock: out.clock_mode != 0, twelve_hour: out.clock_12h != 0 },
                             percent: 0, charging: false, clock: [0; 9], paints: 0 };
        h.sample(&leaves, &Buffer);
        assert_eq!(h.paints, 1);
        out.battery_percent = h.percent;
        out.charging = h.charging.into();
        out.clock = h.clock;
    }
    use crate::reader::status::Facts;
    extern "C" { fn layout(out: *mut Facts, phase: StatusPhase); }
    extern "C" fn unused(_: *mut i32) { unreachable!() }
    #[no_mangle]
    unsafe extern "C" fn sample(out: *mut Facts, phase: StatusPhase) {
        let leaves = XpEpubLeaves { status_facts: layout, render_margins: unused };
        leaves.sample_status_facts(out, phase);
    }
}
'''.replace("HEADER_METHOD", header).replace("FACTS", facts).replace("PHASE", phase).replace("MODULE", str(reader / "readings.rs")))
    archive = path / "sample.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "--cfg",
                    'feature="display-uc8253"', str(source), "-o", str(archive)], check=True)
    subprocess.run(["c++", "-std=c++20", "-I" + str(path), "-I" + str(crates / "xp-ffi/include"),
                    str(here / "status_readings.cpp"), str(archive), "-o", str(path / "check")], check=True)
    subprocess.run([str(path / "check")], check=True)
