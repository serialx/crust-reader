//! Flash assets, hardware facts, font inventory and installed plugins.
use super::*;
use crate::plugin::{xp_plugin_discoverable, xp_plugin_roots, xp_plugin_scan, Locations};
use core::mem::MaybeUninit;

#[repr(C)]
struct Compressed {
    bytes: Span,
    etag: Span,
}
unsafe extern "C" {
    static XP_WEB_PAGES: [Compressed; 12];
    fn xp_web_version() -> Span;
    fn xp_web_family() -> Span;
    fn xp_web_capabilities() -> Span;
    fn xp_web_board() -> Span;
    // SAFETY: WebPhysical returns the constant plugin API version.
    safe fn xp_web_api() -> i32;
    fn xp_web_rssi() -> i32;
    // SAFETY: WebPhysical reads free heap without a web session.
    #[cfg(not(target_os = "none"))]
    safe fn xp_web_heap() -> i32;
    // SAFETY: WebPhysical returns a compile-time font flag.
    safe fn xp_web_vectors() -> bool;
    fn xp_web_serial(ctx: *mut c_void, out: *mut u8) -> bool;
    fn xp_web_sha256(input: Span, out: *mut u8) -> bool;
    fn xp_web_font_registry(
        ctx: *mut c_void,
        vectors: *mut bool,
    ) -> *const crate::font_registry::Owner;
    fn xp_web_family_valid(family: *const c_char) -> bool;
    fn xp_web_family_create(root: *const c_char, family: *const c_char) -> bool;
    fn xp_web_family_remove(family: *const c_char, save: *mut bool) -> bool;
    #[cfg(not(target_os = "none"))]
    fn xp_web_font_log(ctx: *mut c_void, event: u32, a: Span, b: Span, bytes: usize, valid: bool);
    #[cfg(not(target_os = "none"))]
    fn xp_web_plugin_log(ctx: *mut c_void, event: u32, a: Span, b: Span);
    pub(super) fn xp_web_decode(text: Span, out: *mut u8, capacity: usize) -> i32;
    fn xp_web_plugins_new() -> *mut c_void;
    fn xp_web_plugins_delete(entries: *mut c_void);
    fn xp_web_scan_begin(entries: *mut c_void, roots: *const *const c_char, ops: *mut Locations);
    fn xp_web_scan_finish(entries: *mut c_void) -> usize;
    fn xp_web_scan_sample(entries: *mut c_void, index: usize, out: *mut plugins::Entry) -> bool;
    fn xp_web_scan_keep(entries: *mut c_void, to: usize, from: usize);
    fn xp_web_manifest(entries: *mut c_void, path: *const c_char, limit: usize) -> Span;
    fn xp_web_file_digest(file: *mut xp_core::sdfont::io::Slot, hex: *mut c_char) -> bool;
}

pub(super) fn asset(id: Page) -> config::Asset {
    let mime = id.mime();
    // SAFETY: both spans refer to immutable flash for the firmware lifetime.
    let page = unsafe { &XP_WEB_PAGES[id as usize] };
    config::Asset {
        request_header: if_none_match,
        send_asset,
        asset: page.bytes,
        etag: page.etag,
        content_type: mime.as_ptr(),
    }
}

