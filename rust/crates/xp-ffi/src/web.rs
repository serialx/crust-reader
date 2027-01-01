#[path = "web/config.rs"]
pub(crate) mod config;
#[path = "web/fetch.rs"]
pub(crate) mod fetch;
#[path = "web/fonts.rs"]
pub(crate) mod fonts;
#[path = "web/jobs.rs"]
pub(crate) mod jobs;
#[path = "web/json_output.rs"]
mod json_output;
#[path = "web/lifecycle.rs"]
pub(crate) mod lifecycle;
#[cfg(all(
    feature = "sd-font-catalog",
    any(not(feature = "app-test"), feature = "web-session-test"),
    not(test)
))]
#[path = "web/lwip.rs"]
mod lwip;
#[path = "web/plugins.rs"]
mod plugins;
#[path = "web/rpc.rs"]
mod rpc;
#[cfg(all(
    feature = "sd-font-catalog",
    any(not(feature = "app-test"), feature = "web-session-test"),
    not(test)
))]
#[path = "web/server/mod.rs"]
pub(crate) mod server;
#[cfg(not(test))]
#[path = "web/settings_rows.rs"]
mod settings_rows;
#[path = "web/status.rs"]
mod status;
extern crate alloc;

// SAFETY: Samples the selected live interface once. The four address bytes
// travel in network order in the native word, with no pointer or retained loan.
unsafe extern "C" {
    safe fn xp_web_address(ap: bool) -> u32;
}

pub(crate) fn station_address() -> u32 {
    xp_web_address(false)
}

pub(crate) fn address(ap: bool, output: &mut [u8]) -> usize {
    xp_ui::network::ipv4(xp_web_address(ap), output)
}

// Web file-route policy; synchronous transport and HAL leaves are supplied by C++.
use crate::system_items::hidden_name as hidden;
use crate::web_jobs::paths::fat_segment;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};

