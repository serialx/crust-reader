//! Host-only differential entry (feature `plugin-credential-oracle`). It
//! drives the shipping binding and Device adapter, so every SD and HTTP call
//! goes through XP_PLUGIN_PHYSICAL exactly as on the device. The harness in
//! test/plugin_catalog/credentials compares it with the native activity.
use super::device::{self, Device};
use super::screen::Catalog as Screen;
use super::*;
use crate::app::catalog::plugins::Plugins;
extern crate alloc;
use alloc::boxed::Box;
use core::ptr;

/// Codes shared with the native driver in test/plugin_catalog/credentials.
fn fetch_code(result: Result<(), Action>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(Action::NoToken) => 1,
        Err(Action::Error) => 2,
        Err(Action::Invalid) => 3,
        Err(_) => 9,
    }
}
fn failure_code(failure: AuthFailure) -> i32 {
    match failure {
        AuthFailure::Refused => 1,
        AuthFailure::Authentication => 2,
        AuthFailure::Allocation => 3,
    }
}

/// The shipping Device, except that the file GET (the shell's transfer, shared
/// with the OPDS browser) goes to the harness, which records the request.
pub(in crate::app) struct Tap(Device<Screen>);

#[repr(C)]
pub struct Bytes2 {
    pub data: *const u8,
    pub len: usize,
}
fn span(b: &[u8]) -> Bytes2 {
    Bytes2 {
        data: b.as_ptr(),
        len: b.len(),
    }
}
extern "C" {
    /// Returns the HttpDownloader result; writes lastDownloadStatus.
    fn credential_oracle_file(
        url: Bytes2,
        dest: Bytes2,
        user: Bytes2,
        password: Bytes2,
        headers: *const Bytes2,
        count: usize,
        status: *mut i32,
    ) -> u32;
}

impl FilesIo for Tap {
    fn read(&mut self, path: &[u8], limit: usize) -> Option<Bytes> {
        self.0.read(path, limit)
    }
    fn write(&mut self, path: &[u8], data: &[u8]) -> bool {
        self.0.write(path, data)
    }
    fn memory(&self) {
        self.0.memory()
    }
    fn out_of_memory(&self) -> bool {
        self.0.out_of_memory()
    }
}
impl Disk for Tap {
    type Directory = device::Directory;
    fn open_dir(&mut self, path: &[u8]) -> Option<Self::Directory> {
        self.0.open_dir(path)
    }
    fn exists(&mut self, path: &[u8]) -> bool {
        self.0.exists(path)
    }
}
impl Client for Tap {
    fn request(&mut self, request: &Spec, limit: usize, file: Option<&[u8]>) -> (i32, Bytes) {
        self.0.request(request, limit, file)
    }
}
impl Hal for Tap {
    type File = device::File;
    fn open(&mut self, path: &[u8]) -> Option<Self::File> {
        self.0.open(path)
    }
    fn largest_block(&self) -> usize {
        self.0.largest_block()
    }
    fn session(&mut self, reuse: Option<bool>) {
        self.0.session(reuse)
    }
    fn remove(&mut self, path: &[u8]) -> bool {
        self.0.remove(path)
    }
    fn mkdir(&mut self, path: &[u8]) -> bool {
        self.0.mkdir(path)
    }
    fn directory(&mut self, path: &[u8]) -> bool {
        self.0.directory(path)
    }
    fn rmdir(&mut self, path: &[u8], recursive: bool) -> bool {
        self.0.rmdir(path, recursive)
    }
    fn replace_all(&mut self, staged: &[Bytes]) -> Result<(), usize> {
        self.0.replace_all(staged)
    }
    fn hide_prompt(&mut self) {
        self.0.hide_prompt()
    }
    fn hidden(&self) -> bool {
        self.0.hidden()
    }
    fn reset_memory(&mut self) {
        self.0.reset_memory()
    }
    fn install_file(
        &mut self,
        request: &RequestBytes,
        dest: &[u8],
    ) -> Result<(), install::Failure> {
        let headers: Vec<Bytes2> = request
            .spec
            .headers
            .iter()
            .flat_map(|(k, v)| [span(k), span(v)])
            .collect();
        let (user, password) = request
            .basic
            .as_ref()
            .map_or((&[][..], &[][..]), |(u, p)| (u.as_slice(), p.as_slice()));
        let mut status = 0;
        match unsafe {
            credential_oracle_file(
                span(&request.spec.url),
                span(dest),
                span(user),
                span(password),
                headers.as_ptr(),
                headers.len() / 2,
                &mut status,
            )
        } {
            0 => Ok(()),
            code => Err(install::Failure::Transfer(code, status)),
        }
    }
    fn sanitize(&self, name: &[u8]) -> Bytes {
        self.0.sanitize(name)
    }
    // Book finishing needs the running app and is not part of the comparison;
    // the native side skips it the same way.
    fn clear_book(&mut self, _: &[u8]) {}
    fn downloaded(&mut self, _: &[u8], _: &[u8], _: &[u8]) {}
    fn table(&mut self) -> *mut Table {
        self.0.table()
    }
    fn digest(&self, path: &[u8]) -> [u8; 32] {
        self.0.digest(path)
    }
}

