use super::{
    card::{self, File, Services},
    log,
};
extern crate alloc;
use alloc::vec::Vec;
use core::{
    marker::PhantomData,
    mem::size_of,
    ops::{Deref, DerefMut},
    ptr, slice,
    sync::atomic::{AtomicBool, Ordering},
};
use xp_core::library::{
    format::{self, Header, Record},
    reader::{self, Read},
    text,
};

const INDEX: &[u8] = b"/.crosspoint/library.idx\0";
const NEW: &[u8] = b"/.crosspoint/library.new\0";
const BACKUP: &[u8] = b"/.crosspoint/library.bak\0";
const STAGE: &[u8] = b"/.crosspoint/library.stage\0";
const FOLDERS: &[u8] = b"/.crosspoint/library.stage.f\0";
const DIRTY: &[u8] = b"/.crosspoint/library.dirty\0";
const CACHE: &[u8] = b"/.crosspoint\0";
#[cfg(feature = "app-test")]
unsafe extern "C" {
    fn xp_test_card_metadata(
        path: *const u8,
        title: *mut *const u8,
        n: *mut usize,
        author: *mut *const u8,
        m: *mut usize,
    ) -> bool;
}

pub(crate) struct BookMetadata {
    title: Text,
    author: Text,
}
impl BookMetadata {
    pub(crate) fn owned(title: Vec<u8>, author: Vec<u8>) -> Self {
        Self {
            title: Text::Heap(title),
            author: Text::Heap(author),
        }
    }

    pub(crate) fn copy(title: &[u8], author: &[u8]) -> Option<Self> {
        Some(Self {
            title: copy(title)?,
            author: copy(author)?,
        })
    }
}

impl Services {
    // A missing book record falls back to the filename. A staging allocation
    // failure aborts the rebuild and leaves the old index in place.
    fn metadata(&self, path: &[u8], _xtc: bool) -> Result<Option<BookMetadata>, ()> {
        #[cfg(feature = "app-test")]
        {
            let (mut title, mut author) = (ptr::null(), ptr::null());
            let (mut title_len, mut author_len) = (0, 0);
            // SAFETY: The synthetic index fixtures lend both strings until the next lookup.
            unsafe {
                if !xp_test_card_metadata(
                    path.as_ptr(),
                    &mut title,
                    &mut title_len,
                    &mut author,
                    &mut author_len,
                ) {
                    return Ok(None);
                }
                return BookMetadata::copy(
                    super::bytes(title, title_len),
                    super::bytes(author, author_len),
                )
                .map(Some)
                .ok_or(());
            }
        }
        #[cfg(not(feature = "app-test"))]
        crate::app::home_library::metadata(&path[..path.len() - 1], _xtc)
    }
}

