//! Browser plugin routes over the shared transport and existing plugin services.
use super::{
    c_bytes, component, config::Asset, Field, Io, Request, Result, Span, Text, Transfer, Transfers,
};
use core::ffi::{c_char, c_void};

#[cfg(not(target_os = "none"))]
#[repr(C)]
pub(super) struct Entry {
    pub(super) name: Span,
    pub(super) dir: Span,
    pub(super) js: bool,
    pub(super) manifest: bool,
    pub(super) device: bool,
}
#[repr(C)]
#[derive(Default)]
pub struct Upload {
    bytes: usize,
    error: *const c_char,
    status: u16,
    started: bool,
}
#[repr(C)]
pub struct Plugins {
    pub(super) transfers: *const Transfers,
    #[cfg(not(target_os = "none"))]
    pub(super) scan: unsafe extern "C" fn(*mut c_void) -> usize,
    #[cfg(not(target_os = "none"))]
    pub(super) entry: unsafe extern "C" fn(*mut c_void, usize, *mut Entry),
    pub(super) find: unsafe extern "C" fn(*mut c_void, *const c_char) -> Span,
    #[cfg(not(target_os = "none"))]
    pub(super) read: unsafe extern "C" fn(*mut c_void, *const c_char) -> Span,
    pub(super) decode: unsafe extern "C" fn(Span, *mut u8, usize) -> i32,
    pub(super) store: unsafe extern "C" fn(*const c_char, *const u8, usize, i64) -> bool,
    pub(super) page: Asset,
    #[cfg(not(target_os = "none"))]
    pub(super) diagnostic: unsafe extern "C" fn(*mut c_void, u32, Span, Span),
    pub(super) file_tag: unsafe extern "C" fn(*mut c_void, *mut c_char) -> i32,
}
const EMPTY: Span = Span {
    data: core::ptr::null(),
    len: 0,
};
struct PluginRequest<'a> {
    t: Transfer<'a>,
    p: &'a Plugins,
}
impl PluginRequest<'_> {
    fn r(&self) -> &Request<'_> {
        &self.t.r
    }
    fn event(&self, event: Plugin, a: &[u8], b: &[u8]) {
        #[cfg(target_os = "none")]
        {
            crate::net_log::plugin(event, a, b);
        }
        #[cfg(not(target_os = "none"))]
        unsafe {
            (self.p.diagnostic)(self.r().ctx, event as u32, Span::new(a), Span::new(b))
        }
    }
    fn json(&self, code: u16, body: &[u8]) {
        unsafe {
            (self.r().services.send)(
                self.r().ctx,
                code,
                c"application/json".as_ptr(),
                Span::new(body),
            )
        }
    }
    fn disabled(&self) -> bool {
        if self.r().flags() & 32 != 0 {
            return false;
        }
        self.r().send(403, b"plugin system disabled");
        true
    }
    #[cfg(target_os = "none")]
    fn serve_list(&self) {
        let Some(mut holder) = crate::css::boxed((
            crate::plugin::scan::List::default(),
            super::server::device::Manifest::default(),
        )) else {
            self.json(503, br#"{"error":"out of memory"}"#);
            return;
        };
        let (list, scratch) = &mut *holder;
        if self.list(list, scratch).is_err() {
            self.event(Plugin::JsonOom, b"", b"");
            self.json(503, br#"{"error":"out of memory"}"#);
        }
    }
    fn list(
        &self,
        #[cfg(target_os = "none")] list: &mut crate::plugin::scan::List,
        #[cfg(target_os = "none")] scratch: &mut super::server::device::Manifest,
    ) -> Result<()> {
        #[cfg(target_os = "none")]
        list.load(super::server::xp_web_plugins_enabled())
            .map_err(|_| ())?;
        #[cfg(target_os = "none")]
        let count = list.entries().len();
        #[cfg(not(target_os = "none"))]
        let count = unsafe { (self.p.scan)(self.r().ctx) };
        let mut out = Text::new(b"[")?;
        let mut comma = false;
        for index in 0..count {
            #[cfg(target_os = "none")]
            let (entry, name, dir) = {
                let entry = list.web_entry(index);
                (entry, entry.name(), entry.dir())
            };
            #[cfg(not(target_os = "none"))]
            let (entry, name, dir) = {
                let mut entry = Entry {
                    name: EMPTY,
                    dir: EMPTY,
                    js: false,
                    manifest: false,
                    device: false,
                };
                unsafe {
                    (self.p.entry)(self.r().ctx, index, &mut entry);
                }
                let name = unsafe { entry.name.bytes() };
                let dir = unsafe { entry.dir.bytes() };
                (entry, name, dir)
            };
            let keys = [b"title".as_slice(), b"version", b"author", b"mount"];
            let mut fields: [Option<Text>; 4] = [None, None, None, None];
            for (present, file) in [
                (entry.manifest, b"/manifest.json".as_slice()),
                (entry.device, b"/device.json"),
            ] {
                if !present {
                    continue;
                }
                let mut path = Text::new(dir)?;
                path.append(file)?;
                #[cfg(target_os = "none")]
                let data = scratch.read(
                    &path,
                    if file == b"/manifest.json" {
                        65536
                    } else {
                        8192
                    },
                );
                #[cfg(not(target_os = "none"))]
                let data = unsafe { (self.p.read)(self.r().ctx, path.ptr()).bytes() };
                if let Ok(root) = crate::json::Value::parse(data, xp_core::json::reader::MAX_DEPTH)
                {
                    for (key, slot) in keys.iter().zip(&mut fields) {
                        let value = root.member(key);
                        if value.kind == xp_core::json::reader::Kind::String {
                            *slot = Some(Text::new(&value.string_or_empty()?)?);
                        }
                    }
                }
                #[cfg(target_os = "none")]
                scratch.release();
                #[cfg(not(target_os = "none"))]
                unsafe {
                    (self.p.read)(self.r().ctx, core::ptr::null());
                }
            }
            if comma {
                out.append(b",")?;
            }
            comma = true;
            out.append(b"{\"name\":")?;
            out.quoted(name)?;
            out.append(b",\"dir\":")?;
            out.quoted(dir)?;
            out.append(b",\"title\":")?;
            out.quoted(fields[0].as_ref().map_or(name, Text::bytes))?;
            out.append(b",\"mount\":")?;
            out.quoted(fields[3].as_ref().map_or(b"settings", Text::bytes))?;
            out.append(if entry.js {
                b",\"hasPluginJs\":true"
            } else {
                b",\"hasPluginJs\":false"
            })?;
            for i in [1, 2] {
                if let Some(value) = &fields[i] {
                    out.append(b",")?;
                    out.quoted(keys[i])?;
                    out.append(b":")?;
                    out.quoted(value.bytes())?;
                }
            }
            out.append(b"}")?;
        }
        out.append(b"]")?;
        self.json(200, out.bytes());
        Ok(())
    }
    fn file(&self) -> Result<()> {
        let name = self.r().arg_or(b"name\0", b"")?;
        let file = self.r().arg_or(b"file\0", b"")?;
        if !component(name.bytes()) || !component(file.bytes()) {
            self.r().send(400, b"bad plugin path");
            return Ok(());
        }
        let dir = unsafe { (self.p.find)(self.r().ctx, name.ptr()) };
        if dir.len == 0 {
            self.r().send(404, b"not found");
            return Ok(());
        }
        let mut path = Text::new(unsafe { dir.bytes() })?;
        path.append(b"/")?;
        path.append(c_bytes(file.bytes()))?;
        if self.r().fs(Io::Open, 0, &path) == 0
            || self.r().file(Io::IsOpen, 0) == 0
            || self.r().file(Io::IsDir, 0) != 0
        {
            self.r().send(404, b"not found");
            return Ok(());
        }
        let mut tag = [0u8; 35];
        let matched = unsafe { (self.p.file_tag)(self.r().ctx, tag.as_mut_ptr().cast()) };
        if matched < 0 {
            self.r().send(500, b"Failed to read file");
            return Ok(());
        }
        self.r().header(b"ETag\0", &tag[..34]);
        self.r().header(b"Cache-Control\0", b"no-cache");
        if matched != 0 {
            unsafe { (self.r().services.send)(self.r().ctx, 304, c"text/html".as_ptr(), EMPTY) };
            return Ok(());
        }
        let mime = if file.bytes().ends_with(b".js") {
            c"application/javascript"
        } else if file.bytes().ends_with(b".css") {
            c"text/css"
        } else if file.bytes().ends_with(b".html") {
            c"text/html"
        } else if file.bytes().ends_with(b".json") {
            c"application/json"
        } else if file.bytes().ends_with(b".svg") {
            c"image/svg+xml"
        } else {
            c"application/octet-stream"
        };
        unsafe {
            (self.r().services.length)(self.r().ctx, self.r().file(Io::Size, 0));
            (self.r().services.send)(self.r().ctx, 200, mime.as_ptr(), EMPTY);
        }
        self.r().stream();
        Ok(())
    }
    fn key(&self) -> Result<()> {
        if self.disabled() {
            return Ok(());
        }
        let Some(body) = self.r().arg(b"plain\0")? else {
            self.json(400, b"{\"error\":\"missing body\"}");
            return Ok(());
        };
        let Ok(root) = crate::json::Value::parse(body.bytes(), xp_core::json::reader::MAX_DEPTH)
        else {
            self.json(400, b"{\"error\":\"bad json\"}");
            return Ok(());
        };
        let path = Text::new(c_bytes(&root.member(b"path").string_or_empty()?))?;
        let key = root.member(b"key").string_or_empty()?;
        let key = Span::new(c_bytes(&key));
        let expires = root.member(b"expires").integer().unwrap_or(0);
        let mut decoded = [0; 32];
        let len = unsafe { (self.p.decode)(key, decoded.as_mut_ptr(), decoded.len()) };
        drop(body);
        if !self.r().plugin_path(path.bytes()) || !matches!(len, 16 | 32) || expires < 0 {
            self.json(400, b"{\"error\":\"bad path/key\"}");
        } else if !unsafe { (self.p.store)(path.ptr(), decoded.as_ptr(), len as usize, expires) } {
            self.json(500, b"{\"error\":\"cannot store key\"}");
        } else {
            self.json(200, b"{\"ok\":true}");
        }
        Ok(())
    }
    fn fail(&self, state: &mut Upload, status: u16, error: &'static core::ffi::CStr) {
        if self.r().file(Io::IsOpen, 0) != 0 {
            self.r().file(Io::Close, 0);
        }
        let tmp = self.t.get(Field::PluginTmp);
        if !tmp.is_empty() {
            self.r()
                .io(Io::Remove, 0, tmp.as_ptr().cast(), core::ptr::null_mut(), 0);
        }
        state.status = status;
        state.error = error.as_ptr();
    }
    fn upload(&self, s: &mut Upload, event: u32, data: &[u8]) -> Result<()> {
        match event {
            0 => {
                if self.r().file(Io::IsOpen, 0) != 0 {
                    self.r().file(Io::Close, 0);
                }
                self.t.set(Field::PluginTmp, b"");
                s.bytes = 0;
                s.started = true;
                s.status = 0;
                s.error = core::ptr::null();
                let path = self.r().arg_or(b"path\0", b"")?;
                self.t.store(Field::PluginPath, c_bytes(path.bytes()))?;
                if self.r().flags() & 32 == 0 {
                    self.fail(s, 403, c"plugin system disabled");
                    return Ok(());
                }
                let plugin = self.r().arg_or(b"plugin\0", b"")?;
                let path = self.t.get(Field::PluginPath);
                if !component(plugin.bytes()) || !self.r().plugin_path(path) {
                    self.event(Plugin::Rejected, c_bytes(plugin.bytes()), c_bytes(path));
                    self.fail(s, 400, c"bad path");
                    return Ok(());
                }
                if let Some(slash) = path.iter().rposition(|&b| b == b'/').filter(|&n| n > 0) {
                    let parent = Text::new(path.get(..slash).unwrap_or(&[]))?;
                    self.r().fs(Io::EnsureDir, 0, &parent);
                }
                let mut tmp = Text::new(path)?;
                tmp.append(b".tmp")?;
                self.t.store(Field::PluginTmp, tmp.bytes())?;
                self.r().fs(Io::Remove, 0, &tmp);
                if self.r().fs(Io::Create, 0, &tmp) == 0 {
                    self.fail(s, 500, c"cannot write");
                }
            }
            1 => {
                if s.status != 0 {
                    return Ok(());
                }
                if data.len() > (256usize * 1024).saturating_sub(s.bytes) {
                    self.fail(s, 413, c"too large");
                    return Ok(());
                }
                self.r().watchdog();
                if self.r().io(
                    Io::Write,
                    0,
                    core::ptr::null(),
                    data.as_ptr().cast_mut(),
                    data.len(),
                ) != data.len()
                {
                    self.fail(s, 500, c"sd write failed");
                    return Ok(());
                }
                s.bytes += data.len();
            }
            2 => {
                if s.status != 0 {
                    return Ok(());
                }
                self.r().file(Io::Close, 0);
                let tmp = self.t.get(Field::PluginTmp);
                let path = self.t.get(Field::PluginPath);
                if s.bytes == 0 {
                    self.fail(s, 400, c"empty body");
                } else if self.r().io(
                    Io::Replace,
                    0,
                    tmp.as_ptr().cast(),
                    path.as_ptr().cast_mut(),
                    0,
                ) == 0
                {
                    self.fail(s, 500, c"sd write failed");
                } else {
                    unsafe {
                        (self.r().services.book)(
                            self.r().ctx,
                            3,
                            path.as_ptr().cast(),
                            core::ptr::null(),
                        );
                    }
                }
            }
            3 => self.fail(s, 400, c"upload aborted"),
            4 => {
                if !s.started && self.disabled() {
                    return Ok(());
                }
                if !s.started {
                    self.json(400, b"{\"error\":\"missing file part\"}");
                } else if s.status != 0 {
                    let mut bytes = [0; 64];
                    let mut out = super::Output::new(&mut bytes);
                    out.add(b"{\"error\":\"");
                    out.add(unsafe { core::ffi::CStr::from_ptr(s.error).to_bytes() });
                    out.add(b"\"}");
                    self.json(s.status, out.bytes());
                } else {
                    let mut bytes = [0; 48];
                    let mut out = super::Output::new(&mut bytes);
                    out.add(b"{\"ok\":true,\"bytes\":");
                    out.number(s.bytes);
                    out.add(b"}");
                    self.json(200, out.bytes());
                }
                s.started = false;
            }
            _ => {}
        }
        Ok(())
    }
}
/// # Safety
/// Descriptors and context are exclusive synchronous loans as specified in xp_web.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_plugins(ctx: *mut c_void, plugins: *const Plugins, route: u32) {
    let p = unsafe { &*plugins };
    let api = unsafe { &*p.transfers };
    let r = PluginRequest {
        t: Transfer {
            r: Request {
                ctx,
                services: unsafe { &*api.files },
            },
            t: api,
        },
        p,
    };
    let result = match route {
        #[cfg(target_os = "none")]
        0 => return r.serve_list(),
        #[cfg(not(target_os = "none"))]
        0 => r.list(),
        1 => r.file(),
        2 => r.key(),
        3 => {
            if !r.disabled() {
                r.r().page(&p.page);
                r.event(Plugin::Served, b"", b"");
            }
            Ok(())
        }
        _ => return,
    };
    if result.is_err() {
        r.event(Plugin::JsonOom, b"", b"");
        r.json(503, b"{\"error\":\"out of memory\"}");
    }
}
/// # Safety
/// State and payload are exclusive loans; response event 4 needs no multipart data.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_plugin_upload(
    ctx: *mut c_void,
    plugins: *const Plugins,
    state: *mut Upload,
    event: u32,
    data: *const u8,
    len: usize,
) {
    let p = unsafe { &*plugins };
    let api = unsafe { &*p.transfers };
    let r = PluginRequest {
        t: Transfer {
            r: Request {
                ctx,
                services: unsafe { &*api.files },
            },
            t: api,
        },
        p,
    };
    let s = unsafe { &mut *state };
    let data = unsafe { Span { data, len }.bytes() };
    if r.upload(s, event, data).is_err() {
        r.fail(s, 503, c"out of memory");
    }
}

#[cfg(target_os = "none")]
use crate::net_log::Plugin;
#[cfg(not(target_os = "none"))]
enum Plugin {
    Rejected,
    Served,
    JsonOom,
}
