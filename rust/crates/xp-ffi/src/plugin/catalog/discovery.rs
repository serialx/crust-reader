#![forbid(unsafe_code)]
//! Borrow a directory iterator for each root. Keep discovery order for the
//! subscription table even though picker rows have a different sort order.
#![forbid(unsafe_code)]
use super::*;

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
    ROOTS[i].to_bytes()
}
pub fn newer(a: &[u8], b: &[u8]) -> bool {
    newer_version(a, b)
}
pub fn reuse(dir: &[u8], subdir: &[u8]) -> bool {
    reuse_dir(dir, subdir)
}
pub fn safe_plugin(name: &[u8], dir: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name.iter().any(|c| b"/\\".contains(c))
        && (0..ROOTS.len())
            .any(|i| dir.strip_prefix(root(i)).and_then(|v| v.strip_prefix(b"/")) == Some(name))
}
pub fn compare(a: &[u8], b: &[u8]) -> core::cmp::Ordering {
    c_prefix(a)
        .iter()
        .map(u8::to_ascii_lowercase)
        .cmp(c_prefix(b).iter().map(u8::to_ascii_lowercase))
}

pub fn find<C: Disk>(io: &mut C, name: &[u8]) -> Option<Bytes> {
    for i in 0..ROOTS.len() {
        let Some(dir) = path(io, &[root(i), b"/", name]) else {
            continue;
        };
        if io.exists(&dir) {
            let marker = path(io, &[&dir, b"/.installing"])?;
            return (!io.exists(&marker)).then_some(dir);
        }
    }
    None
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

pub fn scan<C: Disk>(io: &mut C) -> Vec<Entry> {
    let mut seen = Names::default();
    let mut entries = Vec::new();
    'roots: for i in 0..ROOTS.len() {
        let Some(iter) = io.open_dir(root(i)) else {
            continue;
        };
        for (name, directory) in iter {
            if !directory || name.is_empty() || name.starts_with(b".") {
                continue;
            }
            match seen.claim(&name) {
                Ok(false) => continue,
                Ok(true) => (),
                Err(_) => {
                    io.memory();
                    break 'roots;
                }
            }
            let Some(dir) = path(io, &[root(i), b"/", &name]) else {
                continue;
            };
            let mut marker = |file: &[u8]| path(io, &[&dir, file]).is_some_and(|p| io.exists(&p));
            let js = marker(b"/plugin.js");
            let device = marker(b"/device.json");
            let manifest = marker(b"/manifest.json");
            if js || device || manifest {
                if entries.try_reserve(1).is_err() {
                    io.memory();
                    break 'roots;
                }
                entries.push(Entry {
                    name,
                    dir,
                    device,
                    manifest,
                    ..Entry::default()
                });
            }
        }
    }
    drop(seen);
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
/// The event table for these entries; a file or event that could not be
/// read or decoded for lack of memory is noted (`FilesIo::memory`).
pub fn subscribe(entries: &mut [Entry], io: &mut impl Disk, table: &mut Table) {
    table.fill(EMPTY_SUB);
    let mut slot = 0;
    let mut memory = false;
    for entry in entries.iter().filter(|entry| entry.device) {
        let Some(sub) = table.get_mut(slot) else {
            break;
        };
        if entry.name.len() >= SUB_NAME_BYTES || entry.dir.len() >= SUB_DIR_BYTES {
            continue;
        }
        let Some(raw) = path(io, &[&entry.dir, b"/device.json"]).and_then(|p| io.read(&p, 8192))
        else {
            continue;
        };
        if decode_subscriber(
            sub,
            &entry.name,
            &entry.dir,
            &raw,
            &mut memory,
            &mut |_, _| {},
        ) != 0
        {
            slot += 1;
        }
    }
    if memory {
        io.memory();
    }
    for e in entries.iter_mut() {
        e.events = mask_for(table, &e.name);
    }
    entries.sort_unstable_by(|a, b| {
        (b.name == b"pluginhub")
            .cmp(&(a.name == b"pluginhub"))
            .then_with(|| compare(&a.title, &b.title))
            .then_with(|| compare(&a.name, &b.name))
    });
}
