//! The device HAL of the plugin binding. Every operation is the native call
//! PluginCatalogActivity made, through XP_PLUGIN_PHYSICAL, or the shell's
//! file transfer for downloads. Paths are copied with a NUL; a path with an
//! inner NUL fails, as a C string of it would name a different file.
use super::*;
use crate::app::catalog::plugin_physical::{Header, RequestStorage, PHYSICAL};
use crate::app::catalog::shell::{Download, Shell, Transfer};
use crate::app::epub::events::{self, Ports};
use crate::plugin::{drain::catalog::device as transport, Event, Var};
use core::{
    cell::Cell,
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::opds::browse;

extern "C" {
    fn heap_caps_get_largest_free_block(caps: u32) -> usize;
}
const MALLOC_CAP_8BIT: u32 = 1 << 2;

/// The path with a NUL; Err(true) when the copy cannot be allocated.
fn c(path: &[u8]) -> Result<Bytes, bool> {
    if path.contains(&0) {
        return Err(false);
    }
    let mut out = Bytes::new();
    out.try_reserve_exact(path.len() + 1).map_err(|_| true)?;
    out.extend_from_slice(path);
    out.push(0);
    Ok(out)
}
/// std::string::c_str of a value with an inner NUL ends there.
fn c_lossy(text: &[u8]) -> Result<Bytes, bool> {
    c(&text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())])
}
fn p(path: &Bytes) -> *const c_char {
    path.as_ptr().cast()
}

/// A HalFile on the native heap. Closed on drop.
pub(in crate::app) struct File(*mut c_void);
impl Drop for File {
    fn drop(&mut self) {
        unsafe { (PHYSICAL.close)(self.0) }
    }
}
impl File {
    fn open(path: &Bytes, read: bool) -> Option<Self> {
        let handle = unsafe { (PHYSICAL.open)(p(path), read) };
        (!handle.is_null()).then_some(Self(handle))
    }
    fn directory(&self) -> bool {
        unsafe { (PHYSICAL.is_directory)(self.0) }
    }
}
impl Reader for File {
    fn file_size(&self) -> Option<usize> {
        (!self.directory()).then(|| unsafe { (PHYSICAL.size)(self.0) })
    }
    fn read(&mut self, buffer: &mut [u8]) -> isize {
        unsafe { (PHYSICAL.read)(self.0, buffer.as_mut_ptr(), buffer.len()) as isize }
    }
}

/// openNextFile over one plugin root, with the device's memory note.
pub(in crate::app) struct Directory(File, *const Cell<bool>);
impl Iterator for Directory {
    type Item = (Bytes, bool);
    fn next(&mut self) -> Option<(Bytes, bool)> {
        let mut name = [0u8; 128];
        let mut directory = false;
        if !unsafe {
            (PHYSICAL.next)(
                (self.0).0,
                name.as_mut_ptr().cast(),
                name.len(),
                &mut directory,
            )
        } {
            return None;
        }
        let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let Some(name) = join(&[&name[..len]]) else {
            // The device outlives every scan of its roots.
            unsafe { (*self.1).set(true) };
            return None;
        };
        Some((name, directory))
    }
}

pub(in crate::app) struct Device<S: crate::app::catalog::shell::Screen> {
    pub shell: *const Shell<S>,
    session: *mut c_void,
    // An allocation failed since the binding last took this note.
    memory: Cell<bool>,
}
impl<S: crate::app::catalog::shell::Screen> Device<S> {
    pub fn new(shell: *const Shell<S>) -> Self {
        Self {
            shell,
            session: ptr::null_mut(),
            memory: Cell::new(false),
        }
    }
    fn shell(&self) -> &Shell<S> {
        unsafe { &*self.shell }
    }
    /// `c(path)`, noting an allocation failure.
    fn c(&self, path: &[u8]) -> Option<Bytes> {
        self.note(c(path))
    }
    fn note(&self, path: Result<Bytes, bool>) -> Option<Bytes> {
        if path == Err(true) {
            self.memory.set(true)
        }
        path.ok()
    }
    fn open_file(&self, path: &[u8], read: bool) -> Option<File> {
        File::open(&self.c(path)?, read)
    }
}
impl<S: crate::app::catalog::shell::Screen> Drop for Device<S> {
    fn drop(&mut self) {
        self.session(None)
    }
}

