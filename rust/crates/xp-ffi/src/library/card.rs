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
// Both pools lend only the stationary HalFile storage. The Library's
// host fixture needs more space than the four words used by Files.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Borrow<'a>(NonNull<usize>, PhantomData<&'a UnsafeCell<usize>>);

impl<'a> Borrow<'a> {
    fn new<const N: usize>(cell: &'a UnsafeCell<MaybeUninit<[usize; N]>>) -> Self {
        // SAFETY: An UnsafeCell reference always has a non-null payload.
        Self(
            unsafe { NonNull::new_unchecked(cell.get()) }.cast(),
            PhantomData,
        )
    }
}

unsafe extern "C" {
    safe fn xp_card_open(out: Borrow, path: Name) -> bool;
    safe fn xp_card_read_open(out: Borrow, path: Name) -> bool;
    safe fn xp_card_write_open(out: Borrow, path: Name) -> bool;
    safe fn xp_card_next(out: Borrow, parent: Borrow) -> bool;
    safe fn xp_card_close(f: Borrow) -> bool;
    fn xp_card_drop(f: Borrow);
    safe fn xp_card_directory(f: Borrow) -> bool;
    safe fn xp_card_rewind(f: Borrow);
    fn xp_card_name(f: Borrow, data: *mut u8, len: usize) -> usize;
    safe fn xp_card_size(f: Borrow) -> u64;
    safe fn xp_card_read_error(f: Borrow) -> bool;
    safe fn xp_card_rmdir(path: Name) -> bool;
    safe fn xp_card_position(f: Borrow) -> usize;
    safe fn xp_card_time(f: Borrow) -> u32;
    safe fn xp_card_seek(f: Borrow, offset: usize) -> bool;
    fn xp_card_read(f: Borrow, data: *mut u8, n: usize) -> i32;
    fn xp_card_write(f: Borrow, data: *const u8, n: usize) -> usize;
    safe fn xp_card_exists(path: Name) -> bool;
    safe fn xp_card_remove(path: Name) -> bool;
    safe fn xp_card_mkdir(path: Name) -> bool;
    safe fn xp_card_rename(a: Name, b: Name) -> bool;
    safe fn xp_book_less(a: Name, b: Name) -> bool;
    safe fn xp_book_show_hidden() -> bool;
    safe fn xp_card_now() -> u32;
    safe fn xp_card_yield();
    safe fn xp_card_zeroed(n: usize) -> Option<NonNull<u8>>;
    fn xp_card_free(p: NonNull<u8>);
    pub(super) safe fn xp_card_error(text: Name);
    pub(super) safe fn xp_card_number(prefix: Name, value: u32, suffix: Name);
    pub(super) safe fn xp_card_info(text: Name, tail: Name);
    pub(super) safe fn xp_card_debug(phase: Name, ms: u32);
    pub(super) safe fn xp_card_sort(order: Name, bytes: u32);
    pub(super) safe fn xp_card_missing(path: Name);
    pub(super) safe fn xp_card_stage_failed(path: Name);
    pub(super) safe fn xp_card_short(got: u32, need: u32);
    pub(super) safe fn xp_card_unsorted(n: u32);
    pub(super) safe fn xp_card_incomplete(failed: bool, closed: bool, written: u32, expected: u32);
    pub(super) safe fn xp_card_unchanged(reused: u32, parsed: u32, ms: u32);
    pub(super) safe fn xp_card_summary(stats: &super::builder::Stats);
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

pub(crate) fn less(a: &CStr, b: &CStr) -> bool {
    xp_book_less(a.into(), b.into())
}

pub(crate) fn show_hidden() -> bool {
    xp_book_show_hidden()
}

/// A Files borrow destroys the constructed object without an explicit close.
/// The Library pool checks close separately before it destroys its slot.
pub(crate) struct DirectoryFile<'a>(Borrow<'a>);