unsafe extern "C" fn read(p: *mut c_void, field: status::Text, ap: bool) -> Span {
    use status::Text::*;
    match field {
        Version => xp_web_version(),
        Family => xp_web_family(),
        Capabilities => xp_web_capabilities(),
        Plugin => argument(p, c"plugin".as_ptr()),
        Device => xp_web_board(),
        Ip => {
            let bytes = &mut context(p).ip;
            let n = routes::xp_web_ip(ap, bytes.as_mut_ptr());
            Span::new(&bytes[..n])
        }
    }
}
unsafe extern "C" fn number(_: *mut c_void, field: status::Number) -> i32 {
    use status::Number::*;
    match field {
        Api => xp_web_api(),
        Rssi => xp_web_rssi(),
        Heap => xp_web_heap(),
        Time => xp_web_ticks() as i32,
        EmbeddedFonts => xp_web_vectors() as i32,
    }
}
unsafe extern "C" fn hash(_: *mut c_void, plugin: Span, out: *mut u8) -> bool {
    let mut secret = [0; 32];
    if !crate::app::web_key::load(&mut secret) {
        return false;
    }
    let mut input = [0; 96];
    input[..32].copy_from_slice(&secret);
    input[32..32 + plugin.len].copy_from_slice(plugin.bytes());
    xp_web_sha256(Span::new(&input[..32 + plugin.len]), out)
}
unsafe extern "C" fn json(p: *mut c_void, code: u16, data: Span) {
    context(p).send(code, b"application/json", data.bytes())
}
const STATUS: status::Services = status::Services {
    read,
    number,
    hash,
    serial: xp_web_serial,
    send: json,
};