// Fixed loan capacity in xp_web.h, shared by stream reads and upload copies.
const BUFFER_CAPACITY: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    data: *const u8,
    len: usize,
}
impl Span {
    fn new(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            len: bytes.len(),
        }
    }
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(self.data, self.len) }
        }
    }
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Services {
    argument: unsafe extern "C" fn(*mut c_void, *const c_char) -> Span,
    send: unsafe extern "C" fn(*mut c_void, u16, *const c_char, Span),
    header: unsafe extern "C" fn(*mut c_void, *const c_char, Span),
    chunk: unsafe extern "C" fn(*mut c_void, Span),
    length: unsafe extern "C" fn(*mut c_void, usize),
    io: unsafe extern "C" fn(*mut c_void, Io, u32, *const c_char, *mut u8, usize) -> usize,
    sensitive: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    book: unsafe extern "C" fn(*mut c_void, u32, *const c_char, *const c_char) -> bool,
    buffer: unsafe extern "C" fn(*mut c_void, bool) -> *mut u8,
    watchdog: unsafe extern "C" fn(*mut c_void),
    yield_task: unsafe extern "C" fn(*mut c_void),
    flags: unsafe extern "C" fn(*mut c_void) -> u32,
    diagnostic: unsafe extern "C" fn(*mut c_void, u32, Span, Span),
    memory_error: unsafe extern "C" fn(*mut c_void) -> *const c_char,
}
unsafe extern "C" {
    fn xp_plugin_path_candidate(path: *const u8, len: usize) -> bool;
}
struct Text(Vec<u8>);
type Result<T> = core::result::Result<T, ()>;
impl Text {
    fn new(s: &[u8]) -> Result<Self> {
        let mut v = Vec::new();
        v.try_reserve_exact(s.len().checked_add(1).ok_or(())?)
            .map_err(|_| ())?;
        v.extend_from_slice(s);
        v.push(0);
        Ok(Self(v))
    }
    fn bytes(&self) -> &[u8] {
        self.0.get(..self.0.len().saturating_sub(1)).unwrap_or(&[])
    }
    fn ptr(&self) -> *const c_char {
        self.0.as_ptr().cast()
    }
    fn append(&mut self, s: &[u8]) -> Result<()> {
        self.0.try_reserve(s.len()).map_err(|_| ())?;
        self.0.pop();
        self.0.extend_from_slice(s);
        self.0.push(0);
        Ok(())
    }
    fn join(&mut self, s: &[u8]) -> Result<()> {
        if !self.bytes().ends_with(b"/") {
            self.append(b"/")?;
        }
        self.append(s)
    }
    fn name(&self) -> &[u8] {
        self.bytes().rsplit(|&b| b == b'/').next().unwrap_or(&[])
    }
    fn normalized(self) -> Result<Self> {
        let input = self.bytes().split(|&b| b == 0).next().unwrap_or(&[]);
        let mut out = Self::new(b"")?;
        for part in input.split(|&b| b == b'/') {
            if part.is_empty() {
                continue;
            }
            if part == b".." {
                let end = out.bytes().iter().rposition(|&b| b == b'/').unwrap_or(0);
                out.0.truncate(end);
                out.0.push(0);
            } else {
                out.join(part)?;
            }
        }
        if out.bytes().is_empty() {
            out.append(b"/")?;
        }
        Ok(out)
    }
    fn trimmed(self) -> Result<Self> {
        let s = self.bytes();
        let first = s
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(s.len());
        let last = s
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map_or(first, |n| n + 1);
        Self::new(s.get(first..last).unwrap_or(&[]))
    }
}
impl Text {
    fn quoted(&mut self, bytes: &[u8]) -> Result<()> {
        xp_core::json::write_string(bytes, |part| self.append(part))
    }
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum Io {
    Exists,
    Open,
    Close,
    IsOpen,
    IsDir,
    Size,
    Next,
    Name,
    Read,
    Write,
    Mkdir,
    Remove,
    Rmdir,
    ClientWrite,
    ClientClear,
    Create,
    Available,
    #[cfg_attr(feature = "sd-font-catalog", allow(dead_code))] // Retained in the catalog-off ABI.
    OpenRead,
    EnsureDir,
    Replace,
    OpenAppend,
    Flush,
    CreatePlugin,
    IsDirectoryPath,
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Event {
    ListOpen,
    ListNotDir,
    ListScan,
    ListDone,
    StreamOom,
    FolderUnsafe,
    FolderProtected,
    FolderCreate,
    FolderDone,
    FolderFailed,
    RenameDone,
    RenameFailed,
    MoveDone,
    MoveFailed,
    Oom,
    // Only the host page entry emits these. The logger also names them.
    #[cfg_attr(crust_shipping, allow(dead_code))]
    RootPage,
    #[cfg_attr(crust_shipping, allow(dead_code))]
    JszipPage,
}
// Other endpoint descriptors still have callbacks. On device their context
// travels with the exclusive session loan, even across those entry points.
#[cfg(crust_shipping)]
use server::Loan as Entry;
#[cfg(not(crust_shipping))]
type Entry<'a, 's> = *mut c_void;

#[cfg(crust_shipping)]
#[derive(Clone, Copy)]
struct Request<'a, 's> {
    ctx: Entry<'a, 's>,
}

// Host callbacks own the context. Only the table has a Rust lifetime.
#[cfg(not(crust_shipping))]
type Request<'a, 's> = HostRequest<'s>;
#[cfg(not(crust_shipping))]
#[derive(Clone, Copy)]
struct HostRequest<'s> {
    ctx: *mut c_void,
    services: &'s Services,
}

// The frozen host ABI copies or consumes each loan synchronously.
#[cfg(not(crust_shipping))]
impl Request<'_, '_> {
    fn ptr(&self) -> *mut c_void {
        self.ctx
    }
    fn argument(&self, key: &core::ffi::CStr) -> Span {
        // SAFETY: the host lends the argument until release or the next lookup.
        unsafe { (self.services.argument)(self.ctx, key.as_ptr()) }
    }
    fn release_argument(&self) {
        // SAFETY: a null key releases the host's last argument.
        unsafe { (self.services.argument)(self.ctx, core::ptr::null()) };
    }
    fn buffer(&self, allocate: bool) -> *mut u8 {
        // SAFETY: the host owns the buffer until the matching release.
        unsafe { (self.services.buffer)(self.ctx, allocate) }
    }
    fn memory_error(&self) -> &[u8] {
        unsafe { core::ffi::CStr::from_ptr((self.services.memory_error)(self.ctx)).to_bytes() }
    }
    fn io(&self, op: Io, slot: u32, path: *const c_char, data: *mut u8, len: usize) -> usize {
        unsafe { (self.services.io)(self.ctx, op, slot, path, data, len) }
    }
    // Preserve the difference between a null body and an empty byte slice.
    fn response(&self, status: u16, mime: &'static core::ffi::CStr, body: Option<&[u8]>) {
        let data = body.map_or(
            Span {
                data: core::ptr::null(),
                len: 0,
            },
            Span::new,
        );
        // SAFETY: request entries pair this live context and service table.
        // The MIME string is terminated and the body lives through the call.
        unsafe { (self.services.send)(self.ctx, status, mime.as_ptr(), data) }
    }
    fn add_header(&self, key: &'static core::ffi::CStr, value: &[u8]) {
        // SAFETY: the active response copies the terminated key and value now.
        unsafe { (self.services.header)(self.ctx, key.as_ptr(), Span::new(value)) }
    }
    fn protected_path(&self, path: &[u8]) -> bool {
        // SAFETY: Text and the plugin paths lend a trailing NUL.
        unsafe { (self.services.sensitive)(self.ctx, path.as_ptr().cast()) }
    }
    fn book_paths(&self, op: u32, path: *const c_char, target: *const c_char) -> bool {
        // SAFETY: the path loans are terminated and live for this operation.
        unsafe { (self.services.book)(self.ctx, op, path, target) }
    }
    fn length(&self, n: usize) {
        // SAFETY: the live response records the count without reading any data.
        unsafe { (self.services.length)(self.ctx, n) }
    }
    fn watchdog(&self) {
        unsafe { (self.services.watchdog)(self.ctx) }
    }
    fn yield_task(&self) {
        // SAFETY: the request remains live while the service yields the task.
        unsafe { (self.services.yield_task)(self.ctx) }
    }
    #[inline(never)]
    fn chunk(&self, bytes: &[u8]) {
        unsafe { (self.services.chunk)(self.ctx, Span::new(bytes)) }
    }
    fn flags(&self) -> u32 {
        unsafe { (self.services.flags)(self.ctx) }
    }
}
impl Request<'_, '_> {
    fn arg(&self, key: &'static core::ffi::CStr) -> Result<Option<Text>> {
        let value = self.argument(key);
        if value.data.is_null() {
            Ok(None)
        } else {
            // SAFETY: copy this argument before releasing it or looking up another.
            let text = Text::new(unsafe { value.bytes() });
            self.release_argument();
            text.map(Some)
        }
    }
    fn arg_or(&self, key: &'static core::ffi::CStr, fallback: &[u8]) -> Result<Text> {
        match self.arg(key)? {
            Some(text) => Ok(text),
            None => Text::new(fallback),
        }
    }
    #[inline(never)]
    fn file(&self, op: Io, slot: u32) -> usize {
        self.io(op, slot, core::ptr::null(), core::ptr::null_mut(), 0)
    }
    #[inline(never)]
    fn fs(&self, op: Io, slot: u32, path: &Text) -> usize {
        self.io(op, slot, path.ptr(), core::ptr::null_mut(), 0)
    }
    // Callers provide a NUL-terminated loan for the shared sensitive-path leaf.
    fn plugin_path(&self, path: &[u8]) -> bool {
        (unsafe { xp_plugin_path_candidate(path.as_ptr(), path.len()) })
            && !self.protected_path(path)
    }
    #[inline(never)]
    fn send(&self, status: u16, body: &[u8]) {
        self.response(status, c"text/plain", Some(body))
    }
    #[inline(never)]
    fn header(&self, key: &'static core::ffi::CStr, value: &[u8]) {
        self.add_header(key, value)
    }
    #[inline(never)]
    fn event(&self, event: Event, a: &[u8], b: &[u8]) {
        #[cfg(crust_shipping)]
        {
            crate::net_log::file(event, a, b);
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.services.diagnostic)(self.ctx, event as u32, Span::new(a), Span::new(b))
        }
    }
    fn sensitive(&self, text: &Text) -> bool {
        self.protected_path(text.bytes())
    }
    #[inline(never)]
    fn book(&self, operation: u32, a: &Text, b: Option<&Text>) -> bool {
        self.book_paths(operation, a.ptr(), b.map_or(core::ptr::null(), Text::ptr))
    }
    fn stream(&self) {
        let buffer = self.buffer(true);
        if buffer.is_null() {
            self.event(Event::StreamOom, b"", b"");
            return;
        }
        loop {
            // available() and read() are separate to retain the old I/O sequence.
            if self.file(Io::Available, 0) == 0 {
                break;
            }
            let got = self.io(Io::Read, 0, core::ptr::null(), buffer, BUFFER_CAPACITY) as isize;
            if got <= 0 {
                break;
            }
            let mut sent = 0;
            while sent < got as usize {
                self.watchdog();
                let n = self.io(
                    Io::ClientWrite,
                    0,
                    core::ptr::null(),
                    unsafe { buffer.add(sent) },
                    got as usize - sent,
                );
                if n == 0 {
                    self.file(Io::ClientClear, 0);
                    self.buffer(false);
                    return;
                }
                sent = sent.saturating_add(n);
            }
        }
        self.file(Io::ClientClear, 0);
        self.buffer(false);
    }
    fn download(&self) -> Result<()> {
        let Some(path) = self.arg(c"path")? else {
            self.send(400, b"Missing path");
            return Ok(());
        };
        let path = path.normalized()?;
        if path.bytes() == b"/" {
            self.send(400, b"Invalid path");
            return Ok(());
        }
        let (name, dot) = fat_segment(path.name());
        if dot || self.sensitive(&path) {
            self.send(403, b"Cannot access system files");
            return Ok(());
        }
        if hidden(name) {
            self.send(403, b"Cannot access protected items");
            return Ok(());
        }
        if self.fs(Io::Exists, 0, &path) == 0 {
            self.send(404, b"Item not found");
            return Ok(());
        }
        if self.fs(Io::Open, 0, &path) == 0 {
            self.send(500, b"Failed to open file");
            return Ok(());
        }
        if self.file(Io::IsDir, 0) != 0 {
            self.file(Io::Close, 0);
            self.send(400, b"Path is a directory");
            return Ok(());
        }
        let mut name = [0u8; 128];
        let n = self.io(
            Io::Name,
            0,
            core::ptr::null(),
            name.as_mut_ptr(),
            name.len(),
        );
        let name = if n == 0 {
            b"download"
        } else {
            name.split(|&b| b == 0).next().unwrap_or(&[])
        };
        let mut disposition = Text::new(b"attachment; filename=\"")?;
        disposition.append(name)?;
        disposition.append(b"\"")?;
        self.length(self.file(Io::Size, 0));
        self.header(c"Content-Disposition", disposition.bytes());
        let mime = if epub(path.bytes()) {
            c"application/epub+zip"
        } else {
            c"application/octet-stream"
        };
        self.response(200, mime, Some(b""));
        self.stream();
        self.file(Io::Close, 0);
        Ok(())
    }
    fn mkdir(&self) -> Result<()> {
        let Some(name) = self.arg(c"name")? else {
            self.send(400, b"Missing folder name");
            return Ok(());
        };
        if name.bytes().is_empty() {
            self.send(400, b"Folder name cannot be empty");
            return Ok(());
        }
        if !safe(name.bytes()) {
            self.event(Event::FolderUnsafe, name.bytes(), b"");
            self.send(400, b"Invalid folder name");
            return Ok(());
        }
        if protected(name.bytes()) {
            self.event(Event::FolderProtected, name.bytes(), b"");
            self.send(403, b"Cannot create protected item");
            return Ok(());
        }
        let mut path = self.arg_or(c"path", b"/")?.normalized()?;
        path.join(name.bytes())?;
        self.event(Event::FolderCreate, path.bytes(), b"");
        if self.fs(Io::Exists, 0, &path) != 0 {
            self.send(400, b"Folder already exists");
            return Ok(());
        }
        if self.fs(Io::Mkdir, 0, &path) != 0 {
            self.event(Event::FolderDone, path.bytes(), b"");
            let mut body = Text::new(b"Folder created: ")?;
            body.append(name.bytes())?;
            self.send(200, body.bytes());
        } else {
            self.event(Event::FolderFailed, path.bytes(), b"");
            self.send(500, b"Failed to create folder");
        }
        Ok(())
    }
    fn move_file(&self, rename: bool) -> Result<()> {
        let path = self.arg(c"path")?;
        let other = self.arg(if rename { c"name" } else { c"dest" })?;
        let (Some(path), Some(other)) = (path, other) else {
            self.send(
                400,
                if rename {
                    b"Missing path or new name"
                } else {
                    b"Missing path or destination"
                },
            );
            return Ok(());
        };
        let path = path.normalized()?;
        let other = if rename {
            other.trimmed()?
        } else {
            other.normalized()?
        };
        if path.bytes() == b"/" {
            self.send(400, b"Invalid path");
            return Ok(());
        }
        if rename {
            if other.bytes().is_empty() {
                self.send(400, b"New name cannot be empty");
                return Ok(());
            }
            if other.bytes().iter().any(|&b| b == b'/' || b == b'\\') {
                self.send(400, b"Invalid file name");
                return Ok(());
            }
            if protected(other.bytes()) {
                self.send(403, b"Cannot rename to protected name");
                return Ok(());
            }
        }
        if protected(path.name()) {
            self.send(
                403,
                if rename {
                    b"Cannot rename protected item"
                } else {
                    b"Cannot move protected item"
                },
            );
            return Ok(());
        }
        if rename && other.bytes() == path.name() {
            self.send(200, b"Name unchanged");
            return Ok(());
        }
        if !rename && other.bytes() != b"/" && protected(other.name()) {
            self.send(403, b"Cannot move into protected folder");
            return Ok(());
        }
        if self.fs(Io::Exists, 0, &path) == 0 {
            self.send(404, b"Item not found");
            return Ok(());
        }
        if self.fs(Io::Open, 0, &path) == 0 {
            self.send(500, b"Failed to open file");
            return Ok(());
        }
        if self.file(Io::IsDir, 0) != 0 {
            self.file(Io::Close, 0);
            self.send(
                400,
                if rename {
                    b"Only files can be renamed"
                } else {
                    b"Only files can be moved"
                },
            );
            return Ok(());
        }
        if !rename {
            if self.fs(Io::Exists, 1, &other) == 0 {
                self.file(Io::Close, 0);
                self.send(404, b"Destination not found");
                return Ok(());
            }
            if self.fs(Io::Open, 1, &other) == 0 || self.file(Io::IsDir, 1) == 0 {
                self.file(Io::Close, 1);
                self.file(Io::Close, 0);
                self.send(400, b"Destination is not a folder");
                return Ok(());
            }
            self.file(Io::Close, 1);
        }
        let mut target = if rename {
            let end = path.bytes().iter().rposition(|&b| b == b'/').unwrap_or(0);
            Text::new(path.bytes().get(..end).unwrap_or(&[]))?
        } else {
            Text::new(other.bytes())?
        };
        target.join(if rename { other.bytes() } else { path.name() })?;
        if self.sensitive(&path) || self.sensitive(&target) {
            self.file(Io::Close, 0);
            self.send(403, b"Cannot move protected item");
            return Ok(());
        }
        if !rename && target.bytes() == path.bytes() {
            self.file(Io::Close, 0);
            self.send(200, b"Already in destination");
            return Ok(());
        }
        if self.fs(Io::Exists, 0, &target) != 0 {
            self.file(Io::Close, 0);
            self.send(409, b"Target already exists");
            return Ok(());
        }
        self.file(Io::Close, 0);
        // A rename argument can contain a NUL. Use the same path as the HAL checks.
        let success = crate::app::move_web_book(path.bytes(), c_bytes(target.bytes()));
        if success {
            self.book(2, &path, Some(&target));
        }
        let (event, status, message): (_, _, &[u8]) = match (rename, success) {
            (true, true) => (Event::RenameDone, 200, b"Renamed successfully"),
            (true, false) => (Event::RenameFailed, 500, b"Failed to rename file"),
            (false, true) => (Event::MoveDone, 200, b"Moved successfully"),
            (false, false) => (Event::MoveFailed, 500, b"Failed to move file"),
        };
        self.event(event, path.bytes(), target.bytes());
        self.send(status, message);
        Ok(())
    }
    fn delete(&self) -> Result<()> {
        let single = self.arg(c"path")?;
        let multiple = self.arg(c"paths")?;
        let mut failures = Text::new(b"")?;
        match (single, multiple) {
            (None, None) => {
                self.send(400, b"Missing `path` or `paths` argument");
                return Ok(());
            }
            (Some(_), Some(_)) => {
                self.send(400, b"Provide either 'path' or 'paths', not both");
                return Ok(());
            }
            (Some(path), None) => self.delete_item(path.normalized()?, &mut failures)?,
            (None, Some(paths)) => {
                let Ok(root) = crate::json::Value::parse(paths.bytes(), 10) else {
                    self.send(400, b"Invalid paths format");
                    return Ok(());
                };
                let mut items = root.elements().peekable();
                if items.peek().is_none() {
                    self.send(400, b"No paths provided");
                    return Ok(());
                }
                for item in items {
                    let path = Text::new(&item.converted_text()?)?.normalized()?;
                    self.delete_item(path, &mut failures)?;
                }
            }
        }
        if failures.bytes().is_empty() {
            self.send(200, b"All items deleted successfully");
        } else {
            let mut body = Text::new(b"Failed to delete some items: ")?;
            body.append(failures.bytes())?;
            self.send(500, body.bytes());
        }
        Ok(())
    }
    fn delete_item(&self, path: Text, failures: &mut Text) -> Result<()> {
        let failure: Option<&[u8]> = if path.bytes() == b"/" {
            Some(b" (cannot delete root); ")
        } else if self.sensitive(&path) || hidden(fat_segment(path.name()).0) {
            Some(b" (protected file); ")
        } else if self.fs(Io::Exists, 0, &path) == 0 {
            Some(b" (not found); ")
        } else {
            let directory = self.fs(Io::Open, 0, &path) != 0 && self.file(Io::IsDir, 0) != 0;
            if directory && self.file(Io::Next, 0) != 0 {
                self.file(Io::Close, 2);
                self.file(Io::Close, 0);
                Some(b" (folder not empty); ")
            } else {
                self.file(Io::Close, 0);
                let ok = if directory {
                    self.fs(Io::Rmdir, 0, &path) != 0
                } else {
                    self.book(1, &path, None)
                };
                if ok {
                    None
                } else {
                    Some(b" (deletion failed); ")
                }
            }
        };
        if let Some(failure) = failure {
            failures.append(path.bytes())?;
            failures.append(failure)?;
        }
        Ok(())
    }
    // Keep the listing buffers off other routes' stack frames.
    #[inline(never)]
    fn list(&self) -> Result<()> {
        let path = self.arg_or(c"path", b"/")?.normalized()?;
        self.length(usize::MAX);
        self.response(200, c"application/json", Some(b""));
        let mut bytes = [0; 1024];
        let mut out = Output::streaming(&mut bytes, self);
        out.add(b"[");
        if self.fs(Io::Open, 0, &path) == 0 {
            self.event(Event::ListOpen, path.bytes(), b"");
        } else if self.file(Io::IsDir, 0) == 0 {
            self.event(Event::ListNotDir, path.bytes(), b"");
            self.file(Io::Close, 0);
        } else {
            self.event(Event::ListScan, path.bytes(), b"");
            let mut seen = false;
            while self.file(Io::Next, 0) != 0 {
                let mut name = [0u8; 500];
                self.io(
                    Io::Name,
                    2,
                    core::ptr::null(),
                    name.as_mut_ptr(),
                    name.len(),
                );
                let name = name.split(|&b| b == 0).next().unwrap_or(&[]);
                if !(hidden(name) || self.flags() & 4 == 0 && name.starts_with(b".")) {
                    let dir = self.file(Io::IsDir, 2) != 0;
                    let size = if dir { 0 } else { self.file(Io::Size, 2) };
                    if seen {
                        out.add(b",");
                    }
                    seen = true;
                    out.add(b"{\"name\":");
                    out.quoted(name);
                    out.add(b",\"size\":");
                    out.number(size);
                    out.add(b",\"isDirectory\":");
                    out.add(if dir { b"true" } else { b"false" });
                    out.add(b",\"isEpub\":");
                    out.add(if !dir && epub(name) {
                        b"true"
                    } else {
                        b"false"
                    });
                    out.add(b"}");
                }
                self.file(Io::Close, 2);
                self.yield_task();
                self.watchdog();
            }
            self.file(Io::Close, 0);
        }
        out.add(b"]");
        out.flush();
        self.chunk(b"");
        self.event(Event::ListDone, path.bytes(), b"");
        Ok(())
    }
    fn not_found(&self) -> Result<()> {
        if self.flags() & 2 != 0 {
            self.send(204, b"");
            return Ok(());
        }
        let uri = self.arg_or(c"", b"")?;
        let mut body = Text::new(b"404 Not Found\n\nURI: ")?;
        body.append(uri.bytes())?;
        body.append(b"\n")?;
        self.send(404, body.bytes());
        Ok(())
    }
}
fn protected(name: &[u8]) -> bool {
    let (opened, dot) = fat_segment(name);
    dot || hidden(opened)
}
fn safe(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name.iter().any(|&b| b == b'/' || b == b'\\')
}
fn epub(name: &[u8]) -> bool {
    name.get(name.len().saturating_sub(5)..)
        .is_some_and(|tail| tail.eq_ignore_ascii_case(b".epub"))
}