pub(in crate::app) struct Oracle {
    host: Binding<'static, Tap>,
    challenge: Option<Challenge>,
}

/// Discover the plugins and load the manifest of picker entry `index`, then
/// open the session like the screen does (`session`: 0 none, 1 per-request,
/// 2 reused). Null when no manifest loads.
#[no_mangle]
pub extern "C" fn xp_plugin_credential_oracle_open(index: usize, session: u8) -> *mut Oracle {
    let mut host = Binding::new(Tap(Device::new(ptr::null())), device::identity());
    host.discover();
    if host.load_manifest(index).is_none() {
        return ptr::null_mut();
    }
    if session != 0 {
        host.open_session(session == 2);
    }
    Box::into_raw(Box::new(Oracle {
        host,
        challenge: None,
    }))
}

/// One step: `f` fetch the browse page, `b` begin the device-code login, `p`
/// poll it. Returns the step's code, or -100 for an unknown step.
///
/// # Safety
/// `oracle` comes from xp_plugin_credential_oracle_open and is not closed.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_credential_oracle_step(oracle: *mut Oracle, step: u8) -> i32 {
    let Oracle { host, challenge } = &mut *oracle;
    let now = || 0u32;
    match step {
        b'f' => fetch_code(Plugins::default().fetch(host)),
        b'b' => {
            let doc = host.doc.as_ref().unwrap();
            match doc.begin(&host.vars, &mut host.io, now) {
                Ok((c, _)) => {
                    *challenge = Some(c);
                    0
                }
                Err(f) => failure_code(f),
            }
        }
        b'p' => {
            let (Some(doc), Some(c)) = (host.doc.as_ref(), challenge.as_mut()) else {
                return -100;
            };
            let save = |io: &mut Tap, value: &[u8]| doc.save(io, value);
            match doc.poll(&host.vars, c, &mut host.io, now, |_| {}, save) {
                Ok(Outcome::Pending) => 0,
                Ok(Outcome::StartBrowse) => 4,
                Err(f) => failure_code(f),
            }
        }
        _ => -100,
    }
}

/// Download one book row (title, author, id, url). Returns the
/// HttpDownloader number the screen finishes with (screen.rs `download`). The
/// failure detail goes to `detail`.
///
/// # Safety
/// `oracle` is open; `fields` holds four spans; `detail` receives a borrowed
/// span valid until the next call.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_credential_oracle_download(
    oracle: *mut Oracle,
    fields: *const Bytes2,
    detail: *mut Bytes2,
) -> i32 {
    let host = &mut (*oracle).host;
    let mut row = json::Row::default();
    for (i, field) in core::slice::from_raw_parts(fields, 4).iter().enumerate() {
        row.fields[i] = core::slice::from_raw_parts(field.data, field.len).to_vec();
    }
    host.detail.clear();
    let code = match host.book(&row) {
        Ok(()) => 0,
        Err(install::Failure::File) => 2,
        Err(install::Failure::Cancelled) => 3,
        Err(install::Failure::TooLarge) => 5,
        Err(install::Failure::Transfer(code @ (0 | 2..=5), _)) => code as i32,
        Err(_) => 1,
    };
    *detail = span(&host.detail);
    code
}

/// # Safety
/// `oracle` comes from xp_plugin_credential_oracle_open, closed once.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_credential_oracle_close(oracle: *mut Oracle) {
    drop(Box::from_raw(oracle))
}
