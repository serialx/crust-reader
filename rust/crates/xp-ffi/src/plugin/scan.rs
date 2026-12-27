#![forbid(unsafe_code)]
//! Direct children of the three plugin roots, in storage enumeration order.
#[cfg(not(target_os = "none"))]
use super::scan_oracle::report;
use super::*;
use crate::hal::sd;
#[cfg(target_os = "none")]
use crate::net_log::subscription as report;
use bytes::Bytes;
use SubscriptionDiagnostic as Notice;

const NAME: usize = 128;
const PATH: usize = ROOTS[0].to_bytes().len() + 1 + NAME + b"/manifest.json".len();

pub(crate) struct Entry {
    dir: Bytes,
    start: u8,
    pub(crate) js: bool,
    pub(crate) device: bool,
    pub(crate) manifest: bool,
}
impl Entry {
    pub(super) fn subscription(&self) -> Option<(&CStr, &[u8])> {
        if !self.device {
            return None;
        }
        let bytes = &self.dir.terminated().to_bytes_with_nul()[self.start as usize..];
        Some((CStr::from_bytes_with_nul(bytes).ok()?, self.dir()))
    }
    pub(crate) fn name(&self) -> &[u8] {
        &self.dir[self.start as usize..]
    }
    pub(crate) fn dir(&self) -> &[u8] {
        &self.dir
    }
    fn path<'a>(&self, scratch: &'a mut [u8; PATH], tail: &CStr) -> &'a CStr {
        let end = self.dir.len();
        scratch[..end].copy_from_slice(&self.dir);
        suffix(scratch, end, tail)
    }
    pub(crate) fn quarantined(&self) -> bool {
        sd::exists(self.path(&mut [0; PATH], c"/.installing"))
    }
}
fn suffix<'a>(path: &'a mut [u8; PATH], end: usize, tail: &CStr) -> &'a CStr {
    let tail = tail.to_bytes_with_nul();
    path[end..end + tail.len()].copy_from_slice(tail);
    CStr::from_bytes_until_nul(path).unwrap_or(c"")
}

#[derive(Default)]
pub(crate) struct List(Vec<Entry>);
impl List {
    // Recovery ignores both quarantine and shadowing. It still reserves the
    // native eight entries, but has no need to allocate a set of names.
    #[inline(never)]
    pub(super) fn scan(&mut self, existence: bool) -> Result<bool, Error> {
        // An unused output reserve must never turn a migration probe into a
        // negative and cause the caller to persist pluginsEnabled = false.
        if self.0.try_reserve_exact(8).is_err() && !existence {
            return Err(Error::Sink);
        }
        let mut path = [0; PATH];
        let mut seen = Names::default();
        if !existence && seen.0.try_reserve_exact(8).is_err() {
            return Ok(false);
        }
        for root in ROOTS {
            let mut parent = MaybeUninit::uninit();
            let mut child = MaybeUninit::uninit();
            let mut folder = scan_io::File::new(&mut parent);
            // Reverse drop order closes the entry before its directory.
            let mut entry = scan_io::File::new(&mut child);
            if !folder.open(root) || !folder.directory() {
                continue;
            }
            let root = root.to_bytes();
            path[..root.len()].copy_from_slice(root);
            path[root.len()] = b'/';
            let start = root.len() + 1;
            while folder.next(&mut entry) {
                if !entry.directory() {
                    continue;
                }
                let len = entry.name(&mut path[start..start + NAME]);
                if len == 0 || len >= NAME || path[start] == b'.' {
                    continue;
                }
                let end = start + len;
                // A markerless folder still shadows later copies. Refusal of
                // the seen-name copy used to end the scan with its prefix.
                if !existence {
                    match seen.claim(&path[start..end]) {
                        Ok(true) => (),
                        Ok(false) => continue,
                        Err(_) => return Ok(false),
                    }
                }
                let mut probe = |tail: &CStr| sd::exists(suffix(&mut path, end, tail));
                let js = probe(c"/plugin.js");
                if existence && js {
                    return Ok(true);
                }
                let device = probe(c"/device.json");
                if existence && device {
                    return Ok(true);
                }
                let manifest = probe(c"/manifest.json");
                if existence && manifest {
                    return Ok(true);
                }
                if js || device || manifest {
                    let dir = Bytes::join(&[&path[..end]])?;
                    self.0.try_reserve(1).map_err(|_| Error::Sink)?;
                    self.0.push(Entry {
                        dir,
                        start: start as u8,
                        js,
                        device,
                        manifest,
                    });
                }
            }
        }
        Ok(false)
    }
    pub(crate) fn load(&mut self, enabled: bool) -> Result<(), Error> {
        if enabled {
            self.scan(false)?;
            self.0.retain(|entry| !entry.quarantined());
        }
        Ok(())
    }
    pub(crate) fn web_entry(&self, index: usize) -> &Entry {
        let entry = &self.0[index];
        // Repeat the marker read for every retained web entry. Only the
        // first sample participates in filtering.
        entry.quarantined();
        entry
    }
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.0
    }
}

pub(crate) fn installed() -> bool {
    List::default().scan(true).unwrap_or(false)
}

pub(crate) fn refresh(enabled: bool) {
    let mut list = List::default();
    if list.load(enabled).is_ok() {
        scan_io::publish(list.entries());
    }
}

pub(super) fn subscribe<'a>(
    entries: impl Iterator<Item = (&'a CStr, &'a [u8])>,
    table: &mut [Subscriber; MAX_EVENT_PLUGINS],
) {
    table.fill(EMPTY_SUB);
    let mut used = 0;
    for (terminated, dir) in entries {
        let name = terminated.to_bytes();
        let notify = |notice, key: &[u8], mask| report(notice, terminated, key, mask);
        let Some(slot) = table.get_mut(used) else {
            notify(Notice::Full, &[], 0);
            break;
        };
        if name.len() >= SUB_NAME_BYTES || dir.len() >= SUB_DIR_BYTES {
            notify(Notice::Long, &[], 0);
            continue;
        }
        let mut path = [0; PATH];
        path[..dir.len()].copy_from_slice(dir);
        let mask = drain::read_manifest(suffix(&mut path, dir.len(), c"/device.json"), |raw| {
            decode_subscriber(slot, name, dir, raw, &mut false, &mut |event, key| {
                notify(event, key, 0)
            })
        })
        .unwrap_or(0);
        if mask != 0 {
            used += 1;
            notify(Notice::Added, &[], mask);
        }
    }
}