// SdFat discards leading spaces and trailing spaces or dots during path lookup.
fn upload_component(name: &[u8]) -> bool {
    safe(name)
        && !name.contains(&0)
        && !name.starts_with(b" ")
        && !name.ends_with(b" ")
        && !name.ends_with(b".")
}
struct Output<'a, 's> {
    data: &'a mut [u8],
    stream: Option<&'a Request<'a, 's>>,
    len: usize,
}
impl<'a, 's> Output<'a, 's> {
    fn new(data: &'a mut [u8]) -> Self {
        Self {
            data,
            len: 0,
            stream: None,
        }
    }
    fn streaming(data: &'a mut [u8], request: &'a Request<'a, 's>) -> Self {
        Self {
            data,
            len: 0,
            stream: Some(request),
        }
    }
    fn flush(&mut self) {
        if self.len != 0 {
            if let Some(request) = self.stream {
                request.chunk(self.bytes());
                self.len = 0;
            }
        }
    }
    #[inline(never)]
    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.len == self.data.len() {
                if let Some(request) = self.stream {
                    self.flush();
                    request.watchdog();
                    request.yield_task();
                }
            }
            if let Some(out) = self.data.get_mut(self.len) {
                *out = b;
            }
            self.len = self.len.saturating_add(1);
        }
    }
    fn bytes(&self) -> &[u8] {
        self.data.get(..self.len).unwrap_or(&[])
    }
    fn number(&mut self, mut n: usize) {
        let mut buf = [0u8; 20];
        let mut pos = buf.len();
        loop {
            pos -= 1;
            buf[pos] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.add(buf.get(pos..).unwrap_or(&[]));
    }
    fn quoted(&mut self, bytes: &[u8]) {
        let Ok(()) = xp_core::json::write_string(bytes, |part| {
            self.add(part);
            Ok::<_, core::convert::Infallible>(())
        });
    }
}
#[cfg(not(crust_shipping))]
/// # Safety
/// The descriptor and context must remain valid and exclusively owned for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_files(ctx: *mut c_void, services: *const Services, route: u32) {
    let Some(services) = (unsafe { services.as_ref() }) else {
        return;
    };
    Request { ctx, services }.files(route);
}
impl Request<'_, '_> {
    fn files(&self, route: u32) {
        let result = match route {
            0 => self.download(),
            1 => self.mkdir(),
            2 => self.move_file(true),
            3 => self.move_file(false),
            4 => self.delete(),
            5 => self.list(),
            6 => self.not_found(),
            _ => return,
        };
        if result.is_err() {
            self.event(Event::Oom, b"", b"");
            self.send(503, self.memory_error());
        }
    }
}
#[repr(C)]
#[derive(Default)]
pub struct Upload {
    size: usize,
    buffer_pos: usize,
    writes: usize,
    last_logged: usize,
    started_at: u32,
    write_time: u32,
    buffer: *mut u8,
    success: bool,
}
#[repr(C)]
#[derive(Default)]
pub struct WsUpload {
    total: usize,
    received: usize,
    last_progress: usize,
    complete_size: usize,
    started_at: u32,
    completed_at: u32,
    client: u8,
    active: bool,
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Transfers {
    #[cfg(not(crust_shipping))]
    files: *const Services,
    get: unsafe extern "C" fn(*mut c_void, u32) -> Span,
    set: unsafe extern "C" fn(*mut c_void, u32, Span),
    joined_path: unsafe extern "C" fn(*mut c_void, bool) -> Span,
    time: unsafe extern "C" fn(*mut c_void) -> u32,
    cancel: unsafe extern "C" fn(*mut c_void) -> bool,
    #[cfg(not(crust_shipping))]
    diagnostic: unsafe extern "C" fn(*mut c_void, u32, Span, Span, usize, usize, usize),
    ws_send: unsafe extern "C" fn(*mut c_void, u8, Span) -> bool,
    ws_memory_error: unsafe extern "C" fn(*mut c_void, u8) -> bool,
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum Field {
    UploadName,
    UploadPath,
    UploadError,
    WsName,
    WsPath,
    WsCompleteName,
    FontFamily,
    FontPath,
    PluginPath,
    PluginTmp,
    UploadStage,
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum TransferEvent {
    UploadStopped,
    UploadUnsafe,
    UploadStart,
    UploadHeap,
    UploadCollision,
    UploadOom,
    UploadCreateFailed,
    UploadCreated,
    UploadFlushFailed,
    UploadProgress,
    UploadComplete,
    UploadDiagnostics,
    UploadAborted,
    WsDisconnect,
    WsConnect,
    WsText,
    WsUnsafe,
    WsBadSize,
    WsCollision,
    WsStart,
    WsEmpty,
    WsComplete,
    WsRemoved,
    WsRemoveFailed,
}
struct Transfer<'a, 's> {
    r: Request<'a, 's>,
    #[cfg(not(crust_shipping))]
    t: &'a Transfers,
}
#[cfg(not(crust_shipping))]
impl Transfer<'_, '_> {
    fn field(&self, f: Field) -> Span {
        // SAFETY: the host descriptor lends the selected field until it is set.
        unsafe { (self.t.get)(self.r.ptr(), f as u32) }
    }
    fn set(&self, field: Field, value: &[u8]) {
        // SAFETY: the host copies the live slice synchronously.
        unsafe { (self.t.set)(self.r.ptr(), field as u32, Span::new(value)) }
    }
    fn joined(&self, ws: bool) -> Span {
        // SAFETY: the host retains the joined path for this operation.
        unsafe { (self.t.joined_path)(self.r.ptr(), ws) }
    }
    fn time(&self) -> u32 {
        // SAFETY: the active host descriptor supplies the task clock.
        unsafe { (self.t.time)(self.r.ptr()) }
    }
    fn cancel(&self) -> bool {
        // SAFETY: the active host descriptor owns the cancel latch.
        unsafe { (self.t.cancel)(self.r.ptr()) }
    }
    fn send_ws(&self, client: u8, bytes: &[u8]) -> bool {
        // SAFETY: the host consumes the frame before returning.
        unsafe { (self.t.ws_send)(self.r.ptr(), client, Span::new(bytes)) }
    }
    fn memory_ws(&self, client: u8) -> bool {
        // SAFETY: this is the active WebSocket descriptor.
        unsafe { (self.t.ws_memory_error)(self.r.ptr(), client) }
    }
}
impl Transfer<'_, '_> {
    #[inline(never)]
    fn get(&self, field: Field) -> &[u8] {
        // SAFETY: callers finish reading this field before replacing it.
        unsafe { self.field(field).bytes() }
    }
    // The descriptor is shared with the frozen host oracles. Its setter
    // returns void, so verify the copy before using a path or opening a file.
    fn store(&self, field: Field, value: &[u8]) -> Result<()> {
        self.set(field, value);
        (self.get(field) == value).then_some(()).ok_or(())
    }
    #[inline(never)]
    fn diagnostic(&self, event: TransferEvent, x: &[u8], y: &[u8], a: usize, b: usize, c: usize) {
        #[cfg(crust_shipping)]
        {
            crate::net_log::upload(event, x, y, a, b, c);
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.t.diagnostic)(
                self.r.ptr(),
                event as u32,
                Span::new(x),
                Span::new(y),
                a,
                b,
                c,
            )
        }
    }
    fn path(&self, ws: bool) -> Result<Text> {
        let mut path = Text::new(self.get(if ws { Field::WsPath } else { Field::UploadPath }))?;
        path.join(self.get(if ws { Field::WsName } else { Field::UploadName }))?;
        Ok(path)
    }
    fn free_buffer(&self, state: &mut Upload) {
        self.r.buffer(false);
        state.buffer = core::ptr::null_mut();
    }
    fn remove_upload(&self, ws: bool) -> (Span, bool) {
        let path = if !ws && !self.get(Field::UploadStage).is_empty() {
            self.field(Field::UploadStage)
        } else {
            self.joined(ws)
        };
        let removed = !path.data.is_null()
            && self
                .r
                .io(Io::Remove, 0, path.data.cast(), core::ptr::null_mut(), 0)
                != 0;
        (path, removed)
    }
    fn flush(&self, state: &mut Upload) -> bool {
        if state.buffer_pos > 0 && self.r.file(Io::IsOpen, 0) != 0 {
            self.r.watchdog();
            let started = self.time();
            let wrote = self.r.io(
                Io::Write,
                0,
                core::ptr::null(),
                state.buffer,
                state.buffer_pos,
            );
            state.write_time = state
                .write_time
                .wrapping_add(self.time().wrapping_sub(started));
            state.writes = state.writes.wrapping_add(1);
            self.r.watchdog();
            let expected = core::mem::take(&mut state.buffer_pos);
            if wrote != expected {
                self.diagnostic(
                    TransferEvent::UploadFlushFailed,
                    b"",
                    b"",
                    expected,
                    wrote,
                    0,
                );
                return false;
            }
        }
        true
    }
    fn upload(&self, state: &mut Upload, status: u32, name: &[u8], data: &[u8]) -> Result<()> {
        if status == 4 {
            if state.success {
                let mut body = Text::new(b"File uploaded successfully: ")?;
                body.append(self.get(Field::UploadName))?;
                self.r.send(200, body.bytes());
            } else {
                let error = self.get(Field::UploadError);
                self.r.send(
                    400,
                    if error.is_empty() {
                        b"Unknown error during upload"
                    } else {
                        error
                    },
                );
            }
            return Ok(());
        }
        self.r.watchdog();
        if self.r.flags() & 8 == 0 {
            self.diagnostic(TransferEvent::UploadStopped, b"", b"", 0, 0, 0);
            return Ok(());
        }
        match status {
            0 => {
                self.r.watchdog();
                self.set(Field::UploadName, name);
                state.size = 0;
                self.set(Field::UploadStage, b"");
                state.success = false;
                self.set(Field::UploadError, b"");
                state.started_at = self.time();
                state.last_logged = 0;
                state.buffer_pos = 0;
                state.write_time = 0;
                state.writes = 0;
                self.free_buffer(state);
                if !upload_component(name) {
                    self.set(Field::UploadError, b"Invalid file name");
                    self.diagnostic(TransferEvent::UploadUnsafe, name, b"", 0, 0, 0);
                    return Ok(());
                }
                let path = self.r.arg(c"path")?.ok_or(())?;
                if !path
                    .bytes()
                    .split(|&b| b == b'/')
                    .all(|part| part.is_empty() || upload_component(part))
                {
                    self.set(Field::UploadError, b"Invalid upload directory");
                    return Ok(());
                }
                let path = path.normalized()?;
                self.set(Field::UploadPath, path.bytes());
                if self.get(Field::UploadName) != name
                    || self.get(Field::UploadPath) != path.bytes()
                {
                    return Err(());
                }
                self.diagnostic(TransferEvent::UploadStart, name, path.bytes(), 0, 0, 0);
                self.diagnostic(TransferEvent::UploadHeap, b"", b"", 0, 0, 0);
                let mut path = self.path(false)?;
                if self.r.sensitive(&path) {
                    self.set(Field::UploadError, b"Cannot write protected items");
                    return Ok(());
                }
                self.r.watchdog();
                if self.r.fs(Io::Exists, 0, &path) != 0 {
                    let value = self.r.argument(c"overwrite");
                    let overwrite = matches!(c_bytes(unsafe { value.bytes() }), b"1" | b"true");
                    self.r.release_argument();
                    let directory = overwrite && self.r.fs(Io::IsDirectoryPath, 1, &path) != 0;
                    if !overwrite || directory {
                        let mut error = Text::new(if directory {
                            b"A folder with this name already exists: "
                        } else {
                            b"File already exists: "
                        })?;
                        error.append(name)?;
                        self.set(Field::UploadError, error.bytes());
                        self.diagnostic(TransferEvent::UploadCollision, path.bytes(), b"", 0, 0, 0);
                        return Ok(());
                    }
                    path.0.try_reserve_exact(5).map_err(|_| ())?;
                    path.append(b".part")?;
                    self.set(Field::UploadStage, path.bytes());
                    if self.get(Field::UploadStage).len() != path.bytes().len() {
                        return Err(());
                    }
                }
                state.buffer = self.r.buffer(true);
                if state.buffer.is_null() {
                    self.set(Field::UploadError, self.r.memory_error());
                    self.diagnostic(TransferEvent::UploadOom, b"", b"", 0, 0, 0);
                    return Ok(());
                }
                self.r.watchdog();
                if self.r.fs(Io::Create, 0, &path) == 0 {
                    let error: &[u8] = if !self.get(Field::UploadStage).is_empty()
                        && self.r.fs(Io::Exists, 0, &path) != 0
                    {
                        b"Upload stage already exists; move or rename the .part file"
                    } else {
                        b"Failed to create file on SD card"
                    };
                    self.set(Field::UploadError, error);
                    self.diagnostic(
                        TransferEvent::UploadCreateFailed,
                        path.bytes(),
                        b"",
                        0,
                        0,
                        0,
                    );
                    self.free_buffer(state);
                    return Ok(());
                }
                self.r.watchdog();
                self.diagnostic(TransferEvent::UploadCreated, path.bytes(), b"", 0, 0, 0);
            }
            1 => {
                if self.cancel() {
                    return Ok(());
                }
                if self.r.file(Io::IsOpen, 0) == 0 || !self.get(Field::UploadError).is_empty() {
                    return Ok(());
                }
                let mut remaining = data;
                while !remaining.is_empty() {
                    let space = BUFFER_CAPACITY.checked_sub(state.buffer_pos).ok_or(())?;
                    let count = space.min(remaining.len());
                    if count == 0 || state.buffer.is_null() {
                        return Err(());
                    }
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            remaining.as_ptr(),
                            state.buffer.add(state.buffer_pos),
                            count,
                        );
                    }
                    state.buffer_pos += count;
                    remaining = remaining.get(count..).ok_or(())?;
                    if state.buffer_pos >= BUFFER_CAPACITY && !self.flush(state) {
                        self.set(
                            Field::UploadError,
                            b"Failed to write to SD card - disk may be full",
                        );
                        self.r.file(Io::Close, 0);
                        self.free_buffer(state);
                        self.remove_upload(false);
                        return Ok(());
                    }
                }
                state.size = state.size.wrapping_add(data.len());
                if state.size.wrapping_sub(state.last_logged) >= 102400 {
                    self.diagnostic(
                        TransferEvent::UploadProgress,
                        b"",
                        b"",
                        state.size,
                        self.time().wrapping_sub(state.started_at) as usize,
                        state.writes,
                    );
                    state.last_logged = state.size;
                }
            }
            2 => {
                if self.r.flags() & 16 == 0 {
                    return Ok(());
                }
                if self.r.file(Io::IsOpen, 0) != 0 {
                    let flushed = self.flush(state);
                    let closed = self.r.file(Io::Close, 0) != 0;
                    if !flushed || !closed {
                        self.set(Field::UploadError, b"Failed to write final data to SD card");
                    }
                    if !flushed || !closed || !self.get(Field::UploadError).is_empty() {
                        self.remove_upload(false);
                    } else {
                        let Ok(dest) = self.path(false) else {
                            self.remove_upload(false);
                            return Err(());
                        };
                        let part = self.field(Field::UploadStage);
                        if part.len != 0 {
                            self.r.watchdog();
                            if self.r.io(
                                Io::Replace,
                                0,
                                part.data.cast(),
                                dest.ptr().cast_mut().cast(),
                                0,
                            ) == 0
                            {
                                // A failed FAT metadata sync can follow a directory entry change.
                                // Keep any surviving stage even when the destination also exists.
                                self.r.book(0, &dest, None);
                                self.r.book(3, &dest, None);
                                self.free_buffer(state);
                                if self.r.io(
                                    Io::Exists,
                                    0,
                                    part.data.cast(),
                                    core::ptr::null_mut(),
                                    0,
                                ) != 0
                                {
                                    let mut error =
                                        Text::new(b"Replace failed; the new file is kept as ")?;
                                    error.append(self.get(Field::UploadName))?;
                                    error.append(b".part")?;
                                    self.set(Field::UploadError, error.bytes());
                                } else {
                                    self.set(
                                        Field::UploadError,
                                        b"Replace failed; check the destination on the SD card",
                                    );
                                }
                                return Ok(());
                            }
                        }
                        state.success = true;
                        let elapsed = self.time().wrapping_sub(state.started_at) as usize;
                        self.diagnostic(
                            TransferEvent::UploadComplete,
                            self.get(Field::UploadName),
                            b"",
                            state.size,
                            elapsed,
                            0,
                        );
                        self.diagnostic(
                            TransferEvent::UploadDiagnostics,
                            b"",
                            b"",
                            state.writes,
                            state.write_time as usize,
                            elapsed,
                        );
                        self.r.book(0, &dest, None);
                        self.r.book(3, &dest, None);
                    }
                }
                self.free_buffer(state);
            }
            3 => {
                state.buffer_pos = 0;
                self.free_buffer(state);
                if self.r.file(Io::IsOpen, 0) != 0 {
                    self.r.file(Io::Close, 0);
                    self.remove_upload(false);
                }
                self.set(Field::UploadError, b"Upload aborted");
                self.diagnostic(TransferEvent::UploadAborted, b"", b"", 0, 0, 0);
            }
            _ => {}
        }
        Ok(())
    }
    #[inline(never)]
    fn ws_send(&self, state: &mut WsUpload, client: u8, bytes: &[u8]) {
        if self.send_ws(client, bytes) {
            self.ws_disconnected(state, client);
        }
    }
    fn ws_disconnected(&self, state: &mut WsUpload, client: u8) {
        self.diagnostic(TransferEvent::WsDisconnect, b"", b"", client as usize, 0, 0);
        if client == state.client && state.active && self.r.file(Io::IsOpen, 0) != 0 {
            self.abort_ws(state, false);
        }
    }
    fn abort_ws(&self, state: &mut WsUpload, web: bool) {
        self.r.file(Io::Close, 0);
        let (path, removed) = self.remove_upload(true);
        self.diagnostic(
            if removed {
                TransferEvent::WsRemoved
            } else {
                TransferEvent::WsRemoveFailed
            },
            unsafe { path.bytes() },
            if web { b"WEB" } else { b"WS" },
            0,
            0,
            0,
        );
        state.active = false;
        state.client = 255;
        state.last_progress = 0;
    }
    fn ws(&self, state: &mut WsUpload, client: u8, status: u32, data: &[u8]) -> Result<()> {
        match status {
            0 => {
                self.diagnostic(TransferEvent::WsDisconnect, b"", b"", client as usize, 0, 0);
                if client == state.client && state.active && self.r.file(Io::IsOpen, 0) != 0 {
                    self.abort_ws(state, false);
                }
            }
            1 => self.diagnostic(TransferEvent::WsConnect, b"", b"", client as usize, 0, 0),
            2 => {
                let msg = data.split(|&b| b == 0).next().unwrap_or(&[]);
                self.diagnostic(TransferEvent::WsText, msg, b"", client as usize, 0, 0);
                let Some(rest) = msg.strip_prefix(b"START:") else {
                    return Ok(());
                };
                if state.active {
                    self.ws_send(state, client, b"ERROR:Upload already in progress");
                    return Ok(());
                }
                let Some(first) = rest.iter().position(|&b| b == b':') else {
                    self.ws_send(state, client, b"ERROR:Invalid START format");
                    return Ok(());
                };
                let tail = rest.get(first + 1..).ok_or(())?;
                let Some(second) = tail.iter().position(|&b| b == b':') else {
                    self.ws_send(state, client, b"ERROR:Invalid START format");
                    return Ok(());
                };
                let name = rest.get(..first).ok_or(())?;
                self.store(Field::WsName, name)?;
                if !safe(name) {
                    self.diagnostic(TransferEvent::WsUnsafe, name, b"", 0, 0, 0);
                    self.ws_send(state, client, b"ERROR:Invalid file name");
                    return Ok(());
                }
                let token = tail.get(..second).ok_or(())?;
                let digits = token.strip_prefix(b"+").unwrap_or(token);
                if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
                    self.diagnostic(TransferEvent::WsBadSize, token, b"", 0, 0, 0);
                    self.ws_send(state, client, b"ERROR:Invalid START format");
                    return Ok(());
                }
                let mut total = 0usize;
                for &d in digits {
                    total = total
                        .saturating_mul(10)
                        .saturating_add((d - b'0') as usize)
                        .min(i32::MAX as usize);
                }
                state.total = total;
                let path = Text::new(tail.get(second + 1..).ok_or(())?)?.normalized()?;
                self.store(Field::WsPath, path.bytes())?;
                state.received = 0;
                state.last_progress = 0;
                state.started_at = self.time();
                let path = self.path(true)?;
                if self.r.sensitive(&path) {
                    self.ws_send(state, client, b"ERROR:Cannot write protected items");
                    return Ok(());
                }
                self.r.watchdog();
                if self.r.fs(Io::Exists, 0, &path) != 0 {
                    self.diagnostic(TransferEvent::WsCollision, path.bytes(), b"", 0, 0, 0);
                    let mut error = Text::new(b"ERROR:File already exists: ")?;
                    error.append(name)?;
                    self.ws_send(state, client, error.bytes());
                    return Ok(());
                }
                self.diagnostic(
                    TransferEvent::WsStart,
                    name,
                    path.bytes(),
                    state.total,
                    0,
                    0,
                );
                self.r.watchdog();
                if self.r.fs(Io::Create, 0, &path) == 0 {
                    self.ws_send(state, client, b"ERROR:Failed to create file");
                    state.active = false;
                    state.client = 255;
                    return Ok(());
                }
                self.r.watchdog();
                if state.total == 0 {
                    self.r.file(Io::Close, 0);
                    self.store(Field::WsCompleteName, name)?;
                    state.complete_size = 0;
                    state.completed_at = self.time();
                    self.diagnostic(TransferEvent::WsEmpty, path.bytes(), b"", 0, 0, 0);
                    self.r.book(0, &path, None);
                    self.r.book(3, &path, None);
                    self.ws_send(state, client, b"DONE");
                    state.last_progress = 0;
                } else {
                    state.client = client;
                    state.active = true;
                    self.ws_send(state, client, b"READY");
                }
            }
            3 => {
                if !state.active || self.r.file(Io::IsOpen, 0) == 0 || client != state.client {
                    self.ws_send(state, client, b"ERROR:No upload in progress");
                    return Ok(());
                }
                if data.len() > state.total.wrapping_sub(state.received) {
                    self.abort_ws(state, false);
                    self.ws_send(state, client, b"ERROR:Upload overflow");
                    return Ok(());
                }
                self.r.watchdog();
                let wrote = self.r.io(
                    Io::Write,
                    0,
                    core::ptr::null(),
                    data.as_ptr().cast_mut(),
                    data.len(),
                );
                self.r.watchdog();
                if wrote != data.len() {
                    self.abort_ws(state, false);
                    self.ws_send(state, client, b"ERROR:Write failed - disk full?");
                    return Ok(());
                }
                state.received = state.received.wrapping_add(wrote);
                if state.received.wrapping_sub(state.last_progress) >= 65536
                    || state.received >= state.total
                {
                    let mut bytes = [0u8; 64];
                    let mut out = Output::new(&mut bytes);
                    out.add(b"PROGRESS:");
                    out.number(state.received);
                    out.add(b":");
                    out.number(state.total);
                    self.ws_send(state, client, out.bytes());
                    state.last_progress = state.received;
                }
                if state.received >= state.total {
                    let path = self.path(true)?;
                    self.r.file(Io::Close, 0);
                    state.active = false;
                    state.client = 255;
                    self.store(Field::WsCompleteName, self.get(Field::WsName))?;
                    state.complete_size = state.total;
                    state.completed_at = self.time();
                    self.diagnostic(
                        TransferEvent::WsComplete,
                        self.get(Field::WsName),
                        b"",
                        state.total,
                        self.time().wrapping_sub(state.started_at) as usize,
                        0,
                    );
                    self.r.book(0, &path, None);
                    self.r.book(3, &path, None);
                    self.ws_send(state, client, b"DONE");
                    state.last_progress = 0;
                }
            }
            4 => self.abort_ws(state, true),
            _ => {}
        }
        Ok(())
    }
}
/// # Safety
/// The state and buffers must be exclusive and callbacks must preserve the descriptor loan.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_upload(
    ctx: Entry<'_, '_>,
    #[cfg(not(crust_shipping))] transfers: *const Transfers,
    state: *mut Upload,
    status: u32,
    name: Span,
    data: *const u8,
    len: usize,
) {
    #[cfg(not(crust_shipping))]
    let Some(t) = (unsafe { transfers.as_ref() }) else {
        return;
    };
    let Some(state) = (unsafe { state.as_mut() }) else {
        return;
    };
    #[cfg(not(crust_shipping))]
    let Some(services) = (unsafe { t.files.as_ref() }) else {
        return;
    };
    let transfer = Transfer {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services,
        },
        #[cfg(not(crust_shipping))]
        t,
    };
    if transfer
        .upload(state, status, unsafe { name.bytes() }, unsafe {
            Span { data, len }.bytes()
        })
        .is_err()
    {
        if status == 4 {
            transfer.r.send(503, transfer.r.memory_error());
        } else {
            let open = transfer.r.file(Io::IsOpen, 0) != 0;
            let owned = open || state.success;
            if open {
                transfer.r.file(Io::Close, 0);
            }
            transfer.free_buffer(state);
            if owned {
                transfer.remove_upload(false);
            }
            state.success = false;
        }
        transfer.set(Field::UploadError, transfer.r.memory_error());
        transfer.r.event(Event::Oom, b"", b"");
    }
}
/// # Safety
/// The state and payload must remain valid and exclusive throughout this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_ws(
    ctx: Entry<'_, '_>,
    #[cfg(not(crust_shipping))] transfers: *const Transfers,
    state: *mut WsUpload,
    client: u8,
    status: u32,
    data: *const u8,
    len: usize,
) {
    #[cfg(not(crust_shipping))]
    let Some(t) = (unsafe { transfers.as_ref() }) else {
        return;
    };
    let Some(state) = (unsafe { state.as_mut() }) else {
        return;
    };
    #[cfg(not(crust_shipping))]
    let Some(services) = (unsafe { t.files.as_ref() }) else {
        return;
    };
    let transfer = Transfer {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services,
        },
        #[cfg(not(crust_shipping))]
        t,
    };
    let was_active = state.active;
    if transfer
        .ws(state, client, status, unsafe { Span { data, len }.bytes() })
        .is_err()
    {
        if was_active || state.active || transfer.r.file(Io::IsOpen, 0) != 0 {
            transfer.abort_ws(state, status == 4);
        }
        transfer.r.event(Event::Oom, b"", b"");
        if status != 4 && transfer.memory_ws(client) {
            transfer.ws_disconnected(state, client);
        }
    }
}