impl<S: crate::app::catalog::shell::Screen> FilesIo for Device<S> {
    /// Storage.readBoundedFile / readFileToString: same open, cap and heap
    /// reserve.
    fn read(&mut self, path: &[u8], limit: usize) -> Option<Bytes> {
        let mut file = self.open_file(path, true)?;
        let size = file.file_size()?;
        if size == 0 || size > limit {
            return None;
        }
        if unsafe { heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) } < size + 512 {
            return None;
        }
        let mut out = Bytes::new();
        if out.try_reserve_exact(size).is_err() {
            self.memory.set(true);
            return None;
        }
        out.resize(size, 0);
        (file.read(&mut out) == size as isize).then_some(out)
    }
    fn write(&mut self, path: &[u8], data: &[u8]) -> bool {
        self.c(path)
            .is_some_and(|path| unsafe { (PHYSICAL.write)(p(&path), data.as_ptr(), data.len()) })
    }
    fn memory(&self) {
        self.memory.set(true)
    }
    fn out_of_memory(&self) -> bool {
        self.memory.get()
    }
}

impl<S: crate::app::catalog::shell::Screen> Disk for Device<S> {
    type Directory = Directory;
    /// PluginLocations::scanPlugins: nothing while plugins are disabled.
    fn open_dir(&mut self, path: &[u8]) -> Option<Directory> {
        if !unsafe { (PHYSICAL.plugins_enabled)() } {
            return None;
        }
        let root = self.open_file(path, false)?;
        root.directory().then_some(Directory(root, &self.memory))
    }
    fn exists(&mut self, path: &[u8]) -> bool {
        self.c(path)
            .is_some_and(|path| unsafe { (PHYSICAL.exists)(p(&path)) })
    }
}

impl<S: crate::app::catalog::shell::Screen> Client for Device<S> {
    /// pluginhttp::request / requestToFile on the catalog session.
    fn request(&mut self, request: &Spec, limit: usize, file: Option<&[u8]>) -> (i32, Bytes) {
        let dest = match file.map(|f| self.c(f)) {
            Some(None) => return (-1, Bytes::new()),
            Some(Some(dest)) => Some(dest),
            None => None,
        };
        let mut headers = Vec::new();
        if headers.try_reserve_exact(request.headers.len()).is_err() {
            self.memory.set(true);
            return (-1, Bytes::new());
        }
        headers.extend(request.headers.iter().map(|(k, v)| Header {
            key: transport::span(k),
            value: transport::span(v),
        }));
        let mut storage = MaybeUninit::<RequestStorage>::uninit();
        let mut ops = MaybeUninit::<transport::Transport>::uninit();
        unsafe {
            if !(PHYSICAL.request)(
                storage.as_mut_ptr(),
                self.session,
                transport::span(&request.url),
                transport::span(&request.method),
                transport::span(&request.body),
                headers.as_ptr(),
                headers.len(),
                limit,
                dest.as_ref().map_or(ptr::null(), p),
                ops.as_mut_ptr(),
            ) {
                return (-1, Bytes::new());
            }
            let (status, body, memory) = transport::run(ops.assume_init_ref());
            (PHYSICAL.release)(storage.as_mut_ptr());
            if memory {
                self.memory.set(true)
            }
            (status, body)
        }
    }
}

