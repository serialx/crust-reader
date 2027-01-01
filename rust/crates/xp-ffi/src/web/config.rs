//! Web settings and credential policy. Wi-Fi reads and mutations stay in Rust.
#[cfg(not(crust_shipping))]
use super::Services;
#[cfg(crust_shipping)]
use super::{server::settings, settings_rows::Rows as Settings};
use super::{Output, Request, Span};
use crate::json::Value;
use crate::settings::wifi as networks;
#[cfg(not(crust_shipping))]
use core::ffi::{c_char, c_void};
use xp_core::json::reader::Kind;

/// `Config::count` when memory was refused.
pub(super) const REFUSED: usize = usize::MAX;
const EMPTY: Span = Span {
    data: core::ptr::null(),
    len: 0,
};
#[repr(C)]
pub(super) struct Setting {
    pub(super) key: Span,
    pub(super) name: Span,
    pub(super) category: Span,
    pub(super) text: Span,
    pub(super) kind: u32,
    pub(super) options: u32,
    pub(super) value: i32,
    pub(super) min: i32,
    pub(super) max: i32,
    pub(super) step: i32,
    pub(super) hidden: bool,
    pub(super) has_value: bool,
    pub(super) obfuscated: bool,
    pub(super) off_on: bool,
    pub(super) string_capacity: usize,
}
impl Setting {
    pub(super) const EMPTY: Self = Self {
        key: EMPTY,
        name: EMPTY,
        category: EMPTY,
        text: EMPTY,
        kind: 4,
        options: 0,
        value: 0,
        min: 0,
        max: 0,
        step: 0,
        hidden: false,
        has_value: false,
        obfuscated: false,
        off_on: false,
        string_capacity: 0,
    };
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Header {
    pub(super) name: Span,
    pub(super) value: Span,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Opds {
    pub(super) name: Span,
    pub(super) url: Span,
    pub(super) username: Span,
    pub(super) password: Span,
    pub(super) headers: [Header; 2],
}
impl Opds {
    const EMPTY: Self = Self {
        name: EMPTY,
        url: EMPTY,
        username: EMPTY,
        password: EMPTY,
        headers: [Header {
            name: EMPTY,
            value: EMPTY,
        }; 2],
    };
}
#[cfg(all(not(crust_shipping), feature = "sd-font-catalog"))]
#[repr(u32)]
pub(crate) enum FontChoicesStage {
    Borrow,
    Copy,
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Config {
    pub(super) files: *const Services,
    #[cfg(feature = "sd-font-catalog")]
    pub(super) count: unsafe extern "C" fn(
        *mut c_void,
        u32,
        FontChoicesStage,
        *mut crate::font_sd::catalog::ChoiceView,
    ) -> usize,
    #[cfg(not(feature = "sd-font-catalog"))]
    pub(super) count: unsafe extern "C" fn(*mut c_void, u32) -> usize,
    pub(super) setting: unsafe extern "C" fn(*mut c_void, usize, bool, *mut Setting),
    pub(super) option: unsafe extern "C" fn(*mut c_void, usize, usize) -> Span,
    pub(super) set_setting: unsafe extern "C" fn(*mut c_void, usize, i32, Span),
    pub(super) save_settings: unsafe extern "C" fn(*mut c_void),
    pub(super) opds: unsafe extern "C" fn(*mut c_void, usize, *mut Opds) -> bool,
    pub(super) put_opds: unsafe extern "C" fn(*mut c_void, i32, *const Opds) -> bool,
    pub(super) remove_opds: unsafe extern "C" fn(*mut c_void, usize),
    pub(super) page: Asset,
    pub(super) diagnostic: unsafe extern "C" fn(*mut c_void, u32, usize, Span),
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Asset {
    pub(super) request_header: unsafe extern "C" fn(*mut c_void, *const c_char) -> Span,
    pub(super) send_asset: unsafe extern "C" fn(*mut c_void, Span, *const c_char),
    pub(super) asset: Span,
    pub(super) etag: Span,
    pub(super) content_type: *const c_char,
}
#[cfg(crust_shipping)]
pub(super) struct Asset {
    pub(super) asset: &'static [u8],
    pub(super) etag: &'static [u8],
    pub(super) content_type: &'static core::ffi::CStr,
}
// Arduino String == const char* compares through the first NUL.
pub(super) fn matches_tag(request: &[u8], tag: &[u8]) -> bool {
    request.split(|&byte| byte == 0).next() == tag.split(|&byte| byte == 0).next()
}
impl Request<'_, '_> {
    pub(super) fn page(&self, page: &Asset) {
        #[cfg(crust_shipping)]
        let (mime, tag) = (page.content_type, page.etag);
        #[cfg(not(crust_shipping))]
        let (mime, tag) = unsafe {
            (
                core::ffi::CStr::from_ptr(page.content_type),
                page.etag.bytes(),
            )
        };
        if mime == c"text/html" {
            self.header(
                c"Set-Cookie",
                if self.flags() & 32 != 0 {
                    b"cpPlugins=1; Path=/; SameSite=Strict"
                } else {
                    b"cpPlugins=0; Path=/; SameSite=Strict"
                },
            );
        }
        #[cfg(crust_shipping)]
        let cached = self.cache_matches(tag);
        #[cfg(not(crust_shipping))]
        let cached = unsafe {
            let etag = (page.request_header)(self.ptr(), c"If-None-Match".as_ptr());
            matches_tag(etag.bytes(), tag)
        };
        self.release_argument();
        if !cached {
            self.header(c"Content-Encoding", b"gzip");
        }
        self.header(c"ETag", tag);
        self.header(c"Cache-Control", b"no-cache");
        if cached {
            self.response(304, c"text/html", None);
        } else {
            #[cfg(crust_shipping)]
            self.response(200, mime, Some(page.asset));
            #[cfg(not(crust_shipping))]
            // SAFETY: the page descriptor lends its asset through this callback.
            unsafe {
                (page.send_asset)(self.ptr(), page.asset, page.content_type)
            };
        }
    }
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Event {
    Page,
    Settings,
    Applied = 3, // Native event 2 was the skipped oversized setting.
    OpdsList,
    OpdsUpdated,
    OpdsAdded,
    OpdsDeleted,
    WifiList,
    WifiUpdated,
    WifiAdded,
    WifiDeleted,
}
struct ConfigRequest<'a, 's> {
    r: Request<'a, 's>,
    page: &'a Asset,
    #[cfg(not(crust_shipping))]
    c: &'a Config,
}
#[cfg(not(crust_shipping))]
struct Settings<'a>(&'a ConfigRequest<'a, 'a>);
#[cfg(not(crust_shipping))]
impl Settings<'_> {
    fn setting(&self, i: usize, read: bool, s: &mut Setting) {
        unsafe { (self.0.c.setting)(self.0.r.ptr(), i, read, s) }
    }
    fn choice(&mut self, i: usize, j: usize) -> Span {
        unsafe { (self.0.c.option)(self.0.r.ptr(), i, j) }
    }
    fn apply(&self, i: usize, value: i32, text: &[u8]) {
        unsafe { (self.0.c.set_setting)(self.0.r.ptr(), i, value, Span::new(text)) }
    }
}
impl Output<'_, '_> {
    fn boolean(&mut self, value: bool) {
        self.add(if value { b"true" } else { b"false" });
    }
    fn signed(&mut self, value: i32) {
        if value < 0 {
            self.add(b"-");
        }
        self.number(value.unsigned_abs() as usize);
    }
    fn field(&mut self, key: &[u8], value: Span) {
        self.add(key);
        self.quoted(unsafe { value.bytes() });
    }
}
impl ConfigRequest<'_, '_> {
    fn event(&self, event: Event, count: usize, text: Span) {
        #[cfg(crust_shipping)]
        {
            // SAFETY: the config field loan is live until this event returns.
            crate::net_log::config(event, count, unsafe { text.bytes() });
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.c.diagnostic)(self.r.ptr(), event as u32, count, text);
        }
    }
    fn parse(&self) -> Option<Value<'_>> {
        let body = self.r.argument(c"plain");
        if body.data.is_null() {
            self.r.send(400, b"Missing JSON body");
            return None;
        }
        let bytes = unsafe { body.bytes() };
        match Value::parse(bytes, xp_core::json::reader::MAX_DEPTH) {
            Ok(root) => Some(root),
            Err(error) => {
                let message: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
                    b"Invalid JSON: EmptyInput"
                } else if error == xp_core::json::reader::Error::Limit {
                    b"Invalid JSON: NoMemory"
                } else if error == xp_core::json::reader::Error::Depth {
                    b"Invalid JSON: TooDeep"
                } else {
                    b"Invalid JSON: InvalidInput"
                };
                self.r.send(400, message);
                None
            }
        }
    }
    #[cfg(crust_shipping)]
    fn count(&self, _route: u32) -> usize {
        crate::settings::opds::device::xp_servers_count()
    }
    #[cfg(not(crust_shipping))]
    fn count(&self, route: u32) -> usize {
        #[cfg(feature = "sd-font-catalog")]
        unsafe {
            use crate::font_sd::catalog::ChoiceView;
            let mut choices = ChoiceView::EMPTY;
            if route <= 1 {
                (self.c.count)(self.r.ptr(), route, FontChoicesStage::Borrow, &mut choices);
                choices.prepare();
            }
            (self.c.count)(self.r.ptr(), route, FontChoicesStage::Copy, &mut choices)
        }
        #[cfg(not(feature = "sd-font-catalog"))]
        unsafe {
            (self.c.count)(self.r.ptr(), route)
        }
    }
    /// The rows of the settings page. None when memory was refused: the answer is
    /// then an error, because an empty list would look like a normal result.
    fn settings_count(&self, _rows: &mut Settings, _route: u32) -> Option<usize> {
        #[cfg(crust_shipping)]
        let count = _rows.choices(&self.r);
        #[cfg(not(crust_shipping))]
        let count = self.count(_route);
        if count == REFUSED {
            self.r.send(503, b"Out of memory");
            return None;
        }
        Some(count)
    }
    fn begin_array(&self) {
        self.r.length(usize::MAX);
        self.r.response(200, c"application/json", None);
        self.r.chunk(b"[");
    }
    fn end_array(&self, event: Event, count: usize) {
        self.r.chunk(b"]");
        self.r.chunk(b"");
        self.event(event, count, EMPTY);
    }
    fn item(&self, out: &Output<'_, '_>, comma: bool) {
        if comma {
            self.r.chunk(b",");
        }
        self.r.chunk(out.bytes());
        self.r.yield_task();
        self.r.watchdog();
    }
    #[inline(never)]
    fn settings_get(&self, rows: &mut Settings) {
        let Some(count) = self.settings_count(rows, 0) else {
            return;
        };
        let Ok(keys) = self.r.arg(c"keys") else {
            self.r.send(503, b"Out of memory");
            return;
        };
        let keys = keys.as_ref().map_or(&[][..], |v| v.bytes());
        self.begin_array();
        let mut bytes = [0u8; 1024];
        let mut out = Output::streaming(&mut bytes, &self.r);
        let mut seen = false;
        for index in 0..count {
            let mut s = Setting::EMPTY;
            rows.setting(index, true, &mut s);
            if s.key.data.is_null() || s.hidden || s.kind > 3 {
                continue;
            }
            if !keys.is_empty()
                && !keys
                    .split(|&b| b == b',')
                    .any(|key| key == unsafe { s.key.bytes() })
            {
                continue;
            }
            if seen {
                out.add(b",");
            }
            out.field(b"{\"key\":", s.key);
            out.field(b",\"name\":", s.name);
            if !s.category.data.is_null() {
                out.field(b",\"category\":", s.category);
            }
            out.add(b",\"type\":");
            out.quoted(match s.kind {
                0 => b"toggle",
                1 if s.off_on => b"toggle",
                1 => b"enum",
                2 => b"value",
                _ => b"string",
            });
            if s.kind == 3 {
                if s.obfuscated {
                    out.add(b",\"value\":null,\"hasPassword\":");
                    out.boolean(s.text.len != 0);
                } else if s.has_value {
                    out.field(b",\"value\":", s.text);
                }
            } else {
                if s.has_value {
                    out.add(b",\"value\":");
                    out.signed(s.value);
                }
                if s.kind == 1 && !s.off_on {
                    out.add(b",\"options\":[");
                    for option in 0..s.options as usize {
                        if option != 0 {
                            out.add(b",");
                        }
                        let value = rows.choice(index, option);
                        out.quoted(unsafe { value.bytes() });
                    }
                    out.add(b"]");
                } else if s.kind == 2 {
                    out.add(b",\"min\":");
                    out.signed(s.min);
                    out.add(b",\"max\":");
                    out.signed(s.max);
                    out.add(b",\"step\":");
                    out.signed(s.step);
                }
            }
            out.add(b"}");
            seen = true;
            self.r.yield_task();
            self.r.watchdog();
        }
        out.flush();
        self.end_array(Event::Settings, 0);
    }
    fn settings_post(&self, rows: &mut Settings) {
        let Some(root) = self.parse() else {
            return;
        };
        let Some(count) = self.settings_count(rows, 1) else {
            return;
        };
        // Validate fixed buffers before any setter can change a setting.
        for index in 0..count {
            let mut s = Setting::EMPTY;
            rows.setting(index, false, &mut s);
            if s.hidden || s.key.data.is_null() || s.string_capacity == 0 {
                continue;
            }
            let field = root.member(unsafe { s.key.bytes() });
            if field.kind != Kind::String {
                continue;
            }
            let Ok(value) = field.string_or_empty() else {
                self.r.send(503, b"Out of memory");
                return;
            };
            if value.len() >= s.string_capacity || value.contains(&0) {
                let mut buf = [0; 256];
                let mut msg = Output::new(&mut buf);
                msg.add(unsafe { s.name.bytes() });
                msg.add(b": at most ");
                msg.number(s.string_capacity - 1);
                msg.add(b" bytes, no NUL");
                self.r.send(400, msg.bytes());
                return;
            }
        }
        let mut applied = 0;
        for index in 0..count {
            let mut s = Setting::EMPTY;
            rows.setting(index, false, &mut s);
            if s.key.data.is_null() || s.hidden || s.kind > 3 {
                continue;
            }
            let value = root.member(unsafe { s.key.bytes() });
            if value.bytes.is_empty() {
                continue;
            }
            let number = value.coerced_i32();
            let number = match s.kind {
                0 => i32::from(number != 0),
                1 if number < 0 || number as u32 >= s.options => continue,
                2 if number < s.min || number > s.max => continue,
                _ => number,
            };
            {
                let text = if s.kind == 3 {
                    let Ok(text) = value.converted_text() else {
                        self.r.send(503, b"Out of memory");
                        return;
                    };
                    text
                } else {
                    super::alloc::borrow::Cow::Borrowed(&[][..])
                };
                rows.apply(index, number, &text);
            }
            applied += 1;
        }
        #[cfg(crust_shipping)]
        crate::settings::save::save();
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.c.save_settings)(self.r.ptr());
        }
        self.event(Event::Applied, applied, EMPTY);
        let mut bytes = [0u8; 64];
        let mut out = Output::new(&mut bytes);
        out.add(b"Applied ");
        out.number(applied);
        out.add(b" setting(s)");
        self.r.send(200, out.bytes());
    }
    #[inline(never)]
    fn opds(&self, i: usize, out: &mut Opds) -> bool {
        #[cfg(crust_shipping)]
        {
            settings::opds(i, out)
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.c.opds)(self.r.ptr(), i, out)
        }
    }
    fn put(&self, i: i32, value: &Opds) -> bool {
        #[cfg(crust_shipping)]
        {
            settings::put(i, value)
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.c.put_opds)(self.r.ptr(), i, value)
        }
    }
    fn credentials_get(&self, wifi: bool) {
        let mut emitted = false;
        let summaries = if wifi {
            let Ok(rows) = networks::summaries() else {
                self.r.send(503, b"Out of memory");
                return;
            };
            rows
        } else {
            super::alloc::vec::Vec::new()
        };
        let count = if wifi { summaries.len() } else { self.count(2) };
        self.begin_array();
        for index in 0..count {
            let mut bytes = [0u8; 512];
            let capacity = if wifi { 320 } else { 512 };
            let mut out = Output::new(&mut bytes);
            out.add(b"{\"index\":");
            out.number(index);
            if wifi {
                let value = &summaries[index];
                out.field(b",\"ssid\":", Span::new(&value.ssid));
                out.add(b",\"hasPassword\":");
                out.boolean(value.has_password);
                out.add(b",\"isLastConnected\":");
                out.boolean(value.last_connected);
            } else {
                let mut value = Opds::EMPTY;
                if !self.opds(index, &mut value) {
                    continue;
                }
                out.field(b",\"name\":", value.name);
                out.field(b",\"url\":", value.url);
                out.field(b",\"username\":", value.username);
                out.add(b",\"hasPassword\":");
                out.boolean(value.password.len != 0);
                out.add(b",\"headers\":[");
                for (i, h) in value.headers.iter().enumerate() {
                    if i != 0 {
                        out.add(b",");
                    }
                    out.field(b"{\"name\":", h.name);
                    out.add(b",\"hasValue\":");
                    out.boolean(h.value.len != 0);
                    out.add(b"}");
                }
                out.add(b"]");
            }
            out.add(b"}");
            if out.len < capacity {
                self.item(&out, if wifi { index != 0 } else { emitted });
                emitted = true;
            }
        }
        self.end_array(
            if wifi {
                Event::WifiList
            } else {
                Event::OpdsList
            },
            count,
        );
    }
    fn opds_post(&self) {
        let Some(root) = self.parse() else {
            return;
        };
        let mut value = Opds::EMPTY;
        let fields = [b"name".as_slice(), b"url", b"username", b"password"];
        let [Ok(name), Ok(url), Ok(username), Ok(password)] =
            fields.map(|key| root.member(key).string_or_empty())
        else {
            self.r.send(503, b"Out of memory");
            return;
        };
        value.name = Span::new(&name);
        value.url = Span::new(&url);
        value.username = Span::new(&username);
        value.password = Span::new(&password);
        let index = root
            .member(b"index")
            .integer()
            .and_then(|n| i32::try_from(n).ok());
        let mut old = Opds::EMPTY;
        if let Some(index) = index {
            if index < 0 || index as usize >= self.count(3) {
                self.r.send(400, b"Invalid server index");
                return;
            }
            self.opds(index as usize, &mut old);
            if root.member(b"password").kind != Kind::String {
                value.password = old.password;
            }
        }
        let headers = root.member(b"headers");
        let mut owned = core::array::from_fn::<_, 2, _>(|_| {
            [
                super::alloc::borrow::Cow::Borrowed(&[][..]),
                super::alloc::borrow::Cow::Borrowed(&[][..]),
            ]
        });
        if headers.kind == Kind::Array {
            let mut items = headers.elements();
            for (i, h) in value.headers.iter_mut().enumerate() {
                if let Some(item) = items.next() {
                    let val = item.member(b"value");
                    let (Ok(name), Ok(text)) = (
                        item.member(b"name").string_or_empty(),
                        val.string_or_empty(),
                    ) else {
                        self.r.send(503, b"Out of memory");
                        return;
                    };
                    owned[i] = [name, text];
                    h.name = Span::new(&owned[i][0]);
                    h.value = if index.is_some() && h.name.len == 0 {
                        EMPTY
                    } else if index.is_some() && val.kind != Kind::String {
                        old.headers[i].value
                    } else {
                        Span::new(&owned[i][1])
                    };
                }
            }
        } else if index.is_some() {
            value.headers = old.headers;
        }
        if !self.put(index.unwrap_or(-1), &value) {
            self.r.send(400, b"Cannot add server (limit reached)");
            return;
        }
        self.event(
            if index.is_some() {
                Event::OpdsUpdated
            } else {
                Event::OpdsAdded
            },
            index.unwrap_or(0) as usize,
            value.name,
        );
        self.r.send(200, b"OK");
    }
    fn wifi_post(&self) {
        let Some(root) = self.parse() else {
            return;
        };
        let password = root.member(b"password");
        let (Ok(ssid), Ok(pass_text)) = (
            root.member(b"ssid").string_or_empty(),
            password.string_or_empty(),
        ) else {
            self.r.send(503, b"Out of memory");
            return;
        };
        if ssid.is_empty() {
            self.r.send(400, b"SSID is required");
            return;
        }
        if let Some(index) = root
            .member(b"index")
            .integer()
            .and_then(|n| i32::try_from(n).ok())
        {
            let Some(old) = networks::at(index as usize, password.kind != Kind::String) else {
                self.r.send(400, b"Invalid network index");
                return;
            };
            let pass = if password.kind == Kind::String {
                pass_text.as_ref()
            } else {
                &old.password
            };
            if (old.ssid != ssid.as_ref() && !networks::remove(&old.ssid))
                || !networks::add(&ssid, pass)
            {
                self.r.send(400, b"Failed to update Wi-Fi network");
                return;
            }
            self.event(Event::WifiUpdated, index as usize, Span::new(&ssid));
        } else {
            if !networks::add(&ssid, &pass_text) {
                self.r.send(400, b"Cannot add network (limit reached)");
                return;
            }
            self.event(Event::WifiAdded, 0, Span::new(&ssid));
        }
        self.r.send(200, b"OK");
    }
    fn delete(&self, wifi: bool) {
        let Some(root) = self.parse() else {
            return;
        };
        let Some(index) = root
            .member(b"index")
            .integer()
            .and_then(|n| i32::try_from(n).ok())
        else {
            self.r.send(400, b"Missing index");
            return;
        };
        if wifi {
            let Some(old) = networks::at(index as usize, false) else {
                self.r.send(400, b"Invalid network index");
                return;
            };
            if !networks::remove(&old.ssid) {
                self.r.send(400, b"Failed to delete Wi-Fi network");
                return;
            }
            self.event(Event::WifiDeleted, index as usize, Span::new(&old.ssid));
        } else {
            if index < 0 || index as usize >= self.count(4) {
                self.r.send(400, b"Invalid server index");
                return;
            }
            #[cfg(crust_shipping)]
            settings::remove(index as usize);
            #[cfg(not(crust_shipping))]
            unsafe {
                (self.c.remove_opds)(self.r.ptr(), index as usize);
            }
            self.event(Event::OpdsDeleted, index as usize, EMPTY);
        }
        self.r.send(200, b"OK");
    }
    fn page(&self) {
        self.r.page(self.page);
        self.event(Event::Page, 0, EMPTY);
    }
}
#[cfg(crust_shipping)]
pub(super) fn route<'a>(
    r: Request<'a, '_>,
    page: &'a Asset,
    rows: Option<&mut Settings>,
    route: u32,
) {
    serve(&ConfigRequest { r, page }, rows, route)
}
#[cfg(not(crust_shipping))]
/// # Safety
/// The context, descriptors, and callback loans must remain valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_config(
    ctx: super::Entry<'_, '_>,
    config: *const Config,
    route: u32,
) {
    let Some(c) = (unsafe { config.as_ref() }) else {
        return;
    };
    #[cfg(not(crust_shipping))]
    let Some(services) = (unsafe { c.files.as_ref() }) else {
        return;
    };
    let request = ConfigRequest {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services,
        },
        c,
        page: &c.page,
    };
    serve(&request, Some(&mut Settings(&request)), route);
}
fn serve(request: &ConfigRequest<'_, '_>, rows: Option<&mut Settings>, route: u32) {
    match route {
        0 => {
            if let Some(rows) = rows {
                request.settings_get(rows)
            }
        }
        1 => {
            if let Some(rows) = rows {
                request.settings_post(rows)
            }
        }
        2 => request.credentials_get(false),
        3 => request.opds_post(),
        4 => request.delete(false),
        5 => request.credentials_get(true),
        6 => request.wifi_post(),
        7 => request.delete(true),
        8 => request.page(),
        _ => {}
    }
}
