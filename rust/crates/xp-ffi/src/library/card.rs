//! A pool lends stationary HAL objects. A file owns its slot until close.
//! Ten slots cover the previous index, two staging files, six directories and one entry.
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

type Raw = *mut c_void;
unsafe extern "C" {
    fn xp_card_open(out: Raw, path: *const c_char) -> bool;
    fn xp_card_read_open(out: Raw, path: *const c_char) -> bool;
    fn xp_card_write_open(out: Raw, path: *const c_char) -> bool;
    fn xp_card_next(out: Raw, parent: Raw) -> bool;
    fn xp_card_close(f: Raw) -> bool;
    fn xp_card_drop(f: Raw);
    fn xp_card_directory(f: Raw) -> bool;
    fn xp_card_rewind(f: Raw);
    fn xp_card_name(f: Raw, data: *mut u8, len: usize) -> usize;
    fn xp_card_size(f: Raw) -> u64;
    fn xp_card_position(f: Raw) -> usize;
    fn xp_card_time(f: Raw) -> u32;
    fn xp_card_seek(f: Raw, offset: usize) -> bool;
    fn xp_card_read(f: Raw, data: *mut u8, n: usize) -> i32;
    fn xp_card_write(f: Raw, data: *const u8, n: usize) -> usize;
    fn xp_card_exists(path: *const c_char) -> bool;
    fn xp_card_remove(path: *const c_char) -> bool;
    fn xp_card_mkdir(path: *const c_char) -> bool;
    fn xp_card_rename(a: *const c_char, b: *const c_char) -> bool;
    safe fn xp_card_now() -> u32;
    safe fn xp_card_yield();
    pub(super) safe fn xp_card_zeroed(n: usize) -> *mut u8;
    pub(super) fn xp_card_free(p: *mut u8);
}

const WORDS: usize = if size_of::<usize>() == 4 { 4 } else { 12 };
struct Slot {
    data: UnsafeCell<MaybeUninit<[usize; WORDS]>>,
    busy: Cell<bool>,
}
pub(super) struct Card<const N: usize>([Slot; N]);
pub(super) type Services = Card<10>;
pub(super) struct File<'a> {
    slots: &'a [Slot],
    slot: Option<&'a Slot>,
}

