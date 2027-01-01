// SAFETY(unsafe_code): The historical web server lends its service table and fetch sink for one synchronous request.
use super::*;

#[repr(C)]
pub struct Sink {
    write: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    rewind: unsafe extern "C" fn(*mut c_void) -> bool,
    poll: unsafe extern "C" fn(*mut c_void) -> bool,
    configure: unsafe extern "C" fn(*mut c_void, *mut c_void, bool),
}
#[repr(C)]
pub struct Fetch {
    pub(in crate::web) request: *const Rpc,
    pub(in crate::web) prepare: unsafe extern "C" fn(*mut c_void, u32, Span),
    pub(in crate::web) request_header: unsafe extern "C" fn(*mut c_void, Header),
    pub(in crate::web) path: unsafe extern "C" fn(*mut c_void, u32) -> Span,
    pub(in crate::web) directory: unsafe extern "C" fn(*mut c_void, Span),
    pub(in crate::web) suspend: unsafe extern "C" fn(*mut c_void, bool),
    pub(in crate::web) run: unsafe extern "C" fn(
        *mut c_void,
        usize,
        *const c_char,
        Span,
        *mut c_void,
        *const Sink,
    ) -> Result,
    pub(in crate::web) configure:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char, u32, bool),
    pub(in crate::web) time: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(in crate::web) diagnostic:
        Option<unsafe extern "C" fn(*mut c_void, u32, usize, u32, *const c_char, bool)>,
}

impl Fetch {
    pub(super) fn request_header(&self) -> unsafe extern "C" fn(*mut c_void, Header) {
        self.request_header
    }
    pub(super) unsafe fn prepare(&self, p: *mut c_void, field: u32, bytes: Span) {
        (self.prepare)(p, field, bytes)
    }
    pub(super) unsafe fn path(&self, p: *mut c_void, field: u32) -> Span {
        (self.path)(p, field)
    }
    pub(super) unsafe fn directory(&self, p: *mut c_void, name: Span) {
        (self.directory)(p, name)
    }
    pub(super) unsafe fn suspend(&self, p: *mut c_void, begin: bool) {
        (self.suspend)(p, begin)
    }
    pub(super) unsafe fn time(&self, p: *mut c_void) -> u32 {
        (self.time)(p)
    }
    pub(super) unsafe fn run(
        &self,
        p: *mut c_void,
        offset: usize,
        method: &CStr,
        body: &[u8],
        sink: *mut c_void,
    ) -> Result {
        (self.run)(p, offset, method.as_ptr(), Span::new(body), sink, &SINK)
    }
}

unsafe extern "C" fn configure(ctx: *mut c_void, http: *mut c_void, same_origin: bool) {
    let t = unsafe { &*ctx.cast::<Transfer<'_, '_>>() };
    unsafe { (t.s.configure)(t.ctx, http, c"CrossPoint".as_ptr(), 60000, same_origin) };
}
static SINK: Sink = Sink {
    write,
    rewind,
    poll,
    configure,
};

/// # Safety
/// The descriptor/context live through this synchronous call. Only the supplied
/// sink callbacks may reenter Rust during run; their state is exclusively loaned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_fetch(ctx: *mut c_void, services: *const Fetch) {
    let Some(s) = (unsafe { services.as_ref() }) else {
        return;
    };
    let Some(rpc) = (unsafe { s.request.as_ref() }) else {
        return;
    };
    fetch(ctx, rpc, s);
}