/// # Safety
/// Slot zero must lend an open file; callbacks preserve its ownership and the descriptor.
#[cfg(not(crust_shipping))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_stream(ctx: *mut c_void, services: *const Services) {
    let Some(services) = (unsafe { services.as_ref() }) else {
        return;
    };
    Request { ctx, services }.stream();
}

fn c_bytes(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or(&[])
}
fn component(bytes: &[u8]) -> bool {
    // Arduino String tests emptiness by length, but indexOf uses C-string searches.
    let visible = c_bytes(bytes);
    !bytes.is_empty()
        && !visible.contains(&b'/')
        && !visible.contains(&b'\\')
        && !visible.windows(2).any(|p| p == b"..")
}

#[cfg(not(crust_shipping))]
/// # Safety
/// The selected immutable asset and transport descriptor are valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_page(
    ctx: *mut c_void,
    services: *const Services,
    assets: *const config::Asset,
    count: usize,
    page: u32,
) {
    let Some(services) = (unsafe { services.as_ref() }) else {
        return;
    };
    if assets.is_null() || page as usize >= count {
        return;
    }
    let request = Request { ctx, services };
    request.page(unsafe { &*assets.add(page as usize) });
    match page {
        0 => request.event(Event::RootPage, b"", b""),
        2 => request.event(Event::JszipPage, b"", b""),
        _ => {}
    }
}

#[cfg(all(test, feature = "sd-font-catalog"))]
pub(crate) use config::FontChoicesStage;
