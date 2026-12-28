// SAFETY(unsafe_code): End storage is a stationary native allocation. Only render
// writes rows before publication. The loop owns teardown under the render lock.
use super::abi::{EndPhase, EndViewPhase, XpEpubEndInput, XpEpubEndView, XpEpubLeaves};
use crate::app::abi::Text;
use core::ffi::c_void;
use xp_ui::reader_chrome::ListModel;

use core::{mem::MaybeUninit, ptr::NonNull};

/// The render and loop tasks share this token between publication and
/// withdrawal. Only the loop can close it, under the render lock.
#[derive(Clone, Copy)]
pub(super) struct Menu(pub(super) NonNull<c_void>);
impl Menu {
    pub(super) fn as_ptr(self) -> *mut c_void {
        self.0.as_ptr()
    }
    pub(super) fn pointer(self) -> NonNull<c_void> {
        self.0
    }
}

#[cfg(not(feature = "app-test"))]
use crate::library::{
    builder,
    card::{self, Block, Place},
};
#[cfg(not(feature = "app-test"))]
use core::{
    ffi::{c_char, CStr},
    ptr, slice,
    sync::atomic::{AtomicU8, Ordering},
};
#[cfg(not(feature = "app-test"))]
use xp_ui::{
    reader_chrome::{hits, list, EndInput},
    scene::Command,
};

#[cfg(not(feature = "app-test"))]
type Search = [MaybeUninit<usize>; 19];
#[cfg(not(feature = "app-test"))]
#[repr(C)]
struct End {
    strings: [MaybeUninit<usize>; 35],
    rows: AtomicU8,
    ready: bool,
    failed: u8,
    suppressed_contact: u8,
    last_contact: u8,
    suppressed: u32,
    last_held: u32,
    state: ListModel,
    next: ListModel,
    theme: list::Theme,
    commands: [Command; 16],
    published: hits::Layout,
}

#[cfg(not(feature = "app-test"))]
unsafe extern "C" {
    fn xp_end_new(bytes: usize) -> *mut End;
    fn xp_end_delete(owner: *mut End);
    fn xp_end_search(
        owner: *mut End,
        search: *mut Search,
        path: Text,
        current: *mut *const c_char,
        loaded: bool,
    ) -> *const c_char;
    fn xp_end_error(folder: *const c_char);
    fn xp_end_reserve(owner: *mut End);
    fn xp_end_name(owner: *mut End, i: usize) -> *const c_char;
    fn xp_end_insert(owner: *mut End, name: *const c_char, at: usize);
    fn xp_end_labels(owner: *mut End, search: *mut Search, count: usize, home: Text);
    fn xp_end_rows(owner: *mut End, labels: *mut Text, count: usize);
    fn xp_end_source(owner: *mut End) -> Text;
    fn xp_end_forget(theme: *mut list::Theme) -> bool;
    fn xp_end_lock(owner: *mut End);
    fn xp_end_unlock(owner: *mut End);
    fn xp_end_keys(input: *mut EndInput);
    fn xp_end_target(owner: *mut End, frame: *mut XpEpubEndInput);
    fn xp_end_release(frame: *mut XpEpubEndInput);
}
// SAFETY: Search keeps both C strings alive and the three selected slots
// retain their own copies. Unlike replay a failed getName leaves old bytes.
#[cfg(not(feature = "app-test"))]
unsafe fn scan(end: *mut End, folder: &CStr, current: &CStr) -> usize {
    let mut parent = Place::default();
    let mut child = Place::default();
    let Some(dir) = parent.open(None, folder).filter(|dir| dir.directory()) else {
        xp_end_error(folder.as_ptr());
        return 0;
    };
    dir.rewind();
    let Some(buffer) = Block::new(500) else {
        xp_end_error(ptr::null());
        dir.close();
        return 0;
    };
    let buf = slice::from_raw_parts_mut(buffer.as_ptr(), 500);
    xp_end_reserve(end);
    let mut count = 0;
    while let Some(file) = child.open(Some(&dir), folder) {
        if file.directory() {
            continue;
        }
        file.name(buf);
        let name = card::terminated(buf);
        let bytes = name.to_bytes();
        if (!card::show_hidden() && bytes.first() == Some(&b'.')) || !builder::supported(bytes) {
            continue;
        }
        let existing = |i| CStr::from_ptr(xp_end_name(end, i));
        // Even a discarded name used the native temporary string. Equal
        // names insert before peers except when tied at a full tail.
        let mut at = 3;
        if card::less(current, name) && (count < 3 || card::less(name, existing(2))) {
            at = 0;
            while at < count && card::less(existing(at), name) {
                at += 1;
            }
            count = (count + 1).min(3);
        }
        xp_end_insert(end, name.as_ptr(), at);
    }
    dir.close();
    count
}

