//! Font endpoint policy over the existing registry, installer and transfer leaves.
use super::{
    config::Asset, Field, Io, Request, Result, Span, Text, Transfer, Transfers, BUFFER_CAPACITY,
};
use core::ffi::{c_char, c_void};

const EMPTY: Span = Span {
    data: core::ptr::null(),
    len: 0,
};
#[repr(C)]
struct Family {
    name: Span,
    sizes: Span,
    files: usize,
}
#[repr(C)]
#[derive(Default)]
pub struct Upload {
    bytes: usize,
    buffer_pos: usize,
    buffer: *mut u8,
    valid: bool,
    magic_checked: bool,
    vector: bool,
}
#[cfg(feature = "sd-font-catalog")]
#[repr(C)]
pub(super) struct InstallRequest {
    pub(super) family: *const c_char,
    pub(super) filename: *const c_char,
    pub(super) root: *const c_char,
}
#[repr(C)]
pub struct Fonts {
    pub(super) transfers: *const Transfers,
    #[cfg(feature = "sd-font-catalog")]
    pub(super) registry:
        unsafe extern "C" fn(*mut c_void, *mut bool) -> *const crate::font_registry::Owner,
    #[cfg(not(feature = "sd-font-catalog"))]
    pub(super) registry: unsafe extern "C" fn(*mut c_void, u32) -> usize,
    #[cfg(not(feature = "sd-font-catalog"))]
    pub(super) family: unsafe extern "C" fn(*mut c_void, usize, *mut Family),
    #[cfg(not(feature = "sd-font-catalog"))]
    pub(super) file: unsafe extern "C" fn(*mut c_void, usize, usize) -> Span,
    #[cfg(feature = "sd-font-catalog")]
    pub(super) install: unsafe extern "C" fn(*mut c_void, u32, *const InstallRequest) -> bool,
    #[cfg(not(feature = "sd-font-catalog"))]
    pub(super) install: unsafe extern "C" fn(
        *mut c_void,
        u32,
        *const c_char,
        *const c_char,
        *mut u8,
        usize,
    ) -> bool,
    pub(super) page: Asset,
    #[cfg(not(target_os = "none"))]
    pub(super) diagnostic: unsafe extern "C" fn(*mut c_void, u32, Span, Span, usize, bool),
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Event {
    Served,
    BadFamily,
    BadName,
    DirFailed,
    Oom,
    OpenFailed,
    Started,
    BadMagic,
    WriteFailed,
    Ended,
    Aborted,
    Complete,
    Deleted,
    DeleteFailed,
}
#[repr(u32)]
enum Install {
    ValidFamily,
    ValidCpfont,
    ValidVector,
    EnsureDir,
    BuildPath,
    RemoveFamily,
}
struct FontRequest<'a> {
    transfer: Transfer<'a>,
    fonts: &'a Fonts,
}
impl FontRequest<'_> {
    fn r(&self) -> &Request<'_> {
        &self.transfer.r
    }
    #[cfg(feature = "sd-font-catalog")]
    fn owner(&self) -> (*const crate::font_registry::Owner, bool) {
        let mut vectors = false;
        let owner = unsafe { (self.fonts.registry)(self.r().ctx, &mut vectors) };
        (owner, vectors)
    }
    fn registry(&self, op: u32) -> usize {
        #[cfg(feature = "sd-font-catalog")]
        unsafe {
            use crate::font_sd::catalog::{catalog, xp_sd_catalog_dirty};
            let (owner, vectors) = self.owner();
            match op {
                0 => {
                    xp_sd_catalog_dirty(owner, 1, cfg!(feature = "vector-fonts"));
                    catalog(owner).families().len()
                }
                1 => 128,
                2 => usize::from(vectors),
                3 => {
                    xp_sd_catalog_dirty(owner, 0, vectors);
                    0
                }
                _ => 0,
            }
        }
        #[cfg(not(feature = "sd-font-catalog"))]
        unsafe {
            (self.fonts.registry)(self.r().ctx, op)
        }
    }
    fn event(&self, event: Event, a: &[u8], b: &[u8], bytes: usize, valid: bool) {
        #[cfg(target_os = "none")]
        {
            crate::net_log::font(event, a, b, bytes, valid);
        }
        #[cfg(not(target_os = "none"))]
        unsafe {
            (self.fonts.diagnostic)(
                self.r().ctx,
                event as u32,
                Span::new(a),
                Span::new(b),
                bytes,
                valid,
            );
        }
    }
    fn json(&self, code: u16, body: &[u8]) {
        unsafe {
            (self.r().services.send)(
                self.r().ctx,
                code,
                c"application/json".as_ptr(),
                Span::new(body),
            );
        }
    }
    fn install(
        &self,
        op: Install,
        family: *const c_char,
        name: *const c_char,
        out: &mut [u8],
    ) -> bool {
        #[cfg(feature = "sd-font-catalog")]
        unsafe {
            if matches!(op, Install::EnsureDir | Install::BuildPath) {
                let root = xp_core::font::registry::root(
                    family,
                    c"/.fonts".as_ptr(),
                    c"/fonts".as_ptr(),
                    crate::font_sd::catalog::xp_native_sd_path_exists,
                    false,
                );
                let root = if root.is_null() {
                    xp_core::font::registry::root(
                        core::ptr::null(),
                        c"/.fonts".as_ptr(),
                        c"/fonts".as_ptr(),
                        crate::font_sd::catalog::xp_native_sd_path_exists,
                        true,
                    )
                } else {
                    root
                };
                return if matches!(op, Install::BuildPath) {
                    xp_core::font::registry::path(
                        root,
                        family,
                        name,
                        0,
                        false,
                        out.as_mut_ptr(),
                        out.len(),
                    );
                    true
                } else {
                    let request = InstallRequest {
                        family,
                        filename: name,
                        root,
                    };
                    (self.fonts.install)(self.r().ctx, op as u32, &request)
                };
            }
        }
        #[cfg(feature = "sd-font-catalog")]
        unsafe {
            let request = InstallRequest {
                family,
                filename: name,
                root: core::ptr::null(),
            };
            (self.fonts.install)(self.r().ctx, op as u32, &request)
        }
        #[cfg(not(feature = "sd-font-catalog"))]
        unsafe {
            (self.fonts.install)(
                self.r().ctx,
                op as u32,
                family,
                name,
                out.as_mut_ptr(),
                out.len(),
            )
        }
    }
    // A catalog family shares one directory. Keep only the byte counts for
    // this response, in catalog order. Missing files report zero.
    #[cfg(feature = "sd-font-catalog")]
    #[inline(never)]
    fn file_sizes(&self, entry: &xp_core::sdfont::catalog::Family) -> super::Vec<usize> {
        let mut sizes = super::Vec::new();
        let files = entry.files();
        if sizes.try_reserve_exact(files.len()).is_err() {
            return sizes;
        }
        sizes.resize(files.len(), 0);
        let mut path = [0u8; 160];
        let Some(slash) = files.iter().find_map(|f| {
            if !entry.path(f, &mut path) {
                return None;
            }
            core::ffi::CStr::from_bytes_until_nul(&path)
                .ok()?
                .to_bytes()
                .iter()
                .rposition(|&b| b == b'/')
        }) else {
            return sizes;
        };
        path[slash] = 0;
        let r = self.r();
        if r.io(Io::Open, 0, path.as_ptr().cast(), core::ptr::null_mut(), 0) == 0 {
            return sizes;
        }
        let mut found = 0;
        while found < files.len() && r.file(Io::Next, 0) != 0 {
            if r.file(Io::IsDir, 2) == 0 {
                let mut name = [0u8; 128];
                r.io(
                    Io::Name,
                    2,
                    core::ptr::null(),
                    name.as_mut_ptr(),
                    name.len(),
                );
                if let Ok(name) = core::ffi::CStr::from_bytes_until_nul(&name) {
                    for (index, file) in files.iter().enumerate() {
                        if entry.path(file, &mut path)
                            && core::ffi::CStr::from_bytes_until_nul(&path).is_ok_and(|p| {
                                p.to_bytes().rsplit(|&b| b == b'/').next() == Some(name.to_bytes())
                            })
                        {
                            sizes[index] = r.file(Io::Size, 2);
                            found += 1;
                            break;
                        }
                    }
                }
            }
            r.file(Io::Close, 2);
        }
        r.file(Io::Close, 0);
        sizes
    }
    fn list(&self) {
        let count = self.registry(0);
        let max = self.registry(1);
        let vectors = self.registry(2) != 0;
        let request = self.r();
        unsafe { (request.services.length)(request.ctx, usize::MAX) };
        self.json(200, b"");
        let mut scratch = [0u8; 1024];
        let mut out = super::Output::streaming(&mut scratch, request);
        out.add(b"{\"maxFamilies\":");
        out.number(max);
        out.add(if vectors {
            b",\"vectorFonts\":true,\"families\":["
        } else {
            b",\"vectorFonts\":false,\"families\":["
        });
        for index in 0..count {
            #[cfg(not(feature = "sd-font-catalog"))]
            let mut family = Family {
                name: EMPTY,
                sizes: EMPTY,
                files: 0,
            };
            #[cfg(not(feature = "sd-font-catalog"))]
            unsafe {
                (self.fonts.family)(self.r().ctx, index, &mut family);
            }
            #[cfg(feature = "sd-font-catalog")]
            let mut sizes = [0u8; 256];
            #[cfg(feature = "sd-font-catalog")]
            let entry =
                unsafe { &crate::font_sd::catalog::catalog(self.owner().0).families()[index] };
            #[cfg(feature = "sd-font-catalog")]
            let family = {
                let mut present = [0u32; 8];
                for file in entry.files() {
                    present[usize::from(file.size / 32)] |= 1 << (file.size % 32);
                }
                let mut count = 0;
                for size in 0..256 {
                    if present[size / 32] & (1 << (size % 32)) != 0 {
                        sizes[count] = size as u8;
                        count += 1;
                    }
                }
                Family {
                    name: Span::new(entry.name().to_bytes()),
                    sizes: Span::new(&sizes[..count]),
                    files: entry.files().len(),
                }
            };
            if index != 0 {
                out.add(b",");
            }
            out.add(b"{\"name\":");
            out.quoted(unsafe { family.name.bytes() });
            out.add(b",\"sizes\":[");
            for (i, &size) in unsafe { family.sizes.bytes() }.iter().enumerate() {
                if i != 0 {
                    out.add(b",");
                }
                out.number(size as usize);
            }
            out.add(b"],\"files\":[");
            #[cfg(feature = "sd-font-catalog")]
            let file_sizes = self.file_sizes(entry);
            let mut comma = false;
            for i in 0..family.files {
                #[cfg(not(feature = "sd-font-catalog"))]
                let path = unsafe { (self.fonts.file)(self.r().ctx, index, i) };
                #[cfg(feature = "sd-font-catalog")]
                let mut path_bytes = [0u8; 160];
                #[cfg(feature = "sd-font-catalog")]
                let path = if entry.path(&entry.files()[i], &mut path_bytes) {
                    Span {
                        data: path_bytes.as_ptr(),
                        len: core::ffi::CStr::from_bytes_until_nul(&path_bytes)
                            .unwrap()
                            .to_bytes()
                            .len(),
                    }
                } else {
                    EMPTY
                };
                if path.data.is_null() {
                    continue;
                }
                if comma {
                    out.add(b",");
                }
                comma = true;
                out.add(b"{\"name\":");
                let name = unsafe { path.bytes() }
                    .rsplit(|&b| b == b'/')
                    .next()
                    .unwrap_or(&[]);
                out.quoted(name);
                out.add(b",\"size\":");
                #[cfg(feature = "sd-font-catalog")]
                let size = file_sizes.get(i).copied().unwrap_or(0);
                #[cfg(not(feature = "sd-font-catalog"))]
                let size =
                    if self
                        .r()
                        .io(Io::OpenRead, 0, path.data.cast(), core::ptr::null_mut(), 0)
                        != 0
                    {
                        let size = self.r().file(Io::Size, 0);
                        self.r().file(Io::Close, 0);
                        size
                    } else {
                        0
                    };
                out.number(size);
                out.add(b"}");
            }
            out.add(b"]}");
            unsafe { (request.services.yield_task)(request.ctx) };
            request.watchdog();
        }
        out.add(b"]}");
        out.flush();
        request.chunk(b"");
    }
    fn delete(&self) {
        let body = unsafe { (self.r().services.argument)(self.r().ctx, c"plain".as_ptr()) };
        let name =
            crate::json::Value::parse(unsafe { body.bytes() }, xp_core::json::reader::MAX_DEPTH)
                .ok()
                .and_then(|root| root.member(b"family").decoded().ok())
                .and_then(|name| super::Text::new(super::c_bytes(&name)).ok());
        unsafe {
            (self.r().services.argument)(self.r().ctx, core::ptr::null());
        }
        let Some(name) = name else {
            self.json(400, b"{\"error\":\"Invalid request\"}");
            return;
        };
        let ok = self.install(
            Install::RemoveFamily,
            name.ptr(),
            core::ptr::null(),
            &mut [],
        );
        if ok {
            self.registry(3);
            self.json(200, b"{\"ok\":true}");
        } else {
            self.json(500, b"{\"error\":\"Delete failed\"}");
        }
        self.event(
            if ok {
                Event::Deleted
            } else {
                Event::DeleteFailed
            },
            name.bytes(),
            b"",
            0,
            false,
        );
    }
    fn path(&self) -> &[u8] {
        self.transfer.get(Field::FontPath)
    }
    fn release(&self, state: &mut Upload) {
        state.buffer_pos = 0;
        state.buffer = unsafe { (self.r().services.buffer)(self.r().ctx, false) };
    }
    fn remove(&self) {
        let path = self.path();
        if !path.is_empty() {
            self.r().io(
                Io::Remove,
                0,
                path.as_ptr().cast(),
                core::ptr::null_mut(),
                0,
            );
        }
    }
    fn start(&self, state: &mut Upload, name: &[u8]) -> Result<()> {
        self.r().watchdog();
        if self.r().file(Io::IsOpen, 0) != 0 {
            self.r().file(Io::Close, 0);
        }
        self.transfer.set(Field::FontFamily, b"");
        self.transfer.set(Field::FontPath, b"");
        state.valid = false;
        state.magic_checked = false;
        state.vector = false;
        state.bytes = 0;
        self.release(state);
        let family = self.r().arg_or(b"family\0", b"")?;
        if !self.install(
            Install::ValidFamily,
            family.ptr(),
            core::ptr::null(),
            &mut [],
        ) {
            self.event(Event::BadFamily, family.bytes(), b"", 0, false);
            return Ok(());
        }
        let mut name = Text::new(name)?;
        for byte in &mut name.0 {
            if *byte == b' ' {
                *byte = b'_';
            }
        }
        state.vector = self.registry(2) != 0
            && self.install(Install::ValidVector, core::ptr::null(), name.ptr(), &mut []);
        if !state.vector
            && !self.install(Install::ValidCpfont, core::ptr::null(), name.ptr(), &mut [])
        {
            self.event(Event::BadName, name.bytes(), b"", 0, false);
            return Ok(());
        }
        self.transfer.store(
            Field::FontFamily,
            family
                .bytes()
                .split(|&byte| byte == 0)
                .next()
                .unwrap_or(&[]),
        )?;
        if !self.install(Install::EnsureDir, family.ptr(), core::ptr::null(), &mut []) {
            self.event(Event::DirFailed, b"", b"", 0, false);
            return Ok(());
        }
        state.buffer = unsafe { (self.r().services.buffer)(self.r().ctx, true) };
        if state.buffer.is_null() {
            self.event(Event::Oom, b"", b"", 0, false);
            return Ok(());
        }
        let mut path = [0; 128];
        self.install(Install::BuildPath, family.ptr(), name.ptr(), &mut path);
        let end = path
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(path.len().saturating_sub(1));
        self.transfer
            .store(Field::FontPath, path.get(..end).unwrap_or(&[]))?;
        if self.r().io(
            Io::Create,
            0,
            path.as_ptr().cast(),
            core::ptr::null_mut(),
            0,
        ) == 0
        {
            self.event(Event::OpenFailed, self.path(), b"", 0, false);
            self.release(state);
            return Ok(());
        }
        state.valid = true;
        self.event(Event::Started, name.bytes(), self.path(), 0, false);
        Ok(())
    }
    fn flush(&self, state: &mut Upload) -> bool {
        if self.r().io(
            Io::Write,
            0,
            core::ptr::null(),
            state.buffer,
            state.buffer_pos,
        ) != state.buffer_pos
        {
            self.event(Event::WriteFailed, self.path(), b"", 0, false);
            state.valid = false;
            return false;
        }
        true
    }
    fn write(&self, state: &mut Upload, mut data: &[u8]) {
        if unsafe { (self.transfer.t.cancel)(self.r().ctx) } || !state.valid {
            return;
        }
        self.r().watchdog();
        if !state.magic_checked && data.len() >= 8 {
            let valid = if state.vector {
                data.starts_with(b"\0\x01\0\0")
                    || data.starts_with(b"OTTO")
                    || data.starts_with(b"true")
            } else {
                data.starts_with(b"CPFONT\0\0")
            };
            if !valid {
                self.event(Event::BadMagic, b"", b"", 0, false);
                state.valid = false;
                return;
            }
            state.magic_checked = true;
        }
        if state.buffer.is_null() || state.buffer_pos > BUFFER_CAPACITY {
            state.valid = false;
            return;
        }
        while !data.is_empty() {
            let chunk = data.len().min(BUFFER_CAPACITY - state.buffer_pos);
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    state.buffer.add(state.buffer_pos),
                    chunk,
                );
            }
            state.buffer_pos += chunk;
            data = data.get(chunk..).unwrap_or(&[]);
            if state.buffer_pos == BUFFER_CAPACITY {
                if !self.flush(state) {
                    break;
                }
                state.bytes = state.bytes.wrapping_add(state.buffer_pos);
                state.buffer_pos = 0;
                self.r().watchdog();
            }
        }
    }
    fn upload(&self, state: &mut Upload, event: u32, name: &[u8], data: &[u8]) -> Result<()> {
        match event {
            0 => self.start(state, name)?,
            1 => self.write(state, data),
            2 => {
                if state.valid && state.buffer_pos != 0 {
                    self.flush(state);
                    state.bytes = state.bytes.wrapping_add(state.buffer_pos);
                    state.buffer_pos = 0;
                }
                if self.r().file(Io::IsOpen, 0) != 0 {
                    self.r().file(Io::Close, 0);
                }
                self.release(state);
                if !state.valid {
                    self.remove();
                }
                self.event(Event::Ended, b"", b"", state.bytes, state.valid);
            }
            3 => {
                self.release(state);
                if self.r().file(Io::IsOpen, 0) != 0 {
                    self.r().file(Io::Close, 0);
                }
                self.remove();
                state.valid = false;
                self.event(Event::Aborted, b"", b"", 0, false);
            }
            4 => {
                if state.valid {
                    self.registry(3);
                    self.json(200, b"{\"ok\":true}");
                    self.event(Event::Complete, self.path(), b"", 0, false);
                } else {
                    self.json(400, b"{\"error\":\"Invalid font file\"}");
                }
                state.valid = false;
            }
            _ => {}
        }
        Ok(())
    }
}
unsafe fn request<'a>(ctx: *mut c_void, fonts: *const Fonts) -> Option<FontRequest<'a>> {
    let fonts = unsafe { fonts.as_ref() }?;
    let t = unsafe { fonts.transfers.as_ref() }?;
    let services = unsafe { t.files.as_ref() }?;
    Some(FontRequest {
        transfer: Transfer {
            r: Request { ctx, services },
            t,
        },
        fonts,
    })
}
/// # Safety
/// All descriptors and callback loans must remain valid for this serialized call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_fonts(ctx: *mut c_void, fonts: *const Fonts, route: u32) {
    let Some(r) = (unsafe { request(ctx, fonts) }) else {
        return;
    };
    match route {
        0 => r.list(),
        1 => r.delete(),
        2 => {
            r.r().page(&r.fonts.page);
            r.event(Event::Served, b"", b"", 0, false);
        }
        _ => {}
    }
}
/// # Safety
/// State and input loans must remain live and exclusive until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_font_upload(
    ctx: *mut c_void,
    fonts: *const Fonts,
    state: *mut Upload,
    event: u32,
    name: Span,
    data: *const u8,
    length: usize,
) {
    let Some(r) = (unsafe { request(ctx, fonts) }) else {
        return;
    };
    let Some(state) = (unsafe { state.as_mut() }) else {
        return;
    };
    let bytes = if event == 1 && length != 0 {
        unsafe { core::slice::from_raw_parts(data, length) }
    } else {
        &[]
    };
    if r.upload(state, event, unsafe { name.bytes() }, bytes)
        .is_err()
    {
        state.valid = false;
        r.event(Event::Oom, b"", b"", 0, false);
    }
}
