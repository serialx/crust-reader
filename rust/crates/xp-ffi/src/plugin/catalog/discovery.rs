//! Borrow a directory iterator for each root. Keep discovery order for the
//! subscription table even though picker rows have a different sort order.
use super::*;
use core::ffi::CStr;

pub trait Disk: FilesIo {
    type Directory: Iterator<Item = (Bytes, bool)>;
    fn open_dir(&mut self, path: &[u8]) -> Option<Self::Directory>;
    fn exists(&mut self, path: &[u8]) -> bool;
}

/// `join`, noting an allocation failure on the HAL.
fn path(io: &impl FilesIo, parts: &[&[u8]]) -> Option<Bytes> {
    let path = join(parts);
    if path.is_none() {
        io.memory()
    }
    path
}

fn root(i: usize) -> &'static [u8] {
    // Every root is a NUL-terminated static in the policy module.
    unsafe { CStr::from_ptr(xp_plugin_roots.0[i]).to_bytes() }
}
pub fn newer(a: &[u8], b: &[u8]) -> bool {
    unsafe { xp_plugin_newer(Span::new(a), Span::new(b)) }
}
pub fn reuse(dir: &[u8], subdir: &[u8]) -> bool {
    unsafe { xp_plugin_reuse_dir(Span::new(dir), Span::new(subdir)) }
}
pub fn safe_plugin(name: &[u8], dir: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name.iter().any(|c| b"/\\".contains(c))
        && (0..xp_plugin_roots.0.len())
            .any(|i| dir.strip_prefix(root(i)).and_then(|v| v.strip_prefix(b"/")) == Some(name))
}
pub fn compare(a: &[u8], b: &[u8]) -> core::cmp::Ordering {
    c_prefix(a)
        .iter()
        .map(u8::to_ascii_lowercase)
        .cmp(c_prefix(b).iter().map(u8::to_ascii_lowercase))
}

struct Lookup<'a, C> {
    io: &'a mut C,
    name: &'a [u8],
    path: Option<Bytes>,
}
unsafe extern "C" fn candidate<C: Disk>(p: Context, i: usize) -> bool {
    let l = &mut *p.cast::<Lookup<C>>();
    l.path = path(l.io, &[root(i), b"/", l.name]).filter(|s| l.io.exists(s));
    l.path.is_some()
}
unsafe extern "C" fn quarantined<C: Disk>(p: Context) -> bool {
    let l = &mut *p.cast::<Lookup<C>>();
    path(l.io, &[l.path.as_deref().unwrap(), b"/.installing"]).is_none_or(|s| l.io.exists(&s))
}
unsafe extern "C" fn clear<C>(p: Context) {
    (*p.cast::<Lookup<C>>()).path = None
}
pub fn find<C: Disk>(io: &mut C, name: &[u8]) -> Option<Bytes> {
    let mut lookup = Lookup {
        io,
        name,
        path: None,
    };
    let ops = Find {
        ctx: core::ptr::from_mut(&mut lookup).cast(),
        candidate: candidate::<C>,
        quarantined: quarantined::<C>,
        clear: clear::<C>,
    };
    unsafe { xp_plugin_find(&ops, true, true) }
    lookup.path
}

#[derive(Default)]
pub struct Entry {
    pub name: Bytes,
    pub dir: Bytes,
    pub title: Bytes,
    pub description: Bytes,
    pub version: Bytes,
    pub device: bool,
    pub manifest: bool,
    pub readme: bool,
    pub kind: u32,
    pub events: u8,
}
impl Entry {
    fn metadata(&mut self, io: &mut impl Disk, device: bool) -> Option<()> {
        let file = if device {
            &b"/device.json"[..]
        } else {
            b"/manifest.json"
        };
        let raw = io.read(&path(io, &[&self.dir, file])?, 8192)?;
        let doc = Value::parse(&raw, MAX_DEPTH).ok()?;
        let text = |v, default: &[u8]| {
            decoded(v, default)
                .map_err(|memory| {
                    if memory {
                        io.memory()
                    }
                })
                .ok()
        };
        self.title = text(doc.member(b"title"), &self.title)?;
        self.description = text(doc.member(b"description"), &self.description)?;
        if self.version.is_empty() {
            let v = text(doc.member(b"version"), b"")?;
            let v = v
                .strip_prefix(b"v")
                .or_else(|| v.strip_prefix(b"V"))
                .unwrap_or(&v);
            if v.len() <= 32 && newer(v, b"") {
                self.version = path(io, &[b"v", v])?
            }
        }
        if device {
            self.kind = xp_plugin_classify(
                !text(doc.member(b"browse").member(b"url"), b"")?.is_empty(),
                doc.member(b"events").members().next().is_some(),
            );
        }
        Some(())
    }
}