pub(crate) struct Place(UnsafeCell<MaybeUninit<[usize; 4]>>);

impl Default for Place {
    fn default() -> Self {
        Self(UnsafeCell::new(MaybeUninit::zeroed()))
    }
}

impl Borrow<'_> {
    fn destroy(self) {
        // SAFETY: Both pools call once per placement, even on invalid returns.
        unsafe { xp_card_drop(self) }
    }

    fn name(self, out: &mut [u8]) -> usize {
        // SAFETY: HAL borrows exactly this writable span for the call.
        unsafe { xp_card_name(self, out.as_mut_ptr(), out.len()) }
    }
}

impl Place {
    pub(crate) fn open(
        &mut self,
        parent: Option<&DirectoryFile>,
        path: &CStr,
    ) -> Option<DirectoryFile<'_>> {
        self.construct(parent, path)
    }

    // The caller either owns the place exclusively or has reserved its
    // bit. Only the payload inside UnsafeCell is written by the constructor.
    fn construct(&self, parent: Option<&DirectoryFile>, path: &CStr) -> Option<DirectoryFile<'_>> {
        let out = Borrow::new(&self.0);
        let valid = match parent {
            Some(file) => xp_card_next(out, file.0),
            None => xp_card_open(out, path.into()),
        };
        if !valid {
            out.destroy();
            return None;
        }
        Some(DirectoryFile(out))
    }
}

impl Drop for DirectoryFile<'_> {
    fn drop(&mut self) {
        self.0.destroy()
    }
}

impl DirectoryFile<'_> {
    pub(crate) fn close(self) {
        xp_card_close(self.0);
    }
    pub(crate) fn directory(&self) -> bool {
        xp_card_directory(self.0)
    }
    pub(crate) fn rewind(&self) {
        xp_card_rewind(self.0)
    }
    pub(crate) fn position(&self) -> usize {
        xp_card_position(self.0)
    }
    pub(crate) fn seek(&self, cursor: usize) -> bool {
        xp_card_seek(self.0, cursor)
    }
    pub(crate) fn name(&self, out: &mut [u8]) -> usize {
        self.0.name(out)
    }
}

/// The probe, the scanning directory and one entry may coexist. A pool
/// stays local to one visit or replay. It cannot move while borrowed or
/// be shared between tasks (Cell and UnsafeCell).
#[derive(Default)]
pub(crate) struct FilesPool {
    slots: [Place; 3],
    busy: Cell<u8>,
}
const _: () = assert!(size_of::<FilesPool>() == 13 * size_of::<usize>());

pub(crate) struct Handle<'a> {
    // Rust drops fields in order. Destroy the HAL object before freeing its bit.
    file: DirectoryFile<'a>,
    reservation: Reservation<'a>,
}

struct Reservation<'a> {
    pool: &'a FilesPool,
    bit: u8,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.pool.busy.set(self.pool.busy.get() & !self.bit);
    }
}

impl FilesPool {
    fn acquire(&self, path: &CStr, parent: Option<&DirectoryFile>) -> Option<Handle<'_>> {
        let index = self.busy.get().trailing_ones() as usize;
        let place = self.slots.get(index)?;
        let bit = 1 << index;
        self.busy.set(self.busy.get() | bit);
        let reservation = Reservation { pool: self, bit };
        let file = place.construct(parent, path)?;
        Some(Handle { file, reservation })
    }

    pub(crate) fn open(&self, path: &CStr) -> Option<Handle<'_>> {
        self.acquire(path, None)
    }
}

/// The child borrows the parent exclusively until drop. No handle escapes.
pub(crate) struct Child<'dir>(Handle<'dir>);

impl Child<'_> {
    pub(crate) fn directory(&self) -> bool {
        self.0.file.directory()
    }
    pub(crate) fn name(&self, out: &mut [u8]) -> usize {
        self.0.file.name(out)
    }
}