#[derive(Default)]
#[repr(C)]
pub struct Stats {
    pub books: u16,
    pub folders: u16,
    pub duplicates: u16,
    pub unreadable: u16,
    pub walk_ms: u32,
    pub unchanged: u16,
    pub added: u16,
    pub renamed: u16,
    pub removed: u16,
    pub enriched: u16,
    pub parsed: u16,
    pub reused: u16,
    pub replaced: bool,
    pub ranks_degraded: bool,
    pub dedup_degraded: bool,
    pub out_of_memory: bool,
}
impl Stats {
    fn allocation<T>(&mut self, result: Option<T>) -> Option<T> {
        if result.is_none() {
            self.out_of_memory = true;
        }
        result
    }
}
impl Services {
    #[inline(never)]
    fn service(&self, n: &mut u32) {
        *n = n.wrapping_add(1);
        if *n & 31 == 0 {
            self.delay();
        }
    }
}
struct Buffer<'a, T> {
    p: *mut T,
    n: usize,
    _marker: PhantomData<&'a mut T>,
}
impl<'a, T> Buffer<'a, T> {
    fn new(_s: &'a Services, n: usize) -> Option<Self> {
        let bytes = n.checked_mul(size_of::<T>())?;
        let p: *mut T = card::xp_card_zeroed(bytes.max(1)).cast();
        if p.is_null() {
            None
        } else {
            Some(Self {
                p,
                n,
                _marker: PhantomData,
            })
        }
    }
}
impl<T> Deref for Buffer<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        unsafe { slice::from_raw_parts(self.p, self.n) }
    }
}
impl<T> DerefMut for Buffer<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        unsafe { slice::from_raw_parts_mut(self.p, self.n) }
    }
}
impl<T> Drop for Buffer<'_, T> {
    fn drop(&mut self) {
        // SAFETY: This is the unique allocation returned by xp_card_zeroed.
        unsafe { card::xp_card_free(self.p.cast()) }
    }
}
fn pod<T>(value: &T) -> &[u8] {
    unsafe { slice::from_raw_parts(ptr::from_ref(value).cast(), size_of::<T>()) }
}
fn pod_mut<T>(value: &mut T) -> &mut [u8] {
    unsafe { slice::from_raw_parts_mut(ptr::from_mut(value).cast(), size_of::<T>()) }
}
struct Writer<'a, 'b> {
    file: &'b File<'a>,
    buffer: Option<Buffer<'a, u8>>,
    fill: usize,
    pos: usize,
    ok: bool,
}
impl<'a, 'b> Writer<'a, 'b> {
    fn new(s: &'a Services, file: &'b File<'a>) -> Self {
        Self {
            buffer: Buffer::new(s, 4096),
            fill: 0,
            pos: file.position(),
            ok: true,
            file,
        }
    }
    fn flush(&mut self) -> bool {
        if self.fill > 0 {
            self.ok &= self
                .buffer
                .as_ref()
                .and_then(|buffer| buffer.get(..self.fill))
                .is_some_and(|bytes| self.file.write(bytes));
            self.fill = 0;
        }
        self.ok
    }
    fn put(&mut self, data: &[u8]) {
        self.pos += data.len();
        let cap = self.buffer.as_ref().map_or(0, |b| b.len());
        if self.fill + data.len() > cap {
            self.flush();
        }
        if data.len() >= cap {
            self.ok &= self.file.write(data);
        } else if let Some(b) = self.buffer.as_mut() {
            b[self.fill..self.fill + data.len()].copy_from_slice(data);
            self.fill += data.len();
        }
    }
    fn pad(&mut self, s: &Services, at: u32, units: &mut u32) {
        static ZERO: [u8; 64] = [0; 64];
        while self.pos < (at as usize) {
            s.service(units);
            self.put(&ZERO[..(at as usize - self.pos).min(64)]);
        }
    }
}
impl Drop for Writer<'_, '_> {
    fn drop(&mut self) {
        self.flush();
    }
}
// C3 short strings plus their optional C terminator stay inline.
// Long paths and metadata use checked, phase-local storage.
enum Text {
    Inline { bytes: [u8; 16], len: u8 },
    Heap(Vec<u8>),
}
impl Text {
    fn new() -> Self {
        Self::Inline {
            bytes: [0; 16],
            len: 0,
        }
    }
    fn try_reserve(&mut self, additional: usize) -> Result<(), ()> {
        let required = self.len().checked_add(additional).ok_or(())?;
        match self {
            Self::Inline { .. } if required <= 16 => Ok(()),
            Self::Inline { bytes, len } => {
                let mut v = Vec::new();
                v.try_reserve_exact(required).map_err(|_| ())?;
                v.extend_from_slice(&bytes[..usize::from(*len)]);
                *self = Self::Heap(v);
                Ok(())
            }
            Self::Heap(v) => v.try_reserve_exact(additional).map_err(|_| ()),
        }
    }
    fn extend_from_slice(&mut self, data: &[u8]) {
        match self {
            Self::Inline { bytes, len } => {
                let start = usize::from(*len);
                bytes[start..start + data.len()].copy_from_slice(data);
                *len += data.len() as u8;
            }
            Self::Heap(v) => v.extend_from_slice(data),
        }
    }
    fn push(&mut self, byte: u8) {
        self.extend_from_slice(&[byte]);
    }
    fn truncate(&mut self, n: usize) {
        match self {
            Self::Inline { len, .. } => *len = usize::from(*len).min(n) as u8,
            Self::Heap(v) => v.truncate(n),
        }
    }
    fn clear(&mut self) {
        self.truncate(0);
    }
    fn resize(&mut self, n: usize, value: u8) {
        match self {
            Self::Inline { bytes, len } => {
                bytes[usize::from(*len)..n].fill(value);
                *len = n as u8;
            }
            Self::Heap(v) => v.resize(n, value),
        }
    }
}
impl Deref for Text {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Inline { bytes, len } => &bytes[..usize::from(*len)],
            Self::Heap(v) => v,
        }
    }
}
impl DerefMut for Text {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Inline { bytes, len } => &mut bytes[..usize::from(*len)],
            Self::Heap(v) => v,
        }
    }
}
// One iterative heapsort core serves all record types without allocating.
trait SortEntries {
    fn less(&mut self, a: usize, b: usize) -> bool;
    fn swap(&mut self, a: usize, b: usize);
}
#[inline(never)]
fn sort_entries(items: &mut dyn SortEntries, len: usize) {
    fn sift(items: &mut dyn SortEntries, mut root: usize, len: usize) {
        loop {
            let mut child = root * 2 + 1;
            if child >= len {
                return;
            }
            if child + 1 < len && items.less(child, child + 1) {
                child += 1;
            }
            if !items.less(root, child) {
                return;
            }
            items.swap(root, child);
            root = child;
        }
    }
    for root in (0..len / 2).rev() {
        sift(items, root, len);
    }
    for end in (1..len).rev() {
        items.swap(0, end);
        sift(items, 0, end);
    }
}
fn sort_by<T>(items: &mut [T], compare: impl FnMut(&T, &T) -> core::cmp::Ordering) {
    struct Entries<'a, T, F> {
        items: &'a mut [T],
        compare: F,
    }
    impl<T, F: FnMut(&T, &T) -> core::cmp::Ordering> SortEntries for Entries<'_, T, F> {
        fn less(&mut self, a: usize, b: usize) -> bool {
            (self.compare)(&self.items[a], &self.items[b]).is_lt()
        }
        fn swap(&mut self, a: usize, b: usize) {
            self.items.swap(a, b);
        }
    }
    let len = items.len();
    sort_entries(&mut Entries { items, compare }, len);
}
#[inline(never)]
fn copy(data: &[u8]) -> Option<Text> {
    let mut v = Text::new();
    v.try_reserve(data.len()).ok()?;
    v.extend_from_slice(data);
    Some(v)
}
fn path_join(folder: &[u8], name: &[u8]) -> Option<Text> {
    let folder = folder.strip_suffix(&[0]).unwrap_or(folder);
    let mut v = Text::new();
    let separator = usize::from(folder.last() != Some(&b'/'));
    v.try_reserve(folder.len() + name.len() + separator + 1)
        .ok()?;
    v.extend_from_slice(folder);
    if folder.last() != Some(&b'/') {
        v.push(b'/');
    }
    v.extend_from_slice(name);
    v.push(0);
    Some(v)
}
#[inline(never)]
fn transformed(data: &[u8], f: fn(&mut [u8]) -> usize) -> Option<Text> {
    let mut b = copy(data)?;
    let n = f(&mut b);
    b.truncate(n);
    Some(b)
}
fn ext(name: &[u8], suffix: &[u8]) -> bool {
    name.len() >= suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}
fn hidden(name: &[u8]) -> bool {
    name.first() == Some(&b'.') || crate::system_items::hidden_name(name)
}
fn root_name(path: &[u8]) -> &[u8] {
    path.strip_suffix(&[0])
        .unwrap_or(path)
        .split(|&b| b == b'/')
        .find(|part| !part.is_empty() && *part != b".")
        .unwrap_or_default()
}

fn resource_root(path: &[u8]) -> bool {
    let name = root_name(path);
    [
        b"fonts".as_slice(),
        b"dictionaries",
        b"plugins",
        b"sleep",
        b"sleep-overlay",
    ]
    .iter()
    .any(|root| name.eq_ignore_ascii_case(root))
}

