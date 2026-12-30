"""Exercise the shipping slot check without a second link of the X3 application."""
from pathlib import Path
import subprocess
import tempfile

SRC = Path(__file__).resolve().parents[2] / "rust/crates/xp-ffi/src"


def shipping_checks():
    lib = (SRC / "lib.rs").read_text()
    owner = (SRC / "app/epub/children/displayed.rs").read_text()
    start = lib.index("const fn fits<")
    guards = lib[start:lib.index("mod app;", start)]
    install = owner[owner.index("unsafe fn install("):owner.index("unsafe fn settle(")]
    if install.index("let slot = slot.checked();") > install.index("layered::prepare("):
        raise AssertionError("check the actual slot before recording")
    start = owner.index("pub(in crate::app) struct Slot {")
    end = owner.index("\n}", owner.index("impl Slot {", start)) + 2
    return guards, owner[start:end]


def source():
    guards, checks = shipping_checks()
    # Same size and alignment as the measured shipping X3 Record on macOS.
    return guards + """
mod app {
    type Raw = *mut core::ffi::c_void;
    type Record = [u64; 15];
""" + checks + """
    pub fn probe() {
        let mut wide = core::mem::MaybeUninit::<Record>::uninit();
        assert_eq!(slot(&raw mut wide).checked(), wide.as_mut_ptr().cast());
        let mut narrow = [0u32; 18];
        slot(&raw mut narrow).checked();
    }
}
fn main() { app::probe(); }
"""


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        probe = Path(work) / "slot"
        subprocess.run(["rustc", "--edition=2021", "--cfg", "crust_shipping", "-", "-o", probe],
                       input=source(), text=True, check=True)
        result = subprocess.run([probe], text=True, stderr=subprocess.PIPE)
        expected = "unserved epub.children.displayed: record 120/8 exceeds slot 72/4"
        if result.returncode != 86 or result.stderr.strip() != expected:
            raise AssertionError((result.returncode, result.stderr))
        print(expected)
