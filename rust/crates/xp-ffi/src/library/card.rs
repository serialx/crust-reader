// SAFETY(unsafe_code): HalFile placement, file I/O slices and native new[] allocations cross the SDK boundary.
//! A pool lends stationary HAL objects. A file owns its slot until close.
//! Ten slots cover the previous index, two staging files, six directories and one entry.
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, CStr},
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::NonNull,
};

/// A thin borrow for native calls. Construction checks the C string on the Rust
/// side and keeps its lifetime even though the ABI has no length field.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub(crate) struct Name<'a>(NonNull<c_char>, PhantomData<&'a CStr>);
impl<'a> From<&'a CStr> for Name<'a> {
    fn from(s: &'a CStr) -> Self {
        Self(NonNull::from(s.to_bytes_with_nul()).cast(), PhantomData)
    }
}

type Storage = MaybeUninit<[usize; WORDS]>;
// Only a successful acquire can hand out this type. The first field of Slot
// holds the HalFile, which the SDK can mutate through its UnsafeCell.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Open<'a>(&'a Slot);

unsafe extern "C" {
    safe fn xp_card_open(out: &mut Storage, path: Name) -> bool;
    safe fn xp_card_read_open(out: &mut Storage, path: Name) -> bool;
    safe fn xp_card_write_open(out: &mut Storage, path: Name) -> bool;
    safe fn xp_card_next(out: &mut Storage, parent: Open) -> bool;
    safe fn xp_card_close(f: Open) -> bool;
    fn xp_card_drop(f: &Slot);
    safe fn xp_card_directory(f: Open) -> bool;
    safe fn xp_card_rewind(f: Open);
    fn xp_card_name(f: Open, data: *mut u8, len: usize) -> usize;
    safe fn xp_card_size(f: Open) -> u64;
    safe fn xp_card_position(f: Open) -> usize;
    safe fn xp_card_time(f: Open) -> u32;
    safe fn xp_card_seek(f: Open, offset: usize) -> bool;
    fn xp_card_read(f: Open, data: *mut u8, n: usize) -> i32;
    fn xp_card_write(f: Open, data: *const u8, n: usize) -> usize;
    safe fn xp_card_exists(path: Name) -> bool;
    safe fn xp_card_remove(path: Name) -> bool;
    safe fn xp_card_mkdir(path: Name) -> bool;
    safe fn xp_card_rename(a: Name, b: Name) -> bool;
    safe fn xp_card_now() -> u32;
    safe fn xp_card_yield();
    safe fn xp_card_zeroed(n: usize) -> Option<NonNull<u8>>;
    fn xp_card_free(p: NonNull<u8>);
}

#[repr(transparent)]
pub(crate) struct Block(NonNull<u8>);
impl Block {
    pub(crate) fn new(n: usize) -> Option<Self> {
        xp_card_zeroed(n).map(Self)
    }
    pub(crate) fn as_ptr(&self) -> *mut u8 {
        self.0.as_ptr()
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: This owner is the only release of the paired zeroed array.
        unsafe { xp_card_free(self.0) }
    }
}

const WORDS: usize = if size_of::<usize>() == 4 { 4 } else { 12 };
#[repr(C)]
struct Slot {
    data: UnsafeCell<Storage>,
    busy: Cell<bool>,
}
pub(crate) struct Card<const N: usize>([Slot; N]);
pub(crate) type Services = Card<10>;
pub(crate) struct File<'a> {
    slots: &'a [Slot],
    slot: Option<Open<'a>>,
}

