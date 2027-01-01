//! Flash assets, hardware facts, font inventory and installed plugins.
use super::*;
use crate::plugin::xp_plugin_roots;
#[cfg(not(crust_shipping))]
#[path = "../../../../../../test/plugin_policy/scan/web.rs"]
mod oracle;

#[repr(C)]
struct Compressed {
    bytes: Span,
    etag: Span,
}
unsafe extern "C" {
    fn xp_web_file_digest(file: *mut xp_core::sdfont::io::Slot, hex: *mut c_char) -> bool;
    #[cfg(crust_shipping)]
    fn xp_web_manifest(slot: *mut c_void, path: *const c_char, limit: usize) -> Span;
    static XP_WEB_PAGES: [Compressed; 12];
    // SAFETY: WebPhysical returns views of static firmware strings.
    safe fn xp_web_version() -> Span;
    safe fn xp_web_family() -> Span;
    safe fn xp_web_capabilities() -> Span;
    safe fn xp_web_board() -> Span;
    // SAFETY: WebPhysical returns the constant plugin API version.
    safe fn xp_web_api() -> i32;
    fn xp_web_rssi() -> i32;
    // SAFETY: WebPhysical reads free heap without a web session.
    #[cfg(not(crust_shipping))]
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
    fn xp_web_forget_family(family: *const c_char) -> bool;
    #[cfg(not(crust_shipping))]
    fn xp_web_font_log(ctx: *mut c_void, event: u32, a: Span, b: Span, bytes: usize, valid: bool);
    #[cfg(not(crust_shipping))]
    fn xp_web_plugin_log(ctx: *mut c_void, event: u32, a: Span, b: Span);
}

pub(super) fn asset(id: Page) -> config::Asset {
    let mime = id.mime();
    // SAFETY: both spans refer to immutable flash for the firmware lifetime.
    let page = unsafe { &XP_WEB_PAGES[id as usize] };
    #[cfg(crust_shipping)]
    // SAFETY: the table contains immutable flash spans for the life of the device.
    unsafe {
        config::Asset {
            asset: page.bytes.bytes(),
            etag: page.etag.bytes(),
            content_type: mime,
        }
    }
    #[cfg(not(crust_shipping))]
    config::Asset {
        request_header: if_none_match,
        send_asset,
        asset: page.bytes,
        etag: page.etag,
        content_type: mime.as_ptr(),
    }
}

