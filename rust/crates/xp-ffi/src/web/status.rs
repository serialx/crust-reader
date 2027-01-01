//! Status fields and device identity policy; the transport borrows the complete response.
use super::{json_output::Object, Span};
#[cfg(not(crust_shipping))]
use core::ffi::c_void;
use core::ffi::CStr;
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Text {
    Version,
    Family,
    Capabilities,
    Plugin,
    Ip,
    Device,
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Number {
    Api,
    Rssi,
    Heap,
    Time,
    EmbeddedFonts,
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Services {
    pub(super) read: unsafe extern "C" fn(*mut c_void, Text, bool) -> Span,
    pub(super) number: unsafe extern "C" fn(*mut c_void, Number) -> i32,
    pub(super) hash: unsafe extern "C" fn(*mut c_void, Span, *mut u8) -> bool,
    pub(super) serial: unsafe extern "C" fn(*mut c_void, *mut u8) -> bool,
    pub(super) send: unsafe extern "C" fn(*mut c_void, u16, Span),
}
#[cfg(crust_shipping)]
struct Status<'a, 's> {
    r: super::Request<'a, 's>,
    ap: bool,
    object: Object,
}
#[cfg(not(crust_shipping))]
type Status<'a, 's> = HostStatus<'a>;
#[cfg(not(crust_shipping))]
struct HostStatus<'a> {
    ctx: *mut c_void,
    s: &'a Services,
    ap: bool,
    object: Object,
}
impl Status<'_, '_> {
    fn read(&self, field: Text) -> Span {
        #[cfg(crust_shipping)]
        {
            self.r.status_read(field, self.ap)
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.read)(self.ctx, field, self.ap)
        }
    }
    fn number(&self, field: Number) -> i32 {
        #[cfg(crust_shipping)]
        {
            super::server::device::status_number(field)
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.number)(self.ctx, field)
        }
    }
    fn text(&mut self, key: &CStr, value: Span) -> Result<(), ()> {
        self.object.text(key.to_bytes(), unsafe { value.bytes() })
    }
    fn literal(&mut self, key: &CStr, value: &CStr) -> Result<(), ()> {
        self.text(key, Span::new(value.to_bytes()))
    }
    fn integer(&mut self, key: &CStr, value: i64) -> Result<(), ()> {
        self.object.integer(key.to_bytes(), value)
    }
    #[inline(never)]
    fn identity(&mut self) -> Result<(), ()> {
        let plugin = unsafe { self.read(Text::Plugin).bytes() };
        if plugin.is_empty() || plugin.len() > 64 {
            return Ok(());
        }
        let mut normalized = [0u8; 64];
        let Some(out) = normalized.get_mut(..plugin.len()) else {
            return Ok(());
        };
        out.copy_from_slice(plugin);
        // Arduino String::toLowerCase stops at the first NUL, while hashing uses length.
        for byte in out.iter_mut().take_while(|b| **b != 0) {
            *byte = byte.to_ascii_lowercase();
        }
        let mut hash = [0u8; 32];
        #[cfg(crust_shipping)]
        let hashed = super::server::device::status_hash(out, &mut hash);
        #[cfg(not(crust_shipping))]
        let hashed = unsafe { (self.s.hash)(self.ctx, Span::new(out), hash.as_mut_ptr()) };
        if !hashed {
            return Ok(());
        }
        let mut hex = [0u8; 64];
        for (pair, byte) in hex.as_chunks_mut::<2>().0.iter_mut().zip(hash) {
            for (out, n) in pair.iter_mut().zip([byte >> 4, byte & 15]) {
                *out = if n < 10 { b'0' + n } else { b'a' + n - 10 };
            }
        }
        self.text(c"deviceId", Span::new(&hex))
    }
    #[inline(never)]
    fn serial(&mut self) -> Result<(), ()> {
        let mut bytes = [0u8; 32];
        #[cfg(crust_shipping)]
        let read = self.r.status_serial(&mut bytes);
        #[cfg(not(crust_shipping))]
        let read = unsafe { (self.s.serial)(self.ctx, bytes.as_mut_ptr()) };
        let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let serial = bytes.get(..len).unwrap_or(&[]);
        if read && !serial.is_empty() && serial.iter().all(|b| (32..=126).contains(b)) {
            self.text(c"serial", Span::new(serial))
        } else {
            self.literal(c"serial", c"Not found")
        }
    }
    fn build(&mut self) -> Result<(), ()> {
        self.text(c"version", self.read(Text::Version))?;
        self.text(c"firmwareFamily", self.read(Text::Family))?;
        self.integer(c"pluginApi", self.number(Number::Api) as i64)?;
        self.text(c"pluginCapabilities", self.read(Text::Capabilities))?;
        self.text(c"ip", self.read(Text::Ip))?;
        self.literal(c"mode", if self.ap { c"AP" } else { c"STA" })?;
        self.integer(
            c"rssi",
            if self.ap {
                0
            } else {
                self.number(Number::Rssi) as i64
            },
        )?;
        self.integer(c"freeHeap", self.number(Number::Heap) as u32 as i64)?;
        self.integer(c"uptime", (self.number(Number::Time) as u32 / 1000) as i64)?;
        self.object
            .boolean(b"embeddedFonts", self.number(Number::EmbeddedFonts) != 0)?;
        self.identity()?;
        self.text(c"device", self.read(Text::Device))?;
        self.serial()
    }
}
#[cfg(crust_shipping)]
pub(super) fn route(r: super::Request<'_, '_>, ap: bool) {
    serve(Status {
        r,
        ap,
        object: Object::default(),
    })
}
#[cfg(not(crust_shipping))]
/// # Safety
/// Services and context remain live for this synchronous call. Read spans remain
/// valid until the next scratch-backed read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_status(ctx: *mut c_void, services: *const Services, ap: bool) {
    let Some(s) = (unsafe { services.as_ref() }) else {
        return;
    };
    serve(Status {
        ctx,
        s,
        ap,
        object: Object::default(),
    });
}
fn serve(mut status: Status<'_, '_>) {
    let (code, bytes) = match status.build().and_then(|_| status.object.finish()) {
        Ok(bytes) => (200, bytes),
        Err(()) => (503, br#"{"error":"out of memory"}"#.as_slice()),
    };
    #[cfg(crust_shipping)]
    status.r.response(code, c"application/json", Some(bytes));
    #[cfg(not(crust_shipping))]
    unsafe {
        (status.s.send)(status.ctx, code, Span::new(bytes))
    };
}