impl<S: crate::app::catalog::shell::Screen> Hal for Device<S> {
    type File = File;
    fn open(&mut self, path: &[u8]) -> Option<File> {
        self.open_file(path, true)
    }
    fn largest_block(&self) -> usize {
        unsafe { heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) }
    }
    /// session.reset() for None, else a new session.
    fn session(&mut self, reuse: Option<bool>) {
        if !self.session.is_null() {
            unsafe { (PHYSICAL.close_session)(self.session) };
            self.session = ptr::null_mut();
        }
        if let Some(reuse) = reuse {
            self.session = unsafe { (PHYSICAL.session)(reuse) };
            if self.session.is_null() {
                self.memory.set(true);
            }
        }
    }
    fn remove(&mut self, path: &[u8]) -> bool {
        self.c(path)
            .is_some_and(|path| unsafe { (PHYSICAL.remove)(p(&path)) })
    }
    fn mkdir(&mut self, path: &[u8]) -> bool {
        self.c(path)
            .is_some_and(|path| unsafe { (PHYSICAL.mkdir)(p(&path)) })
    }
    /// Storage.open(path) && isDirectory().
    fn directory(&mut self, path: &[u8]) -> bool {
        self.open_file(path, false).is_some_and(|f| f.directory())
    }
    fn rmdir(&mut self, path: &[u8], recursive: bool) -> bool {
        self.c(path).is_some_and(|path| unsafe {
            if recursive {
                (PHYSICAL.remove_dir)(p(&path))
            } else {
                (PHYSICAL.rmdir)(p(&path))
            }
        })
    }
    fn replace_all(&mut self, staged: &[Bytes]) -> Result<(), usize> {
        let Some(longest) = staged.iter().map(Vec::len).max() else {
            return Ok(());
        };
        // `c` of each path, into two copies reserved before the first move.
        let (mut from, mut to) = (Bytes::new(), Bytes::new());
        if from.try_reserve_exact(longest + 1).is_err()
            || to.try_reserve_exact(longest + 1).is_err()
        {
            self.memory.set(true);
            return Err(0);
        }
        for (i, path) in staged.iter().enumerate() {
            let dest = &path[..path.len() - 4];
            if path.contains(&0) {
                return Err(i);
            }
            for (out, text) in [(&mut from, &path[..]), (&mut to, dest)] {
                out.clear();
                out.extend_from_slice(text);
                out.push(0);
            }
            if !unsafe { (PHYSICAL.replace)(p(&from), p(&to)) } {
                return Err(i);
            }
        }
        Ok(())
    }
    /// SETTINGS.pluginHubPromptHidden = 1; SETTINGS.saveToFile().
    fn hide_prompt(&mut self) {
        unsafe { *(PHYSICAL.hub_prompt)() = 1 };
        crate::settings::save::save();
    }
    fn hidden(&self) -> bool {
        unsafe { (PHYSICAL.hub_hidden)() }
    }
    /// CatalogActivity::downloadFile(url, dest, user, password, headers).
    fn install_file(
        &mut self,
        request: &RequestBytes,
        dest: &[u8],
    ) -> Result<(), install::Failure> {
        let mut headers = Vec::new();
        if headers
            .try_reserve_exact(request.spec.headers.len())
            .is_err()
        {
            self.memory.set(true);
            return Err(install::Failure::File);
        }
        headers.extend(
            request
                .spec
                .headers
                .iter()
                .map(|(k, v)| (k.as_slice(), v.as_slice())),
        );
        let (user, password) = request
            .basic
            .as_ref()
            .map_or((&[][..], &[][..]), |(u, p)| (u.as_slice(), p.as_slice()));
        let shell = self.shell();
        let result = shell.download(Transfer {
            url: &request.spec.url,
            dest,
            user,
            password,
            headers: &headers,
            post: None,
            disposition: None,
        });
        match result {
            Download::Ok => Ok(()),
            other => Err(install::Failure::Transfer(
                other as u32,
                shell.last_status(),
            )),
        }
    }
    /// StringUtils::sanitizeFilenamePreservingExtension of the C string.
    fn sanitize(&self, name: &[u8]) -> Bytes {
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
        let mut out = Bytes::new();
        match browse::sanitize_filename_preserving_extension(name, browse::FILENAME_MAX, &mut out) {
            Ok(()) => out,
            Err(error) => {
                if error == crate::opds::Error::Allocation {
                    self.memory.set(true)
                }
                Bytes::new()
            }
        }
    }
    /// clearBookCache, then markLibraryIndexDirty for a library book file.
    fn clear_book(&mut self, dest: &[u8]) {
        let Some(path) = self.note(c_lossy(dest)) else {
            return;
        };
        let path = &path[..path.len() - 1];
        let shell = self.shell();
        if let Some(cache) = crate::app::files::device::cache_path(path) {
            let cache = cache.bytes();
            if cache.is_empty() {
                return;
            }
            if let Some(dir) = self.c(cache) {
                if unsafe { (PHYSICAL.exists)(p(&dir)) && !(PHYSICAL.remove_dir)(p(&dir)) } {
                    if let Some(line) =
                        self.note(join(&[b"Failed to clear cache: ", cache]).ok_or(true))
                    {
                        shell.log(1, b"BookCache", &line);
                    }
                }
            }
            // join allocates, so guard the argument as well as the callback.
            if crate::app::epub::logging::compiled(0) {
                if let Some(line) =
                    self.note(join(&[b"Done checking metadata cache for: ", path]).ok_or(true))
                {
                    shell.log(0, b"BookCache", &line);
                }
            }
        }
        if crate::library::builder::book(path) {
            mark_library_dirty();
        }
    }
    /// pluginevents::emit(BookDownloaded, {path, title, plugin}).
    fn downloaded(&mut self, plugin: &[u8], dest: &[u8], title: &[u8]) {
        let (Some(plugin), Some(dest), Some(title)) = (
            self.note(c_lossy(plugin)),
            self.note(c_lossy(dest)),
            self.note(c_lossy(title)),
        ) else {
            return;
        };
        let var = |key: &'static CStr, value: &Bytes| Var {
            key: key.as_ptr(),
            value: p(value),
        };
        let vars = [
            var(c"path", &dest),
            var(c"title", &title),
            var(c"plugin", &plugin),
        ];
        unsafe {
            let ports = Ports {
                subscribers: PHYSICAL.subscribers,
                codec: PHYSICAL.event_codec,
                append: PHYSICAL.event_append,
            };
            events::emit(&ports, Event::BookDownloaded, &vars)
        }
    }
    /// md5Hex.
    fn digest(&self, bytes: &[u8]) -> [u8; 32] {
        let mut out = [0u8; 33];
        unsafe { (PHYSICAL.md5)(bytes.as_ptr(), bytes.len(), out.as_mut_ptr().cast()) };
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&out[..32]);
        digest
    }
    fn table(&mut self) -> *mut Table {
        // The table itself is mutable; pluginevents only lends a const view.
        unsafe { (PHYSICAL.subscribers)().cast_mut().cast() }
    }
    fn reset_memory(&mut self) {
        self.memory.set(false)
    }
}

/// firmwareidentity, as the catalog templates expand it.
pub(in crate::app) fn identity() -> Identity<'static> {
    let text = |s: *const c_char| unsafe { CStr::from_ptr(s).to_bytes() };
    let physical = unsafe { &PHYSICAL };
    Identity {
        family: text(physical.family),
        version: text(physical.version),
        capabilities: text(physical.capabilities),
        api: physical.api,
    }
}

/// library::markLibraryIndexDirty, as the OPDS browser marks it.
fn mark_library_dirty() {
    const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
    let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
    let at = storage.as_mut_ptr().cast();
    let mut dirty = ptr::null_mut();
    unsafe {
        let io = (PHYSICAL.library)(at, &mut dirty);
        crate::library::builder::dirty(&*io, &mut *dirty, 1);
        (PHYSICAL.library)(at, ptr::null_mut());
    }
}
