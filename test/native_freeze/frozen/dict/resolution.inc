extern crate alloc;
use super::abi::*;
use alloc::vec::Vec;
use core::ffi::c_void;
#[repr(C)]
pub struct Registry {
    context: *mut c_void,
    open: unsafe extern "C" fn(*mut c_void, u8, *const u8) -> bool,
    next: unsafe extern "C" fn(*mut c_void, u8, *mut u8) -> u8,
    close: unsafe extern "C" fn(*mut c_void, u8),
    exists: unsafe extern "C" fn(*mut c_void, *const u8) -> bool,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize),
    diagnostic: unsafe extern "C" fn(*mut c_void, u8, *const u8),
}
impl Registry {
    fn open(&self, id: u8, path: &[u8]) -> bool {
        unsafe { (self.open)(self.context, id, path.as_ptr()) }
    }
    fn next(&self, id: u8, name: &mut [u8; XP_DICTIONARY_REGISTRY_NAME_BYTES]) -> u8 {
        unsafe { (self.next)(self.context, id, name.as_mut_ptr()) }
    }
    fn exists(&self, path: &[u8]) -> bool {
        unsafe { (self.exists)(self.context, path.as_ptr()) }
    }
    fn diagnostic(&self, event: u8, path: &[u8]) {
        unsafe { (self.diagnostic)(self.context, event, path.as_ptr()) }
    }
    fn emit(&self, name: &[u8], stem: &[u8]) {
        unsafe {
            (self.emit)(
                self.context,
                name.as_ptr(),
                name.len(),
                stem.as_ptr(),
                stem.len(),
            )
        }
    }
}
struct Directory<'a> {
    io: &'a Registry,
    slot: u8,
}
impl Drop for Directory<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.io.close)(self.io.context, self.slot);
        }
    }
}
fn path(parts: &[&[u8]]) -> Option<Vec<u8>> {
    let n = parts
        .iter()
        .try_fold(1usize, |n, p| n.checked_add(p.len()))?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).ok()?;
    for p in parts {
        out.extend_from_slice(p);
    }
    out.push(0);
    Some(out)
}
fn text(buf: &[u8]) -> &[u8] {
    &buf[..buf.iter().position(|b| *b == 0).unwrap_or(buf.len())]
}
fn stem(
    io: &Registry,
    folder: &[u8],
    found: &mut [u8; XP_DICTIONARY_REGISTRY_NAME_BYTES],
) -> Option<Vec<u8>> {
    let _directory = Directory {
        io,
        slot: XP_DICTIONARY_REGISTRY_SLOT_FOLDER,
    };
    if !io.open(XP_DICTIONARY_REGISTRY_SLOT_FOLDER, folder) {
        return None;
    }
    found[0] = 0;
    let mut name = [0; XP_DICTIONARY_REGISTRY_NAME_BYTES];
    loop {
        let kind = io.next(XP_DICTIONARY_REGISTRY_SLOT_FOLDER, &mut name);
        if kind == XP_DICTIONARY_REGISTRY_KIND_END {
            break;
        }
        let name = text(&name);
        if kind == XP_DICTIONARY_REGISTRY_KIND_DIRECTORY
            || name.starts_with(b"._")
            || name.len() <= 4
            || !name.ends_with(b".idx")
        {
            continue;
        }
        let name = &name[..name.len() - 4];
        if found[0] != 0 && text(found) != name {
            io.diagnostic(XP_DICTIONARY_REGISTRY_EVENT_AMBIGUOUS, folder);
            return None;
        }
        found[..name.len()].copy_from_slice(name);
        found[name.len()] = 0;
    }
    if found[0] == 0 {
        return None;
    }
    // The existence probe already owns the full base path. Return that
    // prefix to the caller instead of assembling folder/stem a second time.
    let mut data = path(&[text(folder), b"/", text(found), b".dict"])?;
    let base_len = data.len() - b".dict\0".len();
    if !io.exists(&data) {
        data.try_reserve_exact(3).ok()?;
        data.pop();
        data.extend_from_slice(b".dz\0");
        if !io.exists(&data) {
            io.diagnostic(XP_DICTIONARY_REGISTRY_EVENT_MISSING_DATA, folder);
            return None;
        }
    }
    data.truncate(base_len);
    Some(data)
}
const ROOTS: [&[u8]; 2] = [b"/dictionaries\0", b"/.dictionaries\0"];

impl Registry {
    /// Publish complete name/stem pairs only. Already published rows survive
    /// a later path allocation failure.
    pub(crate) fn discover(&self) -> bool {
        let io = self;
        for root in ROOTS {
            let _directory = Directory {
                io,
                slot: XP_DICTIONARY_REGISTRY_SLOT_ROOT,
            };
            if !io.open(XP_DICTIONARY_REGISTRY_SLOT_ROOT, root) {
                io.diagnostic(XP_DICTIONARY_REGISTRY_EVENT_MISSING_ROOT, root);
                continue;
            }
            let mut name = [0; XP_DICTIONARY_REGISTRY_NAME_BYTES];
            loop {
                let kind = io.next(XP_DICTIONARY_REGISTRY_SLOT_ROOT, &mut name);
                if kind == XP_DICTIONARY_REGISTRY_KIND_END {
                    break;
                }
                if kind != XP_DICTIONARY_REGISTRY_KIND_DIRECTORY || name[0] == b'.' {
                    continue;
                }
                let name = text(&name);
                let Some(folder) = path(&[text(root), b"/", name]) else {
                    return false;
                };
                let mut found = [0; XP_DICTIONARY_REGISTRY_NAME_BYTES];
                if stem(io, &folder, &mut found).is_none() {
                    continue;
                }
                io.emit(name, text(&found));
                io.diagnostic(XP_DICTIONARY_REGISTRY_EVENT_FOUND, name);
            }
        }
        true
    }

    pub(crate) fn resolve(&self, folder: &[u8]) -> bool {
        let io = self;
        if folder.is_empty()
            || folder[0] == b'.'
            || folder.contains(&b'/')
            || folder.contains(&b'\\')
        {
            return false;
        }
        for root in ROOTS {
            let Some(folder) = path(&[text(root), b"/", folder]) else {
                return false;
            };
            let mut found = [0; XP_DICTIONARY_REGISTRY_NAME_BYTES];
            if let Some(base) = stem(io, &folder, &mut found) {
                drop(folder);
                io.emit(&base, &[]);
                return true;
            }
        }
        false
    }
}

/// Native host probes still drive both operations through the original ABI.
/// # Safety
/// The descriptor and folder bytes must remain live until the call returns.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_dictionary_registry(
    io: *const Registry,
    folder: *const u8,
    len: usize,
    discover: bool,
) -> bool {
    if discover {
        (*io).discover()
    } else {
        (*io).resolve(super::bytes(folder, len))
    }
}