impl Handle<'_> {
    pub(crate) fn directory(&self) -> bool {
        self.file.directory()
    }
    pub(crate) fn rewind(&mut self) {
        self.file.rewind()
    }
    pub(crate) fn position(&self) -> usize {
        self.file.position()
    }
    pub(crate) fn next(&mut self) -> Option<Child<'_>> {
        self.reservation
            .pool
            .acquire(c"", Some(&self.file))
            .map(Child)
    }
    pub(crate) fn read_error(&self) -> bool {
        xp_card_read_error(self.file.0)
    }
    pub(crate) fn seek(&mut self, cursor: usize) -> bool {
        self.file.seek(cursor)
    }
}

pub(crate) fn exists(path: &CStr) -> bool {
    xp_card_exists(path.into())
}

pub(crate) fn remove(path: &CStr) -> bool {
    xp_card_remove(path.into())
}

pub(crate) fn rmdir(path: &CStr) -> bool {
    xp_card_rmdir(path.into())
}

#[repr(C)]
struct Slot {
    data: UnsafeCell<Storage>,
    busy: Cell<bool>,
}
impl Slot {
    fn borrow(&self) -> Borrow<'_> {
        Borrow::new(&self.data)
    }
}

pub(crate) struct Card<const N: usize>([Slot; N]);
pub(crate) type Services = Card<10>;
pub(crate) struct File<'a> {
    slots: &'a [Slot],
    slot: Option<&'a Slot>,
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
        exists(terminated(path))
    }
    pub(crate) fn remove(&self, path: &[u8]) -> bool {
        remove(terminated(path))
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
    fn acquire(slots: &'a [Slot], init: impl FnOnce(Borrow) -> bool) -> Self {
        let slot = slots.iter().find(|s| !s.busy.get()).and_then(|s| {
            s.busy.set(true);
            if init(s.borrow()) {
                return Some(s);
            }
            s.borrow().destroy();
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
        Self::acquire(self.slots, |out| xp_card_next(out, parent.borrow()))
    }
    pub(crate) fn close(&mut self) -> bool {
        let Some(open) = self.slot.take() else {
            return true;
        };
        let ok = xp_card_close(open.borrow());
        open.borrow().destroy();
        open.busy.set(false);
        ok
    }
    pub(crate) fn directory(&self) -> bool {
        self.slot.is_some_and(|s| xp_card_directory(s.borrow()))
    }
    pub(crate) fn rewind(&self) {
        if let Some(s) = self.slot {
            xp_card_rewind(s.borrow())
        }
    }
    pub(crate) fn name(&self, out: &mut [u8]) -> usize {
        self.slot.map_or(0, |s| s.borrow().name(out))
    }
    pub(crate) fn size(&self) -> u64 {
        self.slot.map_or(0, |s| xp_card_size(s.borrow()))
    }
    pub(crate) fn time(&self) -> u32 {
        self.slot.map_or(0, |s| xp_card_time(s.borrow()))
    }
    pub(crate) fn position(&self) -> usize {
        self.slot.map_or(0, |s| xp_card_position(s.borrow()))
    }
    pub(crate) fn seek(&self, at: u64) -> bool {
        self.slot
            .is_some_and(|s| xp_card_seek(s.borrow(), at as usize))
    }
    pub(crate) fn read(&self, out: &mut [u8]) -> i64 {
        let Some(slot) = self.slot else { return 0 };
        let file = slot.borrow();
        // SAFETY: HAL borrows exactly this writable span for the call.
        i64::from(unsafe { xp_card_read(file, out.as_mut_ptr(), out.len()) })
    }
    pub(crate) fn write(&self, data: &[u8]) -> bool {
        let Some(slot) = self.slot else { return false };
        let file = slot.borrow();
        // SAFETY: HAL borrows exactly this readable span for the call.
        unsafe { xp_card_write(file, data.as_ptr(), data.len()) == data.len() }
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