pub fn book(path: &[u8]) -> bool {
    let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    if resource_root(path)
        || name.eq_ignore_ascii_case(b"my clippings.txt")
        || name.eq_ignore_ascii_case(b"crash_report.txt")
    {
        return false;
    }
    !path.split(|&c| c == b'/').any(|p| p != b"." && hidden(p)) && supported(path)
}
pub(super) fn supported(path: &[u8]) -> bool {
    [b".epub".as_slice(), b".txt", b".md", b".xtc", b".xtch"]
        .iter()
        .any(|e| ext(path, e))
}
struct Index<'a> {
    file: File<'a>,
    head: Header,
    failed: bool,
    opened: bool,
    out_of_memory: bool,
    output: Text,
}
impl<'a> Index<'a> {
    #[inline(never)]
    fn open(s: &'a Services, path: &[u8], stale: bool) -> Self {
        let file = s.read_open(path);
        let mut v = Self {
            file,
            head: Header::default(),
            failed: false,
            opened: false,
            out_of_memory: false,
            output: Text::new(),
        };
        if !v.file.valid() {
            v.failed = true;
            return v;
        }
        // Rebuild a short file. An I/O error on a complete index must preserve it.
        if v.file.size() < 64 {
            v.file.close();
            return v;
        }
        if v.file.read(pod_mut(&mut v.head)) != 64 {
            v.failed = true;
            v.file.close();
            return v;
        }
        let status = format::validate(&v.head, v.file.size(), stale);
        if status != 0 {
            log::info(c"index rejected: ", log::validity(status));
            v.file.close();
            return v;
        }
        v.opened = true;
        v
    }
    fn record(&mut self, n: u16, r: &mut Record) -> bool {
        {
            let h = self.head;
            reader::record(&h, self, n, r)
        }
    }
    fn hash(&mut self, r: &Record) -> Option<u64> {
        {
            let h = self.head;
            reader::hash(&h, self, r)
        }
    }
    fn blob(&mut self, r: &Record, field: u8) -> bool {
        self.output.clear();
        {
            let h = self.head;
            reader::blob(&h, self, r, field)
        }
    }
    #[inline(never)]
    fn close(&mut self) {
        self.file.close();
        self.opened = false;
    }
}
impl Read for Index<'_> {
    #[inline(never)]
    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        let ok = self.opened && self.file.at(u64::from(at), out);
        if !ok {
            self.failed = true;
        }
        ok
    }
    fn string(&mut self, at: u32, len: usize, append: bool) -> Option<u8> {
        if !append {
            self.output.clear();
        }
        let start = self.output.len();
        if self.output.try_reserve(len).is_err() {
            self.out_of_memory = true;
            self.failed = true;
            return None;
        }
        self.output.resize(start + len, 0);
        if len > 0 && !self.file.at(u64::from(at), &mut self.output[start..]) {
            self.failed = true;
            return None;
        }
        Some(self.output.last().copied().unwrap_or(0))
    }
    fn append(&mut self, b: &[u8]) {
        if self.output.try_reserve(b.len()).is_ok() {
            self.output.extend_from_slice(b);
        }
    }
    fn fail(&mut self) {
        self.failed = true;
    }
}
fn recover(s: &Services) -> bool {
    if !s.exists(BACKUP) {
        return true;
    }
    if !s.exists(INDEX) {
        if s.rename(BACKUP, INDEX) {
            log::info(c"restored previous index after interrupted install", c"");
            return true;
        }
        log::error(c"cannot restore /.crosspoint/library.bak; rebuild deferred");
        return false;
    }
    let mut candidate = Index::open(s, INDEX, false);
    if candidate.opened {
        candidate.close();
        if s.remove(BACKUP) {
            return true;
        }
        log::error(c"cannot remove stale backup; rebuild deferred");
        return false;
    }
    if candidate.failed {
        log::error(c"cannot read live index during recovery");
        return false;
    }
    candidate.close();
    candidate = Index::open(s, BACKUP, false);
    if candidate.opened {
        candidate.close();
        if !s.remove(INDEX) || !s.rename(BACKUP, INDEX) {
            log::error(c"validated backup could not replace an invalid live index");
            return false;
        }
        log::info(c"restored previous index after interrupted install", c"");
        return true;
    }
    if candidate.failed {
        log::error(c"cannot read backup index during recovery");
        return false;
    }
    candidate.close();
    if !s.remove(BACKUP) {
        log::error(c"invalid stale backup cannot be removed; rebuild deferred");
        return false;
    }
    true
}
fn install(s: &Services) -> bool {
    let previous = s.exists(INDEX);
    if s.exists(BACKUP) && !s.remove(BACKUP) {
        log::error(c"cannot remove stale backup; keeping the live index");
        s.remove(NEW);
        return false;
    }
    if previous && !s.rename(INDEX, BACKUP) {
        log::error(c"cannot stage previous index for replacement");
        s.remove(NEW);
        return false;
    }
    if !s.rename(NEW, INDEX) {
        log::error(c"rename /.crosspoint/library.new -> /.crosspoint/library.idx failed");
        if previous && !s.rename(BACKUP, INDEX) {
            log::error(
                c"previous index rollback failed; backup retained at /.crosspoint/library.bak",
            );
        }
        s.remove(NEW);
        return false;
    }
    if previous && !s.remove(BACKUP) {
        log::error(c"new index installed but stale backup cleanup failed");
    }
    true
}
// Marker creation can fail even when the book transfer succeeded.
static DIRTY_IN_MEMORY: AtomicBool = AtomicBool::new(false);
pub fn dirty() -> bool {
    DIRTY_IN_MEMORY.load(Ordering::Relaxed) || card::Card::<0>::new().exists(DIRTY)
}
pub fn mark_dirty() {
    let s = card::Card::<1>::new();
    if s.exists(DIRTY) {
        return;
    }
    if !s.exists(CACHE) && !s.mkdir(CACHE) {
        log::error(c"cannot create cache directory for dirty marker");
        DIRTY_IN_MEMORY.store(true, Ordering::Relaxed);
        return;
    }
    let marker = s.write_open(DIRTY);
    if !marker.valid() {
        log::error(c"cannot create dirty marker");
        DIRTY_IN_MEMORY.store(true, Ordering::Relaxed);
    }
}
fn clear_dirty(s: &Services) {
    DIRTY_IN_MEMORY.store(false, Ordering::Relaxed);
    if s.exists(DIRTY) && !s.remove(DIRTY) {
        log::error(c"cannot clear dirty marker");
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Staged {
    record: Record,
    hash: u64,
    name: [u8; 255],
    author_len: u8,
    author: [u8; 128],
    title_len: u8,
    title: [u8; 255],
}
const STAGE_STRIDE: usize = size_of::<Staged>();
const AUTHOR_LEN_OFFSET: usize = core::mem::offset_of!(Staged, author_len);
const AUTHOR_OFFSET: usize = core::mem::offset_of!(Staged, author);
const MTIME_OFFSET: usize = core::mem::offset_of!(Record, mtime);
#[repr(C)]
#[derive(Clone, Copy)]
struct Prior {
    hash: u64,
    size: u32,
    seen: u16,
    ordinal: u16,
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    key: [u8; 12],
    ordinal: u16,
}
#[repr(C)]
struct Spelling {
    text: [u8; 128],
    ordinal: u16,
    count: u16,
    len: u8,
}
const _: () = assert!(
    size_of::<Staged>() == 776
        && size_of::<Prior>() == 16
        && size_of::<Key>() == 14
        && size_of::<Spelling>() == 134
);
struct Walk<'a, 'b> {
    s: &'a Services,
    entry: Buffer<'a, Staged>,
    name: Buffer<'a, u8>,
    dedup: Option<Buffer<'a, u64>>,
    active: usize,
    prior: Option<Buffer<'a, Prior>>,
    previous: Option<Index<'a>>,
    stats: &'b mut Stats,
    books: u16,
    folders: u16,
    folder_bytes: u32,
    next_seen: u16,
    reused: u16,
    enriched: u16,
    duplicates: u16,
    unreadable: u16,
    degraded: bool,
    metadata: bool,
    failed: bool,
    units: u32,
}
impl Walk<'_, '_> {
    #[inline(never)]
    fn load_prior(&mut self, units: &mut u32) -> Option<usize> {
        let s = self.s;
        let mut prior_count = 0;
        if s.exists(INDEX) {
            let index = self.previous.insert(Index::open(s, INDEX, true));
            if index.opened {
                self.next_seen = index.head.next_seen;
                prior_count = index.head.books as usize;
                let Some(mut list) = Buffer::<Prior>::new(s, prior_count.max(1)) else {
                    self.stats.out_of_memory = true;
                    log::error(c"prior index array alloc failed");
                    return None;
                };
                for i in 0..prior_count {
                    s.service(units);
                    let mut r = Record::default();
                    if !index.record(i as u16, &mut r) {
                        log::number(c"prior index read failed at record ", i as u32, c"");
                        return None;
                    }
                    let Some(hash) = index.hash(&r) else {
                        log::number(c"prior index read failed at record ", i as u32, c"");
                        return None;
                    };
                    list[i] = Prior {
                        hash,
                        size: r.size,
                        seen: r.seen,
                        ordinal: i as u16,
                    };
                }
                list.n = prior_count;
                sort_by(&mut list[..prior_count], |a, b| {
                    (a.hash, a.ordinal & 0x7fff).cmp(&(b.hash, b.ordinal & 0x7fff))
                });
                self.prior = Some(list);
            } else if index.failed {
                log::error(c"cannot read previous index; rebuild deferred");
                return None;
            } else {
                self.previous = None;
            }
        }
        Some(prior_count)
    }
    #[inline(never)]
    fn stage(
        &mut self,
        out: &mut Writer<'_, '_>,
        name: &[u8],
        size: u32,
        folder: u16,
        path: &[u8],
        mtime: u32,
    ) -> Option<()> {
        self.s.service(&mut self.units);
        let entry = self.entry.first_mut()?;
        let hash = xp_core::fnv1a64(&path[..path.len() - 1]);
        let prior = self.prior.as_ref().and_then(|p| {
            let start = p.partition_point(|p| p.hash < hash);
            (start..p.len())
                .take_while(|&i| p[i].hash == hash)
                .find(|&i| p[i].ordinal & 0x8000 == 0)
        });
        let stem = name
            .iter()
            .rposition(|&c| c == b'.')
            .filter(|&i| i != 0)
            .unwrap_or(name.len());
        let mut title = self.stats.allocation(copy(&name[..stem]))?;
        let mut author = Text::new();
        let (mut title_book, mut author_book) = (false, false);
        let mut title_staged = false;
        unsafe {
            ptr::write_bytes(ptr::from_mut(entry).cast::<u8>(), 0, size_of::<Staged>());
        }
        entry.hash = hash;
        let xtc = ext(name, b".xtc") || ext(name, b".xtch");
        let expected = self.metadata && (ext(name, b".epub") || xtc);
        let mut reuse = false;
        let mut r = Record::default();
        if let Some(i) = prior {
            let old = self.prior.as_ref()?[i];
            let previous = self.previous.as_mut()?;
            if !previous.record(old.ordinal & 0x7fff, &mut r) {
                return None;
            }
            reuse = old.size == size
                && mtime != 0
                && r.mtime == mtime
                && previous.head.fold == 5
                && previous.head.metadata == u8::from(self.metadata)
                && r.metadata == u8::from(expected);
            if reuse {
                if !previous.blob(&r, 2) {
                    return None;
                }
                author = self.stats.allocation(copy(&previous.output))?;
                let has_title = previous.blob(&r, 1) && !previous.output.is_empty();
                if !has_title && previous.failed {
                    return None;
                }
                entry.record = r;
                author_book = !author.is_empty();
                if has_title {
                    title = self.stats.allocation(copy(&previous.output))?;
                    title_book = true;
                }
                self.stats.reused += 1;
            }
        }
        if !reuse && expected {
            self.stats.parsed += 1;
            let loaded = self.stats.allocation(self.s.metadata(path, xtc).ok())?;
            entry.record.metadata = if loaded.is_some() { 1 } else { 2 };
            if let Some(book) = loaded {
                if !book.title.is_empty() {
                    // Retain the on-disk prefix before folding the owned title in place.
                    let mut title = book.title;
                    let e = &mut *entry;
                    let shown = title.len().min(255);
                    e.title_len = shown as u8;
                    e.title[..shown].copy_from_slice(&title[..shown]);
                    let folded = text::fold(&mut title);
                    let n = xp_core::utf8::safe_truncate(&title[..folded.min(96)]);
                    e.record.fold_len = n as u8;
                    e.record.fold[..n].copy_from_slice(&title[..n]);
                    title_book = true;
                    title_staged = true;
                }
                author = book.author;
                author_book = !author.is_empty();
            }
            if !title_book && !author_book {
                log::missing(path);
            }
        }
        if !author.is_empty()
            && &*self.stats.allocation(transformed(&author, text::fold))? == b"unknown"
        {
            author.clear();
            author_book = false;
        }
        if title_book || author_book {
            self.enriched += 1;
        }
        let e = &mut *entry;
        e.record.size = size;
        e.record.mtime = mtime;
        e.record.folder = folder;
        e.record.name_len = name.len() as u8;
        if let Some(i) = prior {
            let old = &mut self.prior.as_mut()?[i];
            old.ordinal |= 0x8000;
            e.record.seen = old.seen;
            self.reused += 1;
        } else {
            e.record.seen = u16::MAX;
        }
        if title_book && !title_staged {
            let n = title.len().min(255);
            e.title_len = n as u8;
            e.title[..n].copy_from_slice(&title[..n]);
        }
        if !reuse {
            if !title_staged {
                let folded = self.stats.allocation(transformed(&title, text::fold))?;
                let n = xp_core::utf8::safe_truncate(&folded[..folded.len().min(96)]);
                e.record.fold_len = n as u8;
                e.record.fold[..n].copy_from_slice(&folded[..n]);
            }
            let key = self.stats.allocation(transformed(&author, text::author))?;
            e.record.author_len = key.len().min(12) as u8;
            e.record.author[..usize::from(e.record.author_len)]
                .copy_from_slice(&key[..usize::from(e.record.author_len)]);
        }
        e.name[..name.len()].copy_from_slice(name);
        let display = self.stats.allocation(transformed(&author, text::clean))?;
        let n = display.len().min(128);
        e.author_len = n as u8;
        e.author[..n].copy_from_slice(&display[..n]);
        out.put(pod(e));
        self.books += 1;
        Some(())
    }
    fn walk(
        &mut self,
        dir: File<'_>,
        path: &[u8],
        depth: u8,
        out: &mut Writer<'_, '_>,
        folders: &File<'_>,
    ) {
        if self.failed || depth > 5 || self.books >= 4096 {
            return;
        }
        let base = self.active;
        self.walk_dir(dir, path, depth, out, folders, base);
        self.active = base;
    }
    fn walk_dir(
        &mut self,
        dir: File<'_>,
        path: &[u8],
        depth: u8,
        out: &mut Writer<'_, '_>,
        folders: &File<'_>,
        base: usize,
    ) {
        if !dir.valid() || !dir.directory() {
            return;
        }
        dir.rewind();
        let mut emitted = false;
        let mut folder = 0;
        loop {
            let mut e = dir.next();
            if !e.valid() {
                break;
            }
            self.s.service(&mut self.units);
            if self.failed || self.books >= 4096 {
                break;
            }
            self.name[0] = 0;
            e.name(&mut self.name);
            let is_dir = e.directory();
            let size = if is_dir { 0 } else { e.size() as u32 };
            let mtime = if is_dir { 0 } else { e.time() };
            if !is_dir {
                e.close();
            }
            let len = self.name.iter().position(|&b| b == 0).unwrap_or(512);
            if len == 0 || hidden(&self.name[..len]) {
                continue;
            }
            let Some(name) = self.stats.allocation(copy(&self.name[..len])) else {
                self.failed = true;
                break;
            };
            if is_dir {
                if depth >= 5 {
                    continue;
                }
                let Some(child) = self.stats.allocation(path_join(path, &name)) else {
                    self.failed = true;
                    return;
                };
                if resource_root(&child) {
                    continue;
                }
                // SdFat trims leading spaces and trailing spaces or dots during lookup.
                if name.first() == Some(&b' ') || matches!(name.last(), Some(b' ' | b'.')) {
                    e.close();
                    e = self.s.open(card::terminated(&child));
                }
                self.walk(e, &child, depth + 1, out, folders);
                if self.failed || self.books >= 4096 {
                    return;
                }
                continue;
            }
            if !book(&name) {
                continue;
            }
            if size == 0 || name.len() > 255 || path.len() - 1 > 255 {
                self.unreadable += 1;
                continue;
            }
            let mut hash = 2166136261u32;
            for &b in name.iter() {
                hash = (hash ^ u32::from(b)).wrapping_mul(16777619);
            }
            let key = (u64::from(hash) << 32) | u64::from(size);
            if let Some(keys) = self.dedup.as_mut() {
                let slot = base + keys[base..self.active].partition_point(|&k| k < key);
                if slot < self.active && keys[slot] == key {
                    self.duplicates += 1;
                    continue;
                }
                if self.active < 1024 {
                    keys.copy_within(slot..self.active, slot + 1);
                    keys[slot] = key;
                    self.active += 1;
                } else if !self.degraded {
                    log::info(
                        c"duplicate detection capped at 1024 entries in ",
                        card::terminated(path),
                    );
                    self.degraded = true;
                }
            }
            if !emitted {
                folder = self.folders;
                let n = (path.len() - 1) as u8;
                if !folders.write(&[n]) || !folders.write(&path[..n as usize]) {
                    log::stage_failed(path);
                    self.failed = true;
                    break;
                }
                self.folder_bytes += 1 + u32::from(n);
                self.folders += 1;
                emitted = true;
            }
            let Some(full) = self.stats.allocation(path_join(path, &name)) else {
                self.failed = true;
                break;
            };
            if self.stage(out, &name, size, folder, &full, mtime).is_none() {
                self.failed = true;
                break;
            }
        }
    }
}
fn stage_read(file: &File<'_>, failed: &mut bool, offset: u64, out: &mut [u8]) -> bool {
    if *failed {
        return false;
    }
    if !file.at(offset, out) || (out.len() == STAGE_STRIDE && out[AUTHOR_LEN_OFFSET] > 128) {
        log::number(c"record stage read failed at ", offset as u32, c"");
        *failed = true;
        return false;
    }
    true
}
fn blob_size(e: &Staged, c: &Staged) -> u32 {
    8 + u32::from(e.record.name_len)
        + 1
        + u32::from(c.author_len)
        + 1
        + u32::from(e.title_len)
        + 1
        + u32::from(e.author_len)
}
fn emit(
    s: &Services,
    head: &mut Header,
    order: &[u16],
    seen: &[u16],
    rankable: bool,
    stats: &mut Stats,
) -> bool {
    let n = usize::from(head.books);
    let mut units = 0;
    let Some(mut arrival) = Buffer::<u16>::new(s, n.max(1)) else {
        stats.out_of_memory = true;
        log::error(c"arrival order array alloc failed");
        return false;
    };
    let mut stage = s.read_open(STAGE);
    if !stage.valid() {
        return false;
    }
    let mut out = s.write_open(NEW);
    if !out.valid() {
        return false;
    }
    let mut writer = Writer::new(s, &out);
    let mut failed = false;
    writer.put(pod(head));
    writer.pad(s, head.folder_start, &mut units);
    {
        let mut folders = s.read_open(FOLDERS);
        if folders.valid() {
            let mut buf = [0; 256];
            let mut copied = 0;
            loop {
                let got = folders.read(&mut buf);
                if got <= 0 {
                    if got < 0 {
                        failed = true;
                    }
                    break;
                }
                s.service(&mut units);
                writer.put(&buf[..got as usize]);
                copied += got as u32;
            }
            folders.close();
            if copied != head.folder_len {
                log::short(copied, head.folder_len);
                failed = true;
            }
        } else {
            log::error(c"folder stage unreadable: /.crosspoint/library.stage.f");
            failed = true;
        }
    }
    if !failed {
        writer.pad(s, head.record_start, &mut units);
    }
    if failed {
        log::error(c"emit failed while copying the folder stage");
        drop(writer);
        stage.close();
        out.close();
        s.remove(NEW);
        return false;
    }
    if rankable && n > 1 {
        log::sort(c"author", (n * 14) as u32);
    }
    let mut authors = if rankable && n > 1 {
        Buffer::<Key>::new(s, n)
    } else {
        None
    };
    if let Some(keys) = authors.as_mut() {
        for i in 0..n {
            s.service(&mut units);
            let mut r = Record::default();
            if !stage_read(
                &stage,
                &mut failed,
                u64::from(order[i]) * STAGE_STRIDE as u64,
                pod_mut(&mut r),
            ) {
                break;
            }
            keys[i].key = if r.author_len == 0 {
                [255; 12]
            } else {
                let mut k = [0; 12];
                let len = usize::from(r.author_len).min(12);
                k[..len].copy_from_slice(&r.author[..len]);
                k
            };
            keys[i].ordinal = i as u16;
        }
        if !failed {
            s.delay();
            sort_by(&mut keys[..], Ord::cmp);
            s.delay();
        }
    } else if n > 1 {
        stats.ranks_degraded = true;
    }
    let mut canonical = if authors.is_some() && n > 1 {
        Buffer::<u16>::new(s, n)
    } else {
        None
    };
    let mut spelling = None;
    if let Some(c) = canonical.as_mut() {
        for (i, v) in c.iter_mut().enumerate() {
            s.service(&mut units);
            *v = i as u16;
        }
        spelling = Buffer::<Spelling>::new(s, 16);
    } else if authors.is_some() && n > 1 {
        log::error(c"canonical author array alloc failed; author order degraded");
        stats.ranks_degraded = true;
    }
    if canonical.is_some() && spelling.is_none() {
        log::error(c"author spelling scratch alloc failed; spelling harmonisation skipped");
        stats.ranks_degraded = true;
    }
    if let (Some(keys), Some(c), Some(scratch)) =
        (authors.as_ref(), canonical.as_mut(), spelling.as_mut())
    {
        let mut start = 0;
        while !failed && start < n {
            s.service(&mut units);
            let mut end = start + 1;
            while end < n && keys[end].key == keys[start].key {
                s.service(&mut units);
                end += 1;
            }
            if keys[start].key[0] != 255 && end - start > 1 {
                let mut count = 0;
                for key in &keys[start..end] {
                    s.service(&mut units);
                    let ord = key.ordinal;
                    let offset = u64::from(order[ord as usize]) * STAGE_STRIDE as u64;
                    let mut len = [0];
                    if !stage_read(
                        &stage,
                        &mut failed,
                        offset + AUTHOR_LEN_OFFSET as u64,
                        &mut len,
                    ) {
                        break;
                    }
                    if len[0] == 0 {
                        continue;
                    }
                    let mut text = [0; 128];
                    let want = usize::from(len[0]).min(128);
                    if !stage_read(
                        &stage,
                        &mut failed,
                        offset + AUTHOR_OFFSET as u64,
                        &mut text[..want],
                    ) {
                        break;
                    }
                    if let Some(i) = (0..count).find(|&i| {
                        scratch[i].len as usize == want && scratch[i].text[..want] == text[..want]
                    }) {
                        scratch[i].count += 1;
                    } else if count < 16 {
                        scratch[count].text[..want].copy_from_slice(&text[..want]);
                        scratch[count].ordinal = ord;
                        scratch[count].count = 1;
                        scratch[count].len = want as u8;
                        count += 1;
                    }
                }
                let best = (0..count).min_by(|&a, &b| {
                    scratch[b]
                        .count
                        .cmp(&scratch[a].count)
                        .then(scratch[a].len.cmp(&scratch[b].len))
                        .then(
                            scratch[a].text[..scratch[a].len as usize]
                                .cmp(&scratch[b].text[..scratch[b].len as usize]),
                        )
                });
                let best = best.map_or(keys[start].ordinal, |i| scratch[i].ordinal);
                for key in &keys[start..end] {
                    s.service(&mut units);
                    c[key.ordinal as usize] = best;
                }
            }
            start = end;
        }
    }
    if !failed {
        if let (Some(keys), Some(c)) = (authors.as_mut(), canonical.as_ref()) {
            for i in 0..n {
                s.service(&mut units);
                let offset = u64::from(order[c[i] as usize]) * STAGE_STRIDE as u64;
                let mut len = [0];
                let mut author = [0; 128];
                if !stage_read(
                    &stage,
                    &mut failed,
                    offset + AUTHOR_LEN_OFFSET as u64,
                    &mut len,
                ) {
                    break;
                }
                if len[0] > 0
                    && !stage_read(
                        &stage,
                        &mut failed,
                        offset + AUTHOR_OFFSET as u64,
                        &mut author[..usize::from(len[0]).min(128)],
                    )
                {
                    break;
                }
                let key = if len[0] == 0 {
                    Some(Text::new())
                } else {
                    transformed(&author[..usize::from(len[0]).min(128)], text::surname)
                };
                let Some(key) = stats.allocation(key) else {
                    failed = true;
                    break;
                };
                keys[i].key = if key.is_empty() {
                    [255; 12]
                } else {
                    let mut k = [0; 12];
                    let size = key.len().min(12);
                    k[..size].copy_from_slice(&key[..size]);
                    k
                };
                keys[i].ordinal = i as u16;
            }
            if !failed {
                s.delay();
                sort_by(&mut keys[..], Ord::cmp);
                s.delay();
            }
        }
    }
    if rankable {
        for (i, v) in arrival[..n].iter_mut().enumerate() {
            *v = i as u16;
        }
        if n > 1 {
            let mut times = Buffer::<u32>::new(s, n);
            if let Some(t) = times.as_mut() {
                for i in 0..n {
                    s.service(&mut units);
                    if !stage_read(
                        &stage,
                        &mut failed,
                        u64::from(order[i]) * STAGE_STRIDE as u64 + MTIME_OFFSET as u64,
                        pod_mut(&mut t[i]),
                    ) {
                        break;
                    }
                }
            } else {
                log::number(
                    c"OOM: ",
                    (n * 4) as u32,
                    c"-byte mtime array, arrival falls back to firstSeen",
                );
            }
            if !failed {
                s.delay();
                sort_by(&mut arrival[..n], |&a, &b| {
                    times
                        .as_ref()
                        .map_or(core::cmp::Ordering::Equal, |t| {
                            t[a as usize].cmp(&t[b as usize])
                        })
                        .then(
                            seen[order[a as usize] as usize].cmp(&seen[order[b as usize] as usize]),
                        )
                        .then(a.cmp(&b))
                });
                s.delay();
            }
        }
    } else {
        for (i, &ord) in order.iter().enumerate() {
            s.service(&mut units);
            arrival[ord as usize] = i as u16;
        }
        log::unsorted(n as u32);
        stats.ranks_degraded = true;
    }
    if failed {
        log::error(c"emit failed while reading the record stage");
        drop(writer);
        stage.close();
        out.close();
        s.remove(NEW);
        return false;
    }
    let Some(mut staged) = Buffer::<Staged>::new(s, 2) else {
        stats.out_of_memory = true;
        log::error(c"staging buffers alloc failed");
        drop(writer);
        out.close();
        s.remove(NEW);
        return false;
    };
    let [entry, canonical_entry] = &mut *staged else {
        return false;
    };
    let mut cursor = 0;
    for (i, &ord) in order.iter().enumerate() {
        s.service(&mut units);
        if !stage_read(
            &stage,
            &mut failed,
            u64::from(ord) * STAGE_STRIDE as u64,
            pod_mut(entry),
        ) {
            break;
        }
        entry.record.name_off = cursor;
        let from = canonical.as_ref().map_or(i, |c| c[i] as usize);
        if !stage_read(
            &stage,
            &mut failed,
            u64::from(order[from]) * STAGE_STRIDE as u64,
            pod_mut(canonical_entry),
        ) {
            break;
        }
        cursor += blob_size(entry, canonical_entry);
        entry.record.seen = seen[ord as usize];
        writer.put(pod(&entry.record));
    }
    if !failed {
        writer.pad(s, head.perm_start, &mut units);
    }
    for k in 0..n {
        s.service(&mut units);
        let ord = authors.as_ref().map_or(k as u16, |a| a[k].ordinal);
        if !failed {
            writer.put(&ord.to_le_bytes());
        }
    }
    for k in 0..n {
        s.service(&mut units);
        if !failed {
            writer.put(&arrival[k].to_le_bytes());
        }
    }
    if !failed {
        writer.pad(s, head.name_start, &mut units);
    }
    let mut written_blob = 0;
    for (i, &ord) in order.iter().enumerate() {
        s.service(&mut units);
        if !stage_read(
            &stage,
            &mut failed,
            u64::from(ord) * STAGE_STRIDE as u64,
            pod_mut(entry),
        ) {
            break;
        }
        writer.put(&entry.hash.to_le_bytes());
        writer.put(&entry.name[..entry.record.name_len as usize]);
        let from = canonical.as_ref().map_or(i, |c| c[i] as usize);
        if !stage_read(
            &stage,
            &mut failed,
            u64::from(order[from]) * STAGE_STRIDE as u64,
            pod_mut(canonical_entry),
        ) {
            break;
        }
        writer.put(&[canonical_entry.author_len]);
        if canonical_entry.author_len > 0 {
            writer.put(&canonical_entry.author[..canonical_entry.author_len as usize]);
        }
        writer.put(&[entry.title_len]);
        if entry.title_len > 0 {
            writer.put(&entry.title[..entry.title_len as usize]);
        }
        writer.put(&[entry.author_len]);
        if entry.author_len > 0 {
            writer.put(&entry.author[..entry.author_len as usize]);
        }
        written_blob += blob_size(entry, canonical_entry);
    }
    head.name_len = written_blob;
    head.size = head.name_start + written_blob;
    stage.close();
    let written = writer.pos as u32;
    if !writer.flush() {
        failed = true;
    }
    drop(writer);
    head.flags = u8::from(stats.ranks_degraded) | (u8::from(stats.dedup_degraded) << 1);
    if !out.seek(0) || !out.write(pod(head)) {
        failed = true;
    }
    let closed = out.close();
    if failed || written != head.size || !closed {
        log::incomplete(failed, closed, written, head.size);
        if closed {
            s.remove(NEW);
        }
        return false;
    }
    install(s)
}
fn cleanup(s: &Services) {
    s.remove(STAGE);
    s.remove(FOLDERS);
}
#[repr(u8)]
pub enum BuildResult {
    Failed,
    Unchanged,
    EmitFailed,
    Installed,
}
#[inline(never)]
pub fn rebuild(root: &[u8], stats: &mut Stats, metadata: bool) -> bool {
    let card = Services::new();
    let result = build(&card, root, stats, metadata);
    if matches!(result, BuildResult::EmitFailed | BuildResult::Installed) {
        log::summary(stats);
    }
    if matches!(result, BuildResult::Installed) {
        clear_dirty(&card);
    }
    matches!(result, BuildResult::Unchanged | BuildResult::Installed)
}

fn build(s: &Services, root: &[u8], stats: &mut Stats, metadata: bool) -> BuildResult {
    let start = s.now();
    let mut units = 0;
    *stats = Stats::default();
    s.mkdir(CACHE);
    if !recover(s) {
        return BuildResult::Failed;
    }
    cleanup(s);
    let Some(name) = Buffer::<u8>::new(s, 512) else {
        stats.out_of_memory = true;
        log::number(c"name buffer alloc failed (", 512, c" bytes)");
        return BuildResult::Failed;
    };
    let Some(entry) = Buffer::<Staged>::new(s, 1) else {
        stats.out_of_memory = true;
        log::number(
            c"staging record alloc failed (",
            STAGE_STRIDE as u32,
            c" bytes)",
        );
        return BuildResult::Failed;
    };
    let dedup = Buffer::<u64>::new(s, 1024);
    if dedup.is_none() {
        log::error(c"dedup key buffer alloc failed; continuing without duplicate detection");
    }
    let mut walk = Walk {
        s,
        entry,
        name,
        degraded: dedup.is_none(),
        dedup,
        active: 0,
        prior: None,
        previous: None,
        stats,
        books: 0,
        folders: 0,
        folder_bytes: 0,
        next_seen: 0,
        reused: 0,
        enriched: 0,
        duplicates: 0,
        unreadable: 0,
        metadata,
        failed: false,
        units: 0,
    };
    let Some(prior_count) = walk.load_prior(&mut units) else {
        return BuildResult::Failed;
    };
    let mut stage = s.write_open(STAGE);
    let mut folders = if stage.valid() {
        s.write_open(FOLDERS)
    } else {
        s.closed()
    };
    if !stage.valid() || !folders.valid() {
        log::error(c"cannot open staging files");
        return BuildResult::Failed;
    }
    log::phase(c"prepare/prior", s.now().wrapping_sub(start));
    let walk_start = s.now();
    let flushed = {
        let mut writer = Writer::new(s, &stage);
        let root = if root != b"\0" && root_name(root).is_empty() {
            b"/\0"
        } else {
            root
        };
        if !resource_root(root) {
            walk.walk(
                s.open(card::terminated(root)),
                root,
                0,
                &mut writer,
                &folders,
            );
        }
        writer.flush()
    };
    let stage_closed = stage.close();
    let folders_closed = folders.close();
    log::phase(c"walk/metadata/stage", s.now().wrapping_sub(walk_start));
    if walk.failed || !flushed || !stage_closed || !folders_closed {
        if walk.previous.as_ref().is_some_and(|p| p.out_of_memory) {
            walk.stats.out_of_memory = true;
        }
        log::error(c"staging failed; keeping the previous index");
        cleanup(s);
        return BuildResult::Failed;
    }
    walk.stats.books = walk.books;
    walk.stats.folders = walk.folders;
    walk.stats.duplicates = walk.duplicates;
    walk.stats.unreadable = walk.unreadable;
    walk.stats.dedup_degraded = walk.degraded;
    walk.stats.unchanged = walk.reused;
    walk.stats.enriched = walk.enriched;
    if walk.previous.is_some()
        && walk.books as usize == prior_count
        && walk.reused as usize == prior_count
        && walk.stats.reused as usize == prior_count
        && walk.unreadable == 0
    {
        if let Some(previous) = walk.previous.as_mut() {
            previous.close();
        }
        cleanup(s);
        walk.stats.walk_ms = s.now().wrapping_sub(start);
        log::unchanged(walk.stats);
        clear_dirty(s);
        return BuildResult::Unchanged;
    }
    let reconcile = s.now();
    let n = walk.books as usize;
    let Some(mut seen) = Buffer::<u16>::new(s, n.max(1)) else {
        walk.stats.out_of_memory = true;
        log::error(c"firstSeen array alloc failed");
        cleanup(s);
        return BuildResult::Failed;
    };
    if n > 0 {
        if let Some(p) = walk.prior.as_mut() {
            sort_by(&mut p[..prior_count], |a, b| {
                (a.size, a.ordinal & 0x7fff).cmp(&(b.size, b.ordinal & 0x7fff))
            });
        }
        let mut read = s.read_open(STAGE);
        if !read.valid() {
            log::error(c"firstSeen reconciliation: cannot reopen the stage");
            cleanup(s);
            return BuildResult::Failed;
        }
        for i in 0..n {
            s.service(&mut units);
            let mut r = Record::default();
            if !read.at((i * STAGE_STRIDE) as u64, pod_mut(&mut r)) {
                log::number(
                    c"firstSeen reconciliation: short read at record ",
                    i as u32,
                    c"",
                );
                read.close();
                cleanup(s);
                return BuildResult::Failed;
            }
            if r.seen != u16::MAX {
                seen[i] = r.seen;
                continue;
            }
            let renamed = walk.prior.as_mut().and_then(|p| {
                let start = p[..prior_count].partition_point(|p| p.size < r.size);
                p[start..prior_count]
                    .iter_mut()
                    .take_while(|p| p.size == r.size)
                    .find(|p| p.ordinal & 0x8000 == 0)
            });
            if let Some(p) = renamed {
                p.ordinal |= 0x8000;
                seen[i] = p.seen;
                walk.stats.renamed += 1;
            } else {
                seen[i] = walk.next_seen;
                walk.next_seen = walk.next_seen.wrapping_add(1);
                walk.stats.added += 1;
            }
        }
        if !read.close() {
            log::error(c"firstSeen reconciliation: stage close failed");
            cleanup(s);
            return BuildResult::Failed;
        }
        for q in 0..prior_count {
            s.service(&mut units);
            if walk
                .prior
                .as_ref()
                .is_some_and(|p| p[q].ordinal & 0x8000 == 0)
            {
                walk.stats.removed += 1;
            }
        }
    }
    log::phase(c"reconcile", s.now().wrapping_sub(reconcile));
    let title_start = s.now();
    let mut head = Header {
        books: walk.books,
        folders: walk.folders,
        next_seen: walk.next_seen,
        metadata: u8::from(metadata),
        ..Header::default()
    };
    format::layout(&mut head, walk.folder_bytes, 0);
    drop(walk);
    let Some(mut order) = Buffer::<u16>::new(s, n.max(1)) else {
        stats.out_of_memory = true;
        log::number(c"order array alloc failed (", n as u32, c" books)");
        cleanup(s);
        return BuildResult::Failed;
    };
    for (i, v) in order[..n].iter_mut().enumerate() {
        s.service(&mut units);
        *v = i as u16;
    }
    let mut rankable = true;
    if n > 1 {
        log::sort(c"title", (n * 14) as u32);
        if let Some(mut keys) = Buffer::<Key>::new(s, n) {
            let mut file = s.read_open(STAGE);
            if !file.valid() {
                log::error(c"title sort: cannot reopen the record stage");
                cleanup(s);
                return BuildResult::Failed;
            }
            for i in 0..n {
                s.service(&mut units);
                let mut r = Record::default();
                if !file.at((i * STAGE_STRIDE) as u64, pod_mut(&mut r)) {
                    log::number(
                        c"title sort: record stage read failed at ",
                        (i * STAGE_STRIDE) as u32,
                        c"",
                    );
                    file.close();
                    cleanup(s);
                    return BuildResult::Failed;
                }
                let len = usize::from(r.fold_len).min(12);
                keys[i].key = [0; 12];
                keys[i].key[..len].copy_from_slice(&r.fold[..len]);
                keys[i].ordinal = i as u16;
            }
            if !file.close() {
                log::error(c"title sort: stage close failed");
                cleanup(s);
                return BuildResult::Failed;
            }
            s.delay();
            sort_by(&mut keys[..], Ord::cmp);
            s.delay();
            for i in 0..n {
                s.service(&mut units);
                order[i] = keys[i].ordinal;
            }
        } else {
            stats.ranks_degraded = true;
            rankable = false;
            log::error(c"sort skipped: key array alloc failed");
        }
    }
    log::phase(c"title order", s.now().wrapping_sub(title_start));
    let emit_start = s.now();
    let ok = emit(s, &mut head, &order[..n], &seen[..n], rankable, stats);
    log::phase(c"author/orders/emit", s.now().wrapping_sub(emit_start));
    cleanup(s);
    stats.walk_ms = s.now().wrapping_sub(start);
    stats.replaced = ok;
    if ok {
        BuildResult::Installed
    } else {
        BuildResult::EmitFailed
    }
}

// Pointer type in the old plugin and OPDS tables. Only the scripted host
// fixtures still supply operations here.
#[repr(C)]
pub struct LibraryIo {
    #[cfg(feature = "app-test")]
    ctx: *mut core::ffi::c_void,
    #[cfg(feature = "app-test")]
    file: unsafe extern "C" fn(
        *mut core::ffi::c_void,
        u8,
        u32,
        *const u8,
        *mut u8,
        usize,
        u64,
    ) -> i64,
}
#[cfg(feature = "app-test")]
pub fn mark_fixture(io: &LibraryIo) {
    // SAFETY: The host table is borrowed until its caller returns the fixture.
    unsafe {
        (io.file)(io.ctx, 1, 0, DIRTY.as_ptr(), ptr::null_mut(), 0, 0);
    }
}