impl XpEpubLeaves {
    pub(super) fn end_open(&self) -> Option<Menu> {
        let initial = ListModel::new(0);
        // SAFETY: the native block is stationary and zeroed, with storage for all
        // fields. The fixture copies the list state before returning.
        unsafe {
            #[cfg(feature = "app-test")]
            let end = (self.end_open)(&initial);
            #[cfg(not(feature = "app-test"))]
            let end = {
                let end = xp_end_new(size_of::<End>());
                if !end.is_null() {
                    // The native block is zero-filled, including all flags and scratch.
                    (*end).state = initial;
                }
                end.cast()
            };
            NonNull::new(end).map(Menu)
        }
    }
    /// Caller has withdrawn every published copy and holds the render lock.
    pub(super) unsafe fn end_close(&self, p: *mut c_void) {
        #[cfg(feature = "app-test")]
        (self.end_close)(p);
        #[cfg(not(feature = "app-test"))]
        xp_end_delete(p.cast())
    }
    pub(super) unsafe fn end_load(&self, p: *mut c_void, path: Text, home: Text) {
        #[cfg(feature = "app-test")]
        (self.end_load)(p, path, home);
        #[cfg(not(feature = "app-test"))]
        {
            let end = p.cast::<End>();
            let mut search = MaybeUninit::uninit();
            let mut current = ptr::null();
            let loaded = (*end).rows.load(Ordering::Acquire) != 0;
            let folder = xp_end_search(end, search.as_mut_ptr(), path, &mut current, loaded);
            if loaded {
                return;
            }
            let count = if folder.is_null() {
                0
            } else {
                scan(end, CStr::from_ptr(folder), CStr::from_ptr(current))
            };
            xp_end_labels(end, search.as_mut_ptr(), count, home);
            (*end).rows.store(count as u8 + 1, Ordering::Release);
        }
    }
    pub(super) fn end_menu_active(&self, menu: Menu) -> bool {
        // SAFETY: Menu is live through loop dispatch. One means a completed
        // empty scan. A nonempty list includes Home as its last row.
        unsafe {
            #[cfg(feature = "app-test")]
            {
                (self.end_menu_active)(menu.as_ptr()) != 0
            }
            #[cfg(not(feature = "app-test"))]
            {
                (*menu.as_ptr().cast::<End>()).rows.load(Ordering::Acquire) > 1
            }
        }
    }