unsafe extern "C" fn install(
    _: *mut c_void,
    operation: u32,
    r: *const fonts::InstallRequest,
) -> bool {
    let r = &*r;
    match operation {
        0 => xp_web_family_valid(r.family),
        1 => crate::font_policy::accepts(r.filename, xp_core::sdfont::install::bitmap),
        2 => crate::font_policy::accepts(r.filename, xp_core::sdfont::install::vector),
        3 => xp_web_family_create(r.root, r.family),
        5 => {
            let mut save = false;
            let ok = xp_web_family_remove(r.family, &mut save);
            if save {
                crate::settings::save::save();
            }
            ok
        }
        _ => false,
    }
}
pub(super) unsafe fn font_owner(p: *mut c_void) -> *const crate::font_registry::Owner {
    xp_web_font_registry(p, &mut false)
}
fn fonts() -> fonts::Fonts {
    fonts::Fonts {
        transfers: &transfers::TRANSFERS,
        registry: xp_web_font_registry,
        install,
        page: asset(Page::Fonts),
        #[cfg(not(target_os = "none"))]
        diagnostic: xp_web_font_log,
    }
}
unsafe extern "C" fn scan(p: *mut c_void) -> usize {
    if !xp_web_plugins_enabled() {
        return 0;
    }
    let holder = context(p).physical;
    let mut ops = MaybeUninit::uninit();
    xp_web_scan_begin(holder, xp_plugin_roots.0.as_ptr(), ops.as_mut_ptr());
    xp_plugin_scan(ops.as_ptr(), false);
    let mut kept = 0;
    for index in 0..xp_web_scan_finish(holder) {
        let mut entry = MaybeUninit::uninit();
        let quarantined = xp_web_scan_sample(holder, index, entry.as_mut_ptr());
        let entry = entry.assume_init();
        if xp_plugin_discoverable(quarantined, entry.js, entry.device, entry.manifest) {
            if kept != index {
                xp_web_scan_keep(holder, kept, index)
            }
            kept += 1;
        }
    }
    kept
}
unsafe extern "C" fn entry(p: *mut c_void, i: usize, out: *mut plugins::Entry) {
    xp_web_scan_sample(context(p).physical, i, out);
}
unsafe extern "C" fn find(p: *mut c_void, name: *const c_char) -> Span {
    let c = context(p);
    if !xp_web_plugins_enabled() {
        return EMPTY;
    }
    let name = CStr::from_ptr(name).to_bytes();
    let path = &mut c.scratch;
    for root in xp_plugin_roots.0 {
        let dir = CStr::from_ptr(root).to_bytes();
        path.clear();
        if path.try_reserve_exact(dir.len() + name.len() + 16).is_err() {
            c.app.http_oom = true;
            return EMPTY;
        }
        path.extend_from_slice(dir);
        path.push(b'/');
        path.extend_from_slice(name);
        path.push(0);
        if !storage::xp_web_sd_exists(path.as_ptr().cast()) {
            continue;
        }
        path.pop();
        let end = path.len();
        path.extend_from_slice(b"/.installing\0");
        if storage::xp_web_sd_exists(path.as_ptr().cast()) {
            return EMPTY;
        }
        path.truncate(end);
        path.push(0);
        return Span::new(&path[..end]);
    }
    EMPTY
}
unsafe extern "C" fn manifest(p: *mut c_void, path: *const c_char) -> Span {
    let limit = if !path.is_null() && CStr::from_ptr(path).to_bytes().ends_with(b"/manifest.json") {
        65536
    } else {
        8192
    };
    xp_web_manifest(context(p).physical, path, limit)
}
unsafe extern "C" fn store(path: *const c_char, key: *const u8, len: usize, expires: i64) -> bool {
    let path = crate::app::abi::Text::from_bytes(CStr::from_ptr(path).to_bytes());
    crate::app::web_key::write(path, core::slice::from_raw_parts(key, len), expires) == 0
}
unsafe extern "C" fn file_tag(p: *mut c_void, etag: *mut c_char) -> i32 {
    let c = context(p);
    // SAFETY: plugins::file provides 35 bytes. The SDK writes 32 hex digits
    // and a terminator, which becomes the closing quote on success.
    let tag = core::slice::from_raw_parts_mut(etag.cast::<u8>(), 35);
    if !xp_web_file_digest(c.app.files.at(0), tag[1..].as_mut_ptr().cast()) {
        return -1;
    }
    tag[0] = b'"';
    tag[33..].copy_from_slice(b"\"\0");
    i32::from(c.cache_tag() == Some(&tag[..34]))
}
fn plugins() -> plugins::Plugins {
    plugins::Plugins {
        transfers: &transfers::TRANSFERS,
        scan,
        entry,
        find,
        read: manifest,
        decode: xp_web_decode,
        store,
        page: asset(Page::Runner),
        #[cfg(not(target_os = "none"))]
        diagnostic: xp_web_plugin_log,
        file_tag,
    }
}
impl Context<'_> {
    pub(super) fn page(&mut self, id: Page) {
        Request {
            ctx: self.ptr(),
            services: &FILES,
        }
        .page(&asset(id))
    }
    pub(super) fn status(&mut self) {
        unsafe { status::xp_web_status(self.ptr(), &STATUS, self.app.ap) }
    }
    pub(super) fn fonts(&mut self, route: u32) {
        unsafe { fonts::xp_web_fonts(self.ptr(), &fonts(), route) }
    }
    pub(super) fn font_upload(&mut self, event: u32, name: Span, bytes: &[u8]) {
        let mut state = mem::take(&mut self.app.font);
        unsafe {
            fonts::xp_web_font_upload(
                self.ptr(),
                &fonts(),
                &mut state,
                event,
                name,
                bytes.as_ptr(),
                bytes.len(),
            )
        };
        self.app.font = state;
    }
    pub(super) fn plugins(&mut self, route: u32) {
        if route == 0 {
            self.physical = unsafe { xp_web_plugins_new() };
            if self.physical.is_null() {
                self.send(503, b"application/json", br#"{"error":"out of memory"}"#);
                return;
            }
        }
        unsafe { plugins::xp_web_plugins(self.ptr(), &plugins(), route) };
        if route == 0 {
            unsafe { xp_web_plugins_delete(self.physical) };
            self.physical = ptr::null_mut()
        }
    }
    pub(super) fn plugin_upload(&mut self, event: u32, bytes: &[u8]) {
        let mut state = mem::take(&mut self.app.plugin);
        unsafe {
            plugins::xp_web_plugin_upload(
                self.ptr(),
                &plugins(),
                &mut state,
                event,
                bytes.as_ptr(),
                bytes.len(),
            )
        };
        self.app.plugin = state;
    }
}

#[cfg(target_os = "none")]
use crate::net_log::xp_web_heap;