pub(crate) fn terminated(path: &[u8]) -> &CStr {
    if let Ok(s) = CStr::from_bytes_with_nul(path) {
        return s;
    }
    CStr::from_bytes_until_nul(path).unwrap_or(c"")
}
impl<const N: usize> Card<N> {
    pub(crate) fn new() -> Self {
        Self(
            [const {
                Slot {
                    data: UnsafeCell::new(MaybeUninit::uninit()),
                    busy: Cell::new(false),
                }
            }; N],
        )
    }
    pub(crate) fn now(&self) -> u32 {
        xp_card_now()
    }
    pub(crate) fn delay(&self) {
        xp_card_yield()
    }
    pub(crate) fn exists(&self, path: &[u8]) -> bool {
        xp_card_exists(terminated(path).into())
    }
    pub(crate) fn remove(&self, path: &[u8]) -> bool {
        xp_card_remove(terminated(path).into())
    }
    pub(crate) fn mkdir(&self, path: &[u8]) -> bool {
        xp_card_mkdir(terminated(path).into())
    }
    pub(crate) fn rename(&self, a: &[u8], b: &[u8]) -> bool {
        xp_card_rename(terminated(a).into(), terminated(b).into())
    }
    pub(crate) fn open(&self, path: &CStr) -> File<'_> {
        File::acquire(&self.0, |out| xp_card_open(out, path.into()))
    }
    pub(crate) fn read_open(&self, path: &[u8]) -> File<'_> {
        File::acquire(&self.0, |out| {
            xp_card_read_open(out, terminated(path).into())
        })
    }
    pub(crate) fn write_open(&self, path: &[u8]) -> File<'_> {
        File::acquire(&self.0, |out| {
            xp_card_write_open(out, terminated(path).into())
        })
    }
    pub(crate) fn closed(&self) -> File<'_> {
        File {
            slots: &self.0,
            slot: None,
        }
    }
}
impl<'a> File<'a> {
    fn acquire(slots: &'a [Slot], init: impl FnOnce(&mut Storage) -> bool) -> Self {
        let slot = slots.iter().find(|s| !s.busy.get()).and_then(|s| {
            s.busy.set(true);
            // SAFETY: The busy bit reserves this cell exclusively through Drop.
            if init(unsafe { &mut *s.data.get() }) {
                return Some(Open(s));
            }
            // SAFETY: All constructors initialize a HalFile even on a refused open.
            unsafe { xp_card_drop(s) };
            s.busy.set(false);
            None
        });
        Self { slots, slot }
    }
    pub(crate) fn valid(&self) -> bool {
        self.slot.is_some()
    }
    pub(crate) fn next(&self) -> Self {
        let Some(parent) = self.slot else {
            return Self {
                slots: self.slots,
                slot: None,
            };
        };
        Self::acquire(self.slots, |out| xp_card_next(out, parent))
    }
    pub(crate) fn close(&mut self) -> bool {
        let Some(open) = self.slot.take() else {
            return true;
        };
        let ok = xp_card_close(open);
        // SAFETY: Taking the sole file handle makes this its final use.
        unsafe { xp_card_drop(open.0) };
        open.0.busy.set(false);
        ok
    }
    pub(crate) fn directory(&self) -> bool {
        self.slot.is_some_and(|s| xp_card_directory(s))
    }
    pub(crate) fn rewind(&self) {
        if let Some(s) = self.slot {
            xp_card_rewind(s)
        }
    }
    pub(crate) fn name(&self, out: &mut [u8]) -> usize {
        // SAFETY: HAL borrows exactly this writable span for the call.
        self.slot.map_or(0, |s| unsafe {
            xp_card_name(s, out.as_mut_ptr(), out.len())
        })
    }
    pub(crate) fn size(&self) -> u64 {
        self.slot.map_or(0, |s| xp_card_size(s))
    }
    pub(crate) fn time(&self) -> u32 {
        self.slot.map_or(0, |s| xp_card_time(s))
    }
    pub(crate) fn position(&self) -> usize {
        self.slot.map_or(0, |s| xp_card_position(s))
    }
    pub(crate) fn seek(&self, at: u64) -> bool {
        self.slot.is_some_and(|s| xp_card_seek(s, at as usize))
    }
    pub(crate) fn read(&self, out: &mut [u8]) -> i64 {
        // SAFETY: HAL borrows exactly this writable span for the call.
        self.slot.map_or(0, |s| unsafe {
            i64::from(xp_card_read(s, out.as_mut_ptr(), out.len()))
        })
    }
    pub(crate) fn write(&self, data: &[u8]) -> bool {
        // SAFETY: HAL borrows exactly this readable span for the call.
        self.slot
            .is_some_and(|s| unsafe { xp_card_write(s, data.as_ptr(), data.len()) == data.len() })
    }
    pub(crate) fn at(&self, at: u64, out: &mut [u8]) -> bool {
        self.seek(at) && self.read(out) == out.len() as i64
    }
}
impl Drop for File<'_> {
    fn drop(&mut self) {
        self.close();
    }
}