impl Context<'_> {
    fn status_read(&mut self, field: status::Text, ap: bool) -> Span {
        use status::Text::*;
        match field {
            Version => xp_web_version(),
            Family => xp_web_family(),
            Capabilities => xp_web_capabilities(),
            Plugin => self.argument(c"plugin"),
            Device => xp_web_board(),
            Ip => {
                let bytes = &mut self.ip;
                let n = crate::web::address(ap, bytes);
                Span::new(&bytes[..n])
            }
        }
    }
}
#[cfg(crust_shipping)]
impl Request<'_, '_> {
    pub(in crate::web) fn status_read(&self, field: status::Text, ap: bool) -> Span {
        self.visit(|c| c.status_read(field, ap))
    }
    pub(in crate::web) fn status_serial(&self, out: &mut [u8; 32]) -> bool {
        // SAFETY: WebPhysical writes at most 256 bits synchronously.
        unsafe { xp_web_serial(self.ptr(), out.as_mut_ptr()) }
    }
}
pub(in crate::web) fn status_number(field: status::Number) -> i32 {
    use status::Number::*;
    match field {
        Api => xp_web_api(),
        // SAFETY: the session owns the active radio on the loop task.
        Rssi => unsafe { xp_web_rssi() },
        Heap => xp_web_heap(),
        Time => ticks() as i32,
        EmbeddedFonts => xp_web_vectors() as i32,
    }
}
pub(in crate::web) fn status_hash(plugin: &[u8], out: &mut [u8; 32]) -> bool {
    let mut secret = [0; 32];
    if !crate::app::web_key::load(&mut secret) {
        return false;
    }
    let mut input = [0; 96];
    input[..32].copy_from_slice(&secret);
    input[32..32 + plugin.len()].copy_from_slice(plugin);
    // SAFETY: WebPhysical reads input synchronously and writes a 32-byte digest.
    unsafe { xp_web_sha256(Span::new(&input[..32 + plugin.len()]), out.as_mut_ptr()) }
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn read(p: *mut c_void, field: status::Text, ap: bool) -> Span {
    context(p).status_read(field, ap)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn number(_: *mut c_void, field: status::Number) -> i32 {
    status_number(field)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn hash(_: *mut c_void, plugin: Span, out: *mut u8) -> bool {
    status_hash(plugin.bytes(), &mut *out.cast())
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn json(p: *mut c_void, code: u16, data: Span) {
    context(p).send(code, b"application/json", data.bytes())
}
#[cfg(not(crust_shipping))]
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
        5 => xp_web_family_valid(r.family) && remove_family(core::ffi::CStr::from_ptr(r.family)),
        _ => false,
    }
}
fn remove_family(family: &core::ffi::CStr) -> bool {
    let mut found = false;
    for root in [b"/.fonts/".as_slice(), b"/fonts/"] {
        // Match the two snprintf calls, including truncation and the final NUL.
        let mut dir = [0; 160];
        for (out, &byte) in dir[..159]
            .iter_mut()
            .zip(root.iter().chain(family.to_bytes()))
        {
            *out = byte;
        }
        let path = core::ffi::CStr::from_bytes_until_nul(&dir).unwrap_or(c"");
        if !crate::hal::sd::exists(path) {
            continue;
        }
        if !crate::hal::sd::clear_directory(path) {
            #[cfg(crust_shipping)]
            crate::net_log::remove_family(path);
            return false;
        }
        found = true;
    }
    // SAFETY: family is still live and the settings leaf only compares it synchronously.
    if found && unsafe { xp_web_forget_family(family.as_ptr()) } {
        crate::settings::save::save();
    }
    true
}
pub(super) unsafe fn font_owner(p: *mut c_void) -> *const crate::font_registry::Owner {
    xp_web_font_registry(p, &mut false)
}
fn fonts() -> fonts::Fonts {
    fonts::Fonts {
        #[cfg(not(crust_shipping))]
        transfers: &transfers::TRANSFERS,
        registry: xp_web_font_registry,
        install,
        page: asset(Page::Fonts),
        #[cfg(not(crust_shipping))]
        diagnostic: xp_web_font_log,
    }
}
impl Context<'_> {
    fn find_plugin(&mut self, name: &[u8]) -> Option<&[u8]> {
        if !xp_web_plugins_enabled() {
            return None;
        }
        let path = &mut self.scratch;
        for root in xp_plugin_roots.0 {
            // SAFETY: xp_plugin_roots contains immutable terminated firmware strings.
            let dir = unsafe { CStr::from_ptr(root) }.to_bytes();
            path.clear();
            if path.try_reserve_exact(dir.len() + name.len() + 16).is_err() {
                self.app.http_oom = true;
                return None;
            }
            path.extend_from_slice(dir);
            path.push(b'/');
            path.extend_from_slice(name);
            path.push(0);
            if !CStr::from_bytes_until_nul(path).is_ok_and(crate::hal::sd::exists) {
                continue;
            }
            path.pop();
            let end = path.len();
            path.extend_from_slice(b"/.installing\0");
            if CStr::from_bytes_until_nul(path).is_ok_and(crate::hal::sd::exists) {
                return None;
            }
            path.truncate(end);
            path.push(0);
            return Some(&path[..end]);
        }
        None
    }
    fn plugin_tag(&mut self, tag: &mut [u8; 35]) -> i32 {
        // SAFETY: the open slot is live and the digest writes 32 hex digits and a NUL.
        if !unsafe { xp_web_file_digest(self.app.files.at(0), tag[1..].as_mut_ptr().cast()) } {
            return -1;
        }
        tag[0] = b'"';
        tag[33..].copy_from_slice(b"\"\0");
        i32::from(self.cache_tag() == Some(&tag[..34]))
    }
}
#[cfg(crust_shipping)]
impl Request<'_, '_> {
    pub(in crate::web) fn plugin_directory(&self, name: &[u8]) -> Result<Option<Text>> {
        self.visit(|c| c.find_plugin(name).map(Text::new).transpose())
    }
    pub(in crate::web) fn plugin_tag(&self, out: &mut [u8; 35]) -> i32 {
        self.visit(|c| c.plugin_tag(out))
    }
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn find(p: *mut c_void, name: *const c_char) -> Span {
    context(p)
        .find_plugin(CStr::from_ptr(name).to_bytes())
        .map_or(EMPTY, Span::new)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn store(path: *const c_char, key: *const u8, len: usize, expires: i64) -> bool {
    let path = crate::app::abi::Text::from_bytes(CStr::from_ptr(path).to_bytes());
    crate::app::web_key::write(path, core::slice::from_raw_parts(key, len), expires) == 0
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn file_tag(p: *mut c_void, etag: *mut c_char) -> i32 {
    context(p).plugin_tag(&mut *etag.cast::<[u8; 35]>())
}
#[cfg(not(crust_shipping))]
fn plugins() -> plugins::Plugins {
    plugins::Plugins {
        transfers: &transfers::TRANSFERS,
        scan: oracle::scan,
        entry: oracle::entry,
        find,
        read: oracle::manifest,
        decode: rpc::xp_web_decode,
        store,
        page: asset(Page::Runner),
        diagnostic: xp_web_plugin_log,
        file_tag,
    }
}
impl Context<'_> {
    pub(super) fn page(&mut self, id: Page) {
        self.route_request().page(&asset(id))
    }
    pub(super) fn status(&mut self) {
        #[cfg(crust_shipping)]
        {
            let ap = self.app.ap;
            status::route(self.route_request(), ap)
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            status::xp_web_status(self.ptr(), &STATUS, self.app.ap)
        }
    }
    pub(super) fn fonts(&mut self, route: u32) {
        unsafe { fonts::xp_web_fonts(self.entry(), &fonts(), route) }
    }
    pub(super) fn font_upload(&mut self, event: u32, name: Span, bytes: &[u8]) {
        let mut state = mem::take(&mut self.app.font);
        unsafe {
            fonts::xp_web_font_upload(
                self.entry(),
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
    #[cfg(crust_shipping)]
    pub(super) fn plugins(&mut self, route: u32) {
        plugins::route(self.route_request(), &asset(Page::Runner), route);
    }
    pub(super) fn plugin_upload(&mut self, event: u32, bytes: &[u8]) {
        let mut state = mem::take(&mut self.app.plugin);
        unsafe {
            plugins::xp_web_plugin_upload(
                self.entry(),
                #[cfg(not(crust_shipping))]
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

#[cfg(crust_shipping)]
use crate::net_log::xp_web_heap;

// The same holder lives through the response, including an early JSON
// failure. Drop entries before releasing any remaining native scratch.
#[cfg(crust_shipping)]
#[repr(C, align(8))]
pub(in crate::web) struct Manifest {
    storage: core::mem::MaybeUninit<[usize; 8]>,
    live: bool,
}
#[cfg(crust_shipping)]
impl Default for Manifest {
    fn default() -> Self {
        Self {
            storage: core::mem::MaybeUninit::uninit(),
            live: false,
        }
    }
}
#[cfg(crust_shipping)]
impl Manifest {
    pub(in crate::web) fn read(&mut self, path: &Text, limit: usize) -> &[u8] {
        self.release();
        let slot = self.storage.as_mut_ptr().cast();
        // SAFETY: the HAL borrows the terminated path and constructs one
        // string even on failure. This borrow prevents reuse through the read.
        let bytes = unsafe { xp_web_manifest(slot, path.ptr(), limit).bytes() };
        self.live = true;
        bytes
    }
    pub(in crate::web) fn release(&mut self) {
        if mem::take(&mut self.live) {
            // SAFETY: read constructed exactly one string at this stable address.
            unsafe { xp_web_manifest(self.storage.as_mut_ptr().cast(), ptr::null(), 0) };
        }
    }
}
#[cfg(crust_shipping)]
impl Drop for Manifest {
    fn drop(&mut self) {
        self.release()
    }
}
