"""Link the shipping Rust sampler to deterministic HAL calls and the frozen parent."""
from pathlib import Path
import subprocess
import tempfile

here = Path(__file__).resolve().parent
root = here.parents[1]
crates = root / "rust/crates"
reader = crates / "xp-ffi/src/app/epub"
facts = (crates / "xp-ui/src/reader/status.rs").read_text().split("impl Facts {")[0]
phase = (reader / "abi.rs").read_text().split("pub enum StatusPhase {")[1].split("}")[0]
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)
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
    use abi::*;
    use crate::reader::status::Facts;
    extern "C" { fn layout(out: *mut Facts, phase: StatusPhase); }
    extern "C" fn unused(_: *mut i32) { unreachable!() }
    #[no_mangle]
    unsafe extern "C" fn sample(out: *mut Facts, phase: StatusPhase) {
        let leaves = XpEpubLeaves { status_facts: layout, render_margins: unused };
        leaves.sample_status_facts(out, phase);
    }
}
'''.replace("FACTS", facts).replace("PHASE", phase).replace("MODULE", str(reader / "readings.rs")))
    archive = path / "sample.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "--cfg",
                    'feature="display-uc8253"', str(source), "-o", str(archive)], check=True)
    subprocess.run(["c++", "-std=c++20", "-I" + str(crates / "xp-ffi/include"),
                    str(here / "status_readings.cpp"), str(archive), "-o", str(path / "check")], check=True)
    subprocess.run([str(path / "check")], check=True)
