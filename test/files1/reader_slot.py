"""A Reader list can publish a wide record yet withdraw the old theme address.

Compile the shipping frame, its choice of storage and the guard. Observe the
addresses at the popup and withdrawal boundaries, without linking the app.
"""
from pathlib import Path
import subprocess
import tempfile

from slot import SRC, shipping_checks

CHILDREN = SRC / "app/epub/children"


def source():
    guards, checks = shipping_checks()
    owned = (CHILDREN / "owned.rs").read_text()
    frame = owned[owned.index("pub(super) struct ListFrame {"):owned.index("pub(super) struct MenuPublication {")]
    listing = (CHILDREN / "list.rs").read_text()
    start = listing.index("            };", listing.index("let labels = Labels {")) + len("            };")
    publish = listing[start:listing.index("let commands =", start)]
    end = (CHILDREN / "end.rs").read_text()
    foreign = next(line for line in end.splitlines() if "let slot = displayed::slot(" in line)

    # On the parent the guard exits before comparison. A missing field must
    # never make a successful publication on some other backing pass.
    expected = "frame.shown.as_ptr().cast()" if " shown:" in frame else "ptr::null()"
    # Only the two borrowed types need the measured X3 sizes and alignments.
    # The frame stays in its original allocation, also when the box moves.
    return guards + """
mod app {
    use core::{ffi::c_void, ptr::{self, NonNull}};
    use core::sync::atomic::{AtomicPtr, Ordering::SeqCst};

    mod displayed {
        type Raw = *mut core::ffi::c_void;
        pub type Record = [u64; 15];
""" + checks + """
        pub fn publish(slot: Slot) -> Raw { slot.checked() }
    }
    mod scene {
        pub mod shown_list {
            use super::super::*;
            pub fn withdraw(p: *const displayed::Record) {
                assert_eq!(CURRENT.swap(ptr::null_mut(), SeqCst).cast_const(), p.cast());
            }
        }
    }
    static CURRENT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    struct EpubSession;
    impl EpubSession {
        unsafe fn present_list_popup(&self, _: NonNull<c_void>, p: *const c_void) -> bool {
            CURRENT.load(SeqCst).cast_const() == p
        }
    }
    mod children {
        use super::*;
        mod list { pub type Theme = [u32; 18]; }
        mod hits { pub type Layout = u32; }
        struct Commands;
        impl Commands { fn new(_: u16) -> Self { Self } }
        mod reader_chrome {
            pub struct ListModel;
            impl ListModel { pub fn new(_: i32) -> Self { Self } }
        }
        mod owned {
            use super::*;
""" + frame + """
            impl ListFrame {
                pub(super) fn publish(&mut self) -> *mut c_void {
""" + publish + """
                    displayed::publish(slot)
                }
            }
        }
        pub fn probe() {
            let mut storage = Box::<owned::ListFrame>::new_uninit();
            unsafe { owned::ListFrame::initialize(storage.as_mut_ptr(), 0) };
            let mut frame = unsafe { storage.assume_init() };
            let before = ptr::from_ref(&*frame);
            let expected: *const c_void = """ + expected + """;
            let published = frame.publish();
            assert_eq!(published.cast_const(), expected);
            CURRENT.store(published, SeqCst);
            let moved = frame;
            assert_eq!(before, ptr::from_ref(&*moved));
            assert!(moved.present_popup(&EpubSession, NonNull::dangling()));
            drop(moved);
            assert!(CURRENT.load(SeqCst).is_null());
            println!("Reader list published, opened popup and withdrew");

            struct End { theme: *mut list::Theme }
            let mut theme = list::Theme::default();
            let frame = End { theme: &raw mut theme };
""" + foreign + """
            displayed::publish(slot);
        }
    }
    pub fn probe() { children::probe(); }
}
fn main() { app::probe(); }
"""


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        probe = Path(work) / "reader"
        subprocess.run(["rustc", "--edition=2021", "--cfg", "crust_shipping",
                        "--cfg", 'feature="display-uc8253"', "-", "-o", probe],
                       input=source(), text=True, check=True)
        result = subprocess.run([probe], capture_output=True, text=True)
        expected = "unserved epub.children.displayed: record 120/8 exceeds slot 72/4"
        if (result.stdout.strip() != "Reader list published, opened popup and withdrew"
                or result.returncode != 86 or result.stderr.strip() != expected):
            raise AssertionError(result)
        print(result.stdout.strip())
        print("End refused:", expected)