pub(super) fn terminated(path: &[u8]) -> &CStr {
    if let Ok(s) = CStr::from_bytes_with_nul(path) {
        return s;
    }
    CStr::from_bytes_until_nul(path).unwrap_or(c"")
}
impl<const N: usize> Card<N> {
    pub(super) fn new() -> Self {
        Self(
            [const {
                Slot {
                    data: UnsafeCell::new(MaybeUninit::uninit()),
                    busy: Cell::new(false),
                }
            }; N],
        )
    }
    pub(super) fn now(&self) -> u32 {
        xp_card_now()
    }
    pub(super) fn delay(&self) {
        xp_card_yield()
    }
    pub(super) fn exists(&self, path: &[u8]) -> bool {
        // SAFETY: The HAL borrows the terminated path through return.
        unsafe { xp_card_exists(terminated(path).as_ptr()) }
    }
    pub(super) fn remove(&self, path: &[u8]) -> bool {
        // SAFETY: The HAL borrows the terminated path through return.
        unsafe { xp_card_remove(terminated(path).as_ptr()) }
    }
    pub(super) fn mkdir(&self, path: &[u8]) -> bool {
        // SAFETY: The HAL borrows the terminated path through return.
        unsafe { xp_card_mkdir(terminated(path).as_ptr()) }
    }
    pub(super) fn rename(&self, a: &[u8], b: &[u8]) -> bool {
        // SAFETY: Both paths live for the synchronous rename.
        unsafe { xp_card_rename(terminated(a).as_ptr(), terminated(b).as_ptr()) }
    }
    pub(super) fn open(&self, path: &CStr) -> File<'_> {
        // SAFETY: acquire reserves uninitialized aligned storage. The path is borrowed.
        File::acquire(&self.0, |out| unsafe { xp_card_open(out, path.as_ptr()) })
    }
    pub(super) fn read_open(&self, path: &[u8]) -> File<'_> {
        // SAFETY: Same placement contract as open.
        File::acquire(&self.0, |out| unsafe {
            xp_card_read_open(out, terminated(path).as_ptr())
        })
    }
    pub(super) fn write_open(&self, path: &[u8]) -> File<'_> {
        // SAFETY: Same placement contract as open.
        File::acquire(&self.0, |out| unsafe {
            xp_card_write_open(out, terminated(path).as_ptr())
        })
    }
    pub(super) fn closed(&self) -> File<'_> {
        File {
            slots: &self.0,
            slot: None,
        }
    }
}
impl<'a> File<'a> {
    fn acquire(slots: &'a [Slot], init: impl FnOnce(Raw) -> bool) -> Self {
        let slot = slots.iter().find(|s| !s.busy.get()).filter(|s| {
            s.busy.set(true);
            if init(s.data.get().cast()) {
                return true;
            }
            // SAFETY: All four constructors initialize the object even on a refused open.
            unsafe { xp_card_drop(s.data.get().cast()) };
            s.busy.set(false);
            false
        });
        Self { slots, slot }
    }
    pub(super) fn valid(&self) -> bool {
        self.slot.is_some()
    }
    pub(super) fn next(&self) -> Self {
        let Some(parent) = self.slot else {
            return Self {
                slots: self.slots,
                slot: None,
            };
        };
        Self::acquire(self.slots, |out| {
            // SAFETY: Only an open directory is enumerated, and the destination slot is distinct.
            unsafe { xp_card_next(out, parent.data.get().cast()) }
        })
    }
    pub(super) fn close(&mut self) -> bool {
        let Some(slot) = self.slot.take() else {
            return true;
        };
        let p = slot.data.get().cast();
        // SAFETY: Taking the sole handle prevents a second close. Drop precedes reuse.
        let ok = unsafe {
            let ok = xp_card_close(p);
            xp_card_drop(p);
            ok
        };
        slot.busy.set(false);
        ok
    }
    pub(super) fn directory(&self) -> bool {
        // SAFETY: Slot contains a live HAL file until close.
        self.slot
            .is_some_and(|s| unsafe { xp_card_directory(s.data.get().cast()) })
    }
    pub(super) fn rewind(&self) {
        if let Some(s) = self.slot {
            // SAFETY: Slot contains a live directory during rewind.
            unsafe { xp_card_rewind(s.data.get().cast()) }
        }
    }
    pub(super) fn name(&self, out: &mut [u8]) -> usize {
        // SAFETY: HAL borrows the live file and can write at most out.len() bytes.
        self.slot.map_or(0, |s| unsafe {
            xp_card_name(s.data.get().cast(), out.as_mut_ptr(), out.len())
        })
    }
    pub(super) fn size(&self) -> u64 {
        // SAFETY: The open file stays live during the query.
        self.slot
            .map_or(0, |s| unsafe { xp_card_size(s.data.get().cast()) })
    }
    pub(super) fn time(&self) -> u32 {
        // SAFETY: The open file stays live during the query.
        self.slot
            .map_or(0, |s| unsafe { xp_card_time(s.data.get().cast()) })
    }
    pub(super) fn position(&self) -> usize {
        // SAFETY: The open file stays live during the query.
        self.slot
            .map_or(0, |s| unsafe { xp_card_position(s.data.get().cast()) })
    }
    pub(super) fn seek(&self, at: u64) -> bool {
        // SAFETY: HalFile::seekSet takes size_t and checks the file cursor.
        self.slot
            .is_some_and(|s| unsafe { xp_card_seek(s.data.get().cast(), at as usize) })
    }
    pub(super) fn read(&self, out: &mut [u8]) -> i64 {
        // SAFETY: The open file and output span are exclusive to this call.
        self.slot.map_or(0, |s| unsafe {
            i64::from(xp_card_read(
                s.data.get().cast(),
                out.as_mut_ptr(),
                out.len(),
            ))
        })
    }
    pub(super) fn write(&self, data: &[u8]) -> bool {
        // SAFETY: The input is readable until the write returns.
        self.slot.is_some_and(|s| unsafe {
            xp_card_write(s.data.get().cast(), data.as_ptr(), data.len()) == data.len()
        })
    }
    pub(super) fn at(&self, at: u64, out: &mut [u8]) -> bool {
        self.seek(at) && self.read(out) == out.len() as i64
    }
}
impl Drop for File<'_> {
    fn drop(&mut self) {
        self.close();
    }
}
