"""Check the two Reader storage loans without linking a second application.

Use the shipping storage types and publication choices with measured record
layouts. Observe only addresses, including when a replacement is current.
"""
from pathlib import Path
import subprocess
import tempfile

from reader_slot import CHILDREN
from slot import shipping_checks


def between(text, first, last):
    start = text.index(first)
    return text[start:text.index(last, start)]


def source():
    guards, checks = shipping_checks()
    owned = (CHILDREN / "owned.rs").read_text()
    percent = (CHILDREN / "percent.rs").read_text()
    qr = (CHILDREN / "qr.rs").read_text()
    frames = between(owned, "pub(super) struct PercentFrame", "pub(crate) struct Percent")
    frames += between(owned, "pub(super) struct QrFrame", "pub(super) struct QrPublication")
    foreign = next(line for line in (CHILDREN / "end.rs").read_text().splitlines()
                   if "let slot = displayed::slot(" in line)
    # The old publication reaches the narrow guard before the address check.
    overlay = between(percent, "            use super::displayed;", "            if unsafe {")
    dialog = between(percent, "            use crate::app::startup::replay::dialog;", "            let facts")
    if "let slot =" not in overlay:
        overlay += "let slot = displayed::slot(&raw mut frame.layout);"
        dialog += "let slot: *mut c_void = (&raw mut frame.layout).cast();"
    else:
        assert "Request::Show(slot)" in percent and "dialog::show(slot, &scene, facts)" in percent
    if "let storage = &mut frame.shown" in qr:
        select = between(qr, '            #[cfg(not(target_pointer_width = "64"))]\n            let storage =',
                         "            if unsafe {")
        storage = between(qr, '    #[cfg(target_pointer_width = "64")]\n    pub(super) type Storage', '    static SCREEN:')
        assert "self.show_recorded(services, storage," in qr
        assert "replay::show(layout, &scene, self.payload.wire())" in qr
    else:
        select = "let storage = &mut frame.layout;"
        storage = "pub(super) type Storage = utility::Layout;"
    qr_check = between(qr, '        #[cfg(all(crust_shipping, target_pointer_width = "64"))]\n        crate::require_slot',
                       "        ptr::addr_of_mut!((*shown).commands)")
    before = []
    for name, text in [("Percent", percent), ("Qr", qr)]:
        render = text[text.index("let frame = unsafe { &mut *self.frame.get() };"):]
        before.append(between(render, "        #[cfg", "        frame.layout ="))
    forget_p = percent[percent.rindex("impl Percent {"):]
    forget_q = qr[qr.rindex("impl Qr {", 0, qr.index("impl Drop for Qr")):qr.index("mod replay {")]
    forget_q = forget_q[:forget_q.rindex("#[cfg")]
    expected = "frame.shown.as_ptr().cast()" if " shown:" in frames else "ptr::null()"
    return guards + """
mod app {
    use core::{cell::UnsafeCell, ffi::c_void, ptr, sync::atomic::{AtomicPtr, Ordering::SeqCst}};
    static CURRENT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    mod displayed {
        type Raw = *mut core::ffi::c_void;
        pub type Record = [u64; 15];
""" + checks + """
        pub fn publish(slot: Slot) -> Raw { slot.checked() }
    }
    mod startup { pub mod replay { pub mod dialog { pub type Shown = [u64; 14]; } } }
    mod scene { pub mod shown_list {
        use super::super::*;
        pub fn withdraw<T>(p: *const T) {
            let _ = CURRENT.compare_exchange(p.cast_mut().cast(), ptr::null_mut(), SeqCst, SeqCst);
        }
    } }
    mod children {
        use super::*;
        mod utility { pub type Layout = [u32; 20]; }
        mod owned {
            use super::*;
            type Commands = [u32; 4];
            type PercentLabels = u32;
            type Command = u32;
            const PERCENT_COMMANDS: usize = 41;
            mod percent { pub type Controls = u32; }
""" + frames + """
        }
        struct Percent { frame: UnsafeCell<owned::PercentFrame> }
        struct Qr { frame: UnsafeCell<owned::QrFrame> }
        mod percent {
            use super::*;
""" + forget_p + """
            pub(super) fn show(owner: &mut Percent, fallback: bool) -> *mut c_void {
                let frame = owner.frame.get_mut();
""" + before[0].replace("Self::", "Percent::") + """
                if fallback {
""" + dialog + """
                    slot
                } else {
""" + overlay + """
                    displayed::publish(slot)
                }
            }
        }
        mod qr {
            use super::*;
            pub(super) mod replay {
                use super::*;
                pub type Shown = [u64; 13];
""" + storage + """
                pub fn publish(layout: *mut Storage) -> *mut c_void {
""" + qr_check + """
                    shown.cast()
                }
            }
""" + forget_q + """
            pub(super) fn show(owner: &mut Qr, _: bool) -> *mut c_void {
                let frame = owner.frame.get_mut();
""" + before[1].replace("Self::", "Qr::") + select + """
                replay::publish(storage)
            }
        }
        macro_rules! check {
            ($owner:ident, $module:ident) => {{
                // The stand-in fields above are plain integers or MaybeUninit.
                let mut owner = Box::new($owner { frame: UnsafeCell::new(unsafe { core::mem::zeroed() }) });
                let frame = owner.frame.get_mut();
                let expected: *const c_void = """ + expected + """;
                for fallback in [false, true, false] {
                    let published = $module::show(&mut owner, fallback);
                    assert!(CURRENT.load(SeqCst).is_null());
                    assert_eq!(published.cast_const(), expected);
                    CURRENT.store(published, SeqCst);
                    assert_eq!(CURRENT.load(SeqCst).cast_const(), expected);
                }
                drop(owner);
                assert!(CURRENT.load(SeqCst).is_null());
                let mut other = Box::new($owner { frame: UnsafeCell::new(unsafe { core::mem::zeroed() }) });
                $module::show(&mut other, false);
                let mut replacement = 0u64;
                let fresh = (&raw mut replacement).cast();
                CURRENT.store(fresh, SeqCst);
                drop(other);
                assert_eq!(CURRENT.load(SeqCst), fresh);
            }};
        }
        pub fn probe(name: &str) {
            match name {
                "percent" => check!(Percent, percent),
                "qr" => check!(Qr, qr),
                "end" => {
                    struct End { theme: *mut [u32; 18] }
                    let mut theme = [0; 18];
                    let frame = End { theme: &raw mut theme };
""" + foreign + """
                    displayed::publish(slot);
                }
                _ => unreachable!(),
            }
        }
    }
    pub fn probe(name: &str) { children::probe(name); }
}
fn main() { app::probe(&std::env::args().nth(1).unwrap()); }
"""


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        probe = Path(work) / "children"
        subprocess.run(["rustc", "--edition=2021", "--cfg", "crust_shipping",
                        "--cfg", 'feature="display-uc8253"', "-", "-o", probe],
                       input=source(), text=True, check=True)
        failed = []
        for name in ("percent", "qr", "end"):
            result = subprocess.run([probe, name], text=True, capture_output=True)
            expected = (0, "")
            if name == "end":
                expected = (86, "unserved epub.children.displayed: record 120/8 exceeds slot 72/4")
            actual = result.returncode, result.stderr.strip()
            print(name, *actual)
            if actual != expected:
                failed.append(name)
        if failed:
            raise AssertionError(failed)