    pub(super) fn end_action(&self, menu: Menu, dispatch: impl FnOnce(u32, &[u8]) -> bool) -> bool {
        use xp_ui::reader::values::END_OPEN_BOOK;
        use EndPhase::{Finish, Lock, Release};

        let mut input = MaybeUninit::uninit();
        let mut frame = MaybeUninit::<XpEpubEndInput>::uninit();
        let raw = frame.as_mut_ptr();
        let end = menu.as_ptr();
        // SAFETY: the loop owns input. Lock fills the loan and Finish releases it
        // before haptics and navigation. Only OpenBook lends a path to dispatch.
        unsafe {
            self.input_snapshot(input.as_mut_ptr());
            self.end_input(end, Lock, raw);
            (*raw).result = (*raw).loan.update(input.assume_init());
            self.end_input(end, Finish, raw);
            let action = u32::from((*raw).result.action);
            // A malformed loan still consumes the gesture without navigating.
            let handled = if action == END_OPEN_BOOK {
                let path = (*raw).path.bytes();
                path.is_none_or(|bytes| dispatch(action, bytes))
            } else {
                dispatch(action, b"")
            };
            self.end_input(end, Release, raw);
            handled
        }
    }
    unsafe fn end_input(&self, p: *mut c_void, phase: EndPhase, out: *mut XpEpubEndInput) {
        #[cfg(feature = "app-test")]
        (self.end_input)(p, phase, out);
        #[cfg(not(feature = "app-test"))]
        {
            let end = p.cast::<End>();
            match phase {
                EndPhase::Lock => {
                    xp_end_lock(end);
                    (*out).loan = EndInput {
                        list: &raw mut (*end).state.list,
                        hits: if (*end).ready {
                            &raw const (*end).published
                        } else {
                            ptr::null()
                        },
                        suppressed: (*end).suppressed,
                        last_held: (*end).last_held,
                        count: u16::from((*end).rows.load(Ordering::Acquire)),
                        suppressed_contact: (*end).suppressed_contact,
                        last_contact: (*end).last_contact,
                        failed: (*end).failed,
                        resident: 0,
                        use_press: 0,
                    };
                    xp_end_keys(&raw mut (*out).loan);
                }
                EndPhase::Finish => {
                    let loan = &(*out).loan;
                    (*end).suppressed = loan.suppressed;
                    (*end).last_held = loan.last_held;
                    (*end).suppressed_contact = loan.suppressed_contact;
                    (*end).last_contact = loan.last_contact;
                    xp_end_unlock(end);
                    xp_end_target(end, out);
                }
                EndPhase::Release => xp_end_release(out),
            }
        }
    }
    pub(super) unsafe fn end_view(
        &self,
        p: *mut c_void,
        phase: EndViewPhase,
        out: *mut XpEpubEndView,
    ) {
        #[cfg(feature = "app-test")]
        (self.end_view)(p, phase, out);
        #[cfg(not(feature = "app-test"))]
        {
            let end = p.cast::<End>();
            match phase {
                EndViewPhase::Snapshot | EndViewPhase::Rows => {
                    if matches!(phase, EndViewPhase::Snapshot) {
                        out.write_bytes(0, 1);
                        xp_end_lock(end);
                        (*out).snapshot = (*end).state;
                        xp_end_unlock(end);
                        (*out).theme = &raw mut (*end).theme;
                        (*out).next = &raw mut (*end).next;
                        (*out).commands = (&raw mut (*end).commands).cast();
                        (*out).bands = xp_end_forget((*out).theme) as u8;
                    }
                    let n = (*end).rows.load(Ordering::Acquire);
                    let count = if n > 1 { n } else { 0 };
                    (*out).count = count.into();
                    xp_end_rows(end, (&raw mut (*out).labels).cast(), count.into());
                }
                EndViewPhase::Lock => {
                    xp_end_lock(end);
                    (*out).state = &raw mut (*end).state;
                    (*out).hits = &raw mut (*end).published;
                }
                EndViewPhase::Commit => {
                    (*end).ready = true;
                    (*end).failed = 0;
                    xp_end_unlock(end);
                }
                EndViewPhase::Reject => {
                    xp_end_lock(end);
                    (*end).ready = false;
                    (*end).failed = 1;
                    (*end).suppressed |= (*end).last_held;
                    (*end).suppressed_contact |= (*end).last_contact;
                    xp_end_unlock(end);
                }
                EndViewPhase::Keep => {
                    (*out).theme = &raw mut (*end).theme;
                    (*out).next = &raw mut (*end).next;
                    (*out).labels[0] = xp_end_source(end);
                }
            }
        }
    }
}