struct Scan<'a, C: Disk> {
    io: &'a mut C,
    iter: Option<C::Directory>,
    current: Entry,
    directory: bool,
    seen: Vec<Bytes>,
    entries: Vec<Entry>,
}
impl<C: Disk> Scan<'_, C> {
    // The scan and each output span are synchronous loans to xp_plugin_scan.
    fn run(&mut self) {
        let ops = Locations {
            ctx: core::ptr::from_mut(self).cast(),
            root: Self::open,
            next: Self::next,
            directory: Self::directory,
            name: Self::name,
            seen: Self::seen,
            claim: Self::claim,
            path: Self::path,
            marker: Self::marker,
            append: Self::append,
        };
        unsafe {
            xp_plugin_scan(&ops, false);
        }
        self.iter = None;
    }
    unsafe extern "C" fn open(p: Context, i: usize) -> bool {
        let s = &mut *p.cast::<Self>();
        s.iter = None;
        s.iter = s.io.open_dir(root(i));
        s.iter.is_some()
    }
    unsafe extern "C" fn next(p: Context) -> bool {
        let s = &mut *p.cast::<Self>();
        let Some((name, directory)) = s.iter.as_mut().unwrap().next() else {
            return false;
        };
        s.directory = directory;
        s.current = Entry {
            name,
            ..Default::default()
        };
        true
    }
    unsafe extern "C" fn directory(p: Context) -> bool {
        (*p.cast::<Self>()).directory
    }
    unsafe extern "C" fn name(p: Context) -> Span {
        Span::new(&(*p.cast::<Self>()).current.name)
    }
    unsafe extern "C" fn seen(p: Context) -> bool {
        let s = &*p.cast::<Self>();
        s.seen.contains(&s.current.name)
    }
    unsafe extern "C" fn claim(p: Context) {
        let s = &mut *p.cast::<Self>();
        s.seen.push(s.current.name.clone());
    }
    unsafe extern "C" fn path(p: Context, i: usize) {
        let s = &mut *p.cast::<Self>();
        s.current.dir = path(s.io, &[root(i), b"/", &s.current.name]).unwrap_or_default()
    }
    unsafe extern "C" fn marker(p: Context, m: *const c_char) -> bool {
        let s = &mut *p.cast::<Self>();
        !s.current.dir.is_empty()
            && path(s.io, &[&s.current.dir, CStr::from_ptr(m).to_bytes()])
                .is_some_and(|path| s.io.exists(&path))
    }
    unsafe extern "C" fn append(p: Context, _: bool, device: bool, manifest: bool) {
        let s = &mut *p.cast::<Self>();
        s.current.device = device;
        s.current.manifest = manifest;
        s.entries.push(core::mem::take(&mut s.current));
    }
}

pub fn scan<C: Disk>(io: &mut C) -> Vec<Entry> {
    let mut scan = Scan {
        io,
        iter: None,
        current: Entry::default(),
        directory: false,
        seen: Vec::new(),
        entries: Vec::new(),
    };
    scan.run();
    let mut entries = scan.entries;
    entries.retain(|e| path(io, &[&e.dir, b"/.installing"]).is_some_and(|p| !io.exists(&p)));
    entries
}

pub fn describe(entries: &mut [Entry], io: &mut impl Disk) {
    for e in entries {
        e.title = e.name.clone();
        e.readme = path(io, &[&e.dir, b"/README.md"]).is_some_and(|p| io.exists(&p));
        if e.manifest {
            e.metadata(io, false);
        }
        if e.device {
            e.metadata(io, true);
        }
        if e.kind == 1 {
            e.version
                .extend_from_slice(if e.version.is_empty() { b">" } else { b" >" })
        }
    }
}

pub type Table = [Subscriber; MAX_EVENT_PLUGINS];
#[cfg_attr(not(test), allow(dead_code))] // Host tests lend a fresh table.
pub fn empty_table() -> Table {
    [EMPTY_SUB; MAX_EVENT_PLUGINS]
}
struct Manifests<'a, C> {
    entries: &'a [Entry],
    io: &'a mut C,
    raw: Bytes,
}
impl<C: Disk> Manifests<'_, C> {
    unsafe extern "C" fn count(p: Context) -> usize {
        (&*p.cast::<Self>()).entries.len()
    }
    unsafe extern "C" fn device(p: Context, i: usize) -> bool {
        (*p.cast::<Self>()).entries[i].device
    }
    unsafe extern "C" fn name(p: Context, i: usize) -> Span {
        Span::new(&(*p.cast::<Self>()).entries[i].name)
    }
    unsafe extern "C" fn dir(p: Context, i: usize) -> Span {
        Span::new(&(*p.cast::<Self>()).entries[i].dir)
    }
    unsafe extern "C" fn read(p: Context, i: usize) -> Span {
        let s = &mut *p.cast::<Self>();
        s.raw = path(s.io, &[&s.entries[i].dir, b"/device.json"])
            .and_then(|p| s.io.read(&p, 8192))
            .unwrap_or_default();
        Span::new(&s.raw)
    }
    unsafe extern "C" fn release(p: Context) {
        (*p.cast::<Self>()).raw = Bytes::new()
    }
    /// False when a subscription could not be decoded for lack of memory.
    fn refresh(&mut self, table: &mut Table) -> bool {
        let ops = Subscriptions {
            ctx: core::ptr::from_mut(self).cast(),
            count: Self::count,
            device: Self::device,
            name: Self::name,
            dir: Self::dir,
            read: Self::read,
            release: Self::release,
            diagnostic: None,
        };
        unsafe { subscriptions(table, &ops) }
    }
}
/// The event table for these entries; a file or event that could not be
/// read or decoded for lack of memory is noted (`FilesIo::memory`).
pub fn subscribe(entries: &mut [Entry], io: &mut impl Disk, table: &mut Table) {
    let decoded = Manifests {
        entries,
        io: &mut *io,
        raw: Bytes::new(),
    }
    .refresh(table);
    if !decoded {
        io.memory();
    }
    for e in entries.iter_mut() {
        e.events = unsafe { xp_plugin_mask(table, Span::new(&e.name)) }
    }
    entries.sort_unstable_by(|a, b| {
        (b.name == b"pluginhub")
            .cmp(&(a.name == b"pluginhub"))
            .then_with(|| compare(&a.title, &b.title))
            .then_with(|| compare(&a.name, &b.name))
    });
}
