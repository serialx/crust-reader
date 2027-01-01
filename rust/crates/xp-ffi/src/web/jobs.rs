//! Fixed browser-executed job queue. Storage is acquired on the first valid submission.
#[cfg(crust_shipping)]
use super::alloc::boxed::Box;
#[cfg(not(crust_shipping))]
use super::Services;
use super::{c_bytes, component, Output, Request, Span};
#[cfg(not(crust_shipping))]
use core::ffi::{c_char, c_void};
use core::ffi::{c_ulong, CStr};

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Empty,
    Pending,
    Running,
    Done,
    Error,
}
impl State {
    fn finished(self) -> bool {
        matches!(self, Self::Done | Self::Error)
    }
    fn name(self) -> &'static [u8] {
        match self {
            Self::Empty => b"empty",
            Self::Pending => b"pending",
            Self::Running => b"running",
            Self::Done => b"done",
            Self::Error => b"error",
        }
    }
}
#[repr(C)]
struct Job {
    id: u32,
    claim: u32,
    updated_at: u32,
    state: State,
    plugin: [u8; 24],
    action: [u8; 24],
    args: [u8; 192],
    result: [u8; 192],
}
#[repr(C)]
pub struct Queue {
    jobs: [Job; 6],
    next_id: u32,
    next_claim: u32,
}
const _: () = assert!(core::mem::size_of::<Queue>() == 2696);
const _: () = assert!(core::mem::align_of::<Queue>() == 4);

#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct JobServices {
    pub(super) files: *const Services,
    pub(super) time: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(super) send: unsafe extern "C" fn(*mut c_void, u16, *const c_char),
    pub(super) diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, u32, Span, Span)>,
}
#[repr(u32)]
pub(crate) enum Event {
    Queued,
    Expired,
    Stale,
    Done,
    Failed,
}
struct JobRequest<'a, 's> {
    r: Request<'a, 's>,
    #[cfg(not(crust_shipping))]
    s: &'a JobServices,
}
fn copy_text(out: &mut [u8], bytes: &[u8]) {
    for (to, from) in out.iter_mut().zip(bytes) {
        *to = *from;
    }
}
// strtoul base 10 semantics, including the platform's unsigned-long width.
fn status_id(mut bytes: &[u8]) -> u32 {
    while bytes
        .first()
        .is_some_and(|b| matches!(*b, b' ' | b'\t'..=b'\r'))
    {
        bytes = &bytes[1..];
    }
    let negative = bytes.first() == Some(&b'-');
    if negative || bytes.first() == Some(&b'+') {
        bytes = &bytes[1..];
    }
    let mut value: c_ulong = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            break;
        }
        let Some(n) = value
            .checked_mul(10)
            .and_then(|n| n.checked_add((b - b'0') as c_ulong))
        else {
            return u32::MAX;
        };
        value = n;
    }
    if negative {
        value.wrapping_neg() as u32
    } else {
        value as u32
    }
}
impl JobRequest<'_, '_> {
    fn send(&self, code: u16, text: &CStr) {
        #[cfg(crust_shipping)]
        self.r
            .response(code, c"application/json", Some(text.to_bytes()));
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.send)(self.r.ptr(), code, text.as_ptr())
        }
    }
    // All three fixed-size writers append a NUL and bound their output.
    fn send_buffer(&self, bytes: &[u8]) {
        if let Ok(text) = CStr::from_bytes_until_nul(bytes) {
            self.send(200, text)
        }
    }
    fn event(&self, event: Event, job: &Job) {
        #[cfg(crust_shipping)]
        {
            crate::net_log::job(event, job.id, c_bytes(&job.plugin), c_bytes(&job.action));
        }
        #[cfg(not(crust_shipping))]
        if let Some(diagnostic) = self.s.diagnostic {
            unsafe {
                diagnostic(
                    self.r.ptr(),
                    event as u32,
                    job.id,
                    Span::new(c_bytes(&job.plugin)),
                    Span::new(c_bytes(&job.action)),
                )
            }
        }
    }
    fn time(&self) -> u32 {
        #[cfg(crust_shipping)]
        {
            super::server::ticks()
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.time)(self.r.ptr())
        }
    }
    fn arg(&self, key: &CStr) -> Span {
        self.r.argument(key)
    }
    fn document(&self) -> Option<crate::json::Value<'_>> {
        // The server argument remains borrowed until another argument is requested.
        let body = self.arg(c"plain");
        if body.data.is_null() {
            self.send(400, c"{\"error\":\"missing body\"}");
            return None;
        }
        let root =
            crate::json::Value::parse(unsafe { body.bytes() }, xp_core::json::reader::MAX_DEPTH)
                .ok();
        if root.is_none() {
            self.send(400, c"{\"error\":\"bad json\"}");
        }
        root
    }

    fn submit<'q>(&self, allocate: impl FnOnce() -> Option<&'q mut Queue>) {
        let Some(root) = self.document() else {
            return;
        };
        let (mut plugin, mut action) = ([0; 24], [0; 24]);
        let decode = |key: &[u8], out: &mut [u8]| {
            let value = root.member(key);
            let mut at = 0;
            let mut ended = false;
            value
                .text(|p| {
                    if ended {
                        return Ok(());
                    }
                    if p == [0] {
                        ended = true;
                        return Ok(());
                    }
                    if at + p.len() >= out.len() {
                        return Err(xp_core::json::reader::Error::Sink);
                    }
                    out[at..at + p.len()].copy_from_slice(p);
                    at += p.len();
                    Ok(())
                })
                .is_ok()
        };
        let fields_fit = decode(b"plugin", &mut plugin) && decode(b"action", &mut action);
        let (plugin, action) = (c_bytes(&plugin), c_bytes(&action));
        let mut args = [0; 192];
        let args_len = root.member(b"args").bounded_json(&mut args[..191]);
        if !fields_fit
            || !component(plugin)
            || action.is_empty()
            || !action
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(b))
            || plugin.len() >= 24
            || action.len() >= 24
            || args_len.is_none()
        {
            self.send(400, c"{\"error\":\"bad plugin/action/args\"}");
            return;
        }
        let Some(q) = allocate() else {
            self.send(503, c"{\"error\":\"out of memory\"}");
            return;
        };
        let mut best: Option<(usize, u32)> = None;
        for (i, job) in q.jobs.iter().enumerate() {
            if job.state == State::Empty {
                best = Some((i, job.updated_at));
                break;
            }
            if job.state.finished() && best.is_none_or(|(_, updated)| job.updated_at < updated) {
                best = Some((i, job.updated_at));
            }
        }
        let Some(job) = best.and_then(|(i, _)| q.jobs.get_mut(i)) else {
            self.send(503, c"{\"error\":\"job queue full\"}");
            return;
        };
        // Zero is valid for every field, including State::Empty; no large stack temporary.
        unsafe { core::ptr::write_bytes(job, 0, 1) };
        job.id = q.next_id;
        q.next_id = q.next_id.wrapping_add(1);
        job.state = State::Pending;
        job.updated_at = self.time();
        copy_text(&mut job.plugin, plugin);
        copy_text(&mut job.action, action);
        job.args = args;
        self.event(Event::Queued, job);
        let mut bytes = [0; 48];
        let mut out = Output::new(&mut bytes);
        out.add(b"{\"id\":");
        out.number(job.id as usize);
        out.add(b"}\0");
        self.send_buffer(&bytes)
    }
    fn claim(&self, q: Option<&mut Queue>) {
        let plugin = self.arg(c"plugin");
        let plugin = c_bytes(unsafe { plugin.bytes() });
        let now = self.time();
        let Some(q) = q else {
            self.send(200, c"{\"id\":0}");
            return;
        };
        for job in &mut q.jobs {
            if job.state == State::Running && now.wrapping_sub(job.updated_at) > 600_000 {
                job.state = State::Pending;
                job.updated_at = now;
                self.event(Event::Expired, job);
            }
            if job.state != State::Pending || plugin != c_bytes(&job.plugin) {
                continue;
            }
            job.state = State::Running;
            job.claim = q.next_claim;
            q.next_claim = q.next_claim.wrapping_add(1);
            job.updated_at = now;
            self.describe(job, true);
            return;
        }
        self.send(200, c"{\"id\":0}");
    }
    fn complete(&self, q: Option<&mut Queue>) {
        let Some(root) = self.document() else {
            return;
        };
        let int = |key: &[u8]| {
            root.member(key)
                .integer()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0) as u32
        };
        let id = int(b"id");
        let claim = int(b"claim");
        for job in q.into_iter().flat_map(|queue| &mut queue.jobs) {
            if job.id != id {
                continue;
            }
            if job.state.finished() {
                self.send(200, c"{\"ok\":true}");
                return;
            }
            if job.state != State::Running {
                break;
            }
            if job.claim != claim {
                self.event(Event::Stale, job);
                self.send(409, c"{\"error\":\"stale claim\"}");
                return;
            }
            job.state = if root.member(b"ok").kind == xp_core::json::reader::Kind::Bool(true) {
                State::Done
            } else {
                State::Error
            };
            job.updated_at = self.time();
            job.result.fill(0);
            if root
                .member(b"result")
                .bounded_json(&mut job.result[..191])
                .is_none()
            {
                copy_text(&mut job.result, b"{\"error\":\"result too large\"}\0");
            }
            self.event(
                if job.state == State::Done {
                    Event::Done
                } else {
                    Event::Failed
                },
                job,
            );
            self.send(200, c"{\"ok\":true}");
            return;
        }
        self.send(404, c"{\"error\":\"no such running job\"}");
    }
    fn status(&self, q: Option<&Queue>) {
        let id = status_id(unsafe { self.arg(c"id").bytes() });
        for job in q.into_iter().flat_map(|queue| &queue.jobs) {
            if job.id == id && job.state != State::Empty {
                self.describe(job, false);
                return;
            }
        }
        let mut bytes = [0; 64];
        let mut out = Output::new(&mut bytes);
        out.add(b"{\"id\":");
        out.number(id as usize);
        out.add(b",\"state\":\"unknown\",\"result\":null}\0");
        self.send_buffer(&bytes)
    }
    #[inline(never)]
    fn describe(&self, job: &Job, claim: bool) {
        // Maximum claim: two 10-digit IDs, 23-byte action, 191-byte JSON, punctuation + NUL = 271 bytes.
        let mut bytes = [0; 272];
        let mut out = Output::new(&mut bytes);
        out.add(b"{\"id\":");
        out.number(job.id as usize);
        let value = if claim {
            out.add(b",\"claim\":");
            out.number(job.claim as usize);
            out.add(b",\"action\":\"");
            out.add(c_bytes(&job.action));
            out.add(b"\",\"args\":");
            if job.args[0] == 0 {
                b"{}"
            } else {
                c_bytes(&job.args)
            }
        } else {
            out.add(b",\"state\":\"");
            out.add(job.state.name());
            out.add(b"\",\"result\":");
            if job.result[0] == 0 {
                b"null"
            } else {
                c_bytes(&job.result)
            }
        };
        out.add(value);
        out.add(b"}\0");
        self.send_buffer(&bytes)
    }
}
#[cfg(not(crust_shipping))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_job_init(q: *mut Queue) {
    if q.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(q, 0, 1);
        (*q).next_id = 1;
        (*q).next_claim = 1;
    }
}
#[cfg(not(crust_shipping))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_job_route(
    ctx: super::Entry<'_, '_>,
    services: *const JobServices,
    queue: *mut Queue,
    allocate: unsafe extern "C" fn(*mut c_void) -> *mut Queue,
    route: u32,
) {
    let Some(s) = (unsafe { services.as_ref() }) else {
        return;
    };
    #[cfg(not(crust_shipping))]
    let Some(files) = (unsafe { s.files.as_ref() }) else {
        return;
    };
    let r = JobRequest {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services: files,
        },
        s,
    };
    dispatch(r, route, || {
        // SAFETY: the host lends its queue exclusively for this dispatch. Only
        // submit invokes the allocator, after the entire document is validated.
        let ptr = if route == 0 {
            unsafe { allocate(ctx) }
        } else {
            queue
        };
        // SAFETY: a missing queue is null, otherwise the caller owns a live Queue.
        unsafe { ptr.as_mut() }
    })
}
#[cfg(crust_shipping)]
pub(super) fn route(request: Request<'_, '_>, slot: &mut Option<Box<Queue>>, route: u32) {
    dispatch(JobRequest { r: request }, route, || {
        if route == 0 && slot.is_none() {
            let empty = Box::<Queue>::try_new_zeroed().ok()?;
            // SAFETY: zero is State::Empty and valid for every integer and byte array.
            let mut queue = unsafe { empty.assume_init() };
            queue.next_id = 1;
            queue.next_claim = 1;
            *slot = Some(queue);
        }
        slot.as_deref_mut()
    })
}
fn dispatch<'q>(r: JobRequest<'_, '_>, route: u32, queue: impl FnOnce() -> Option<&'q mut Queue>) {
    if r.r.flags() & 32 == 0 {
        r.r.send(403, b"plugin system disabled");
        return;
    }
    match route {
        0 => r.submit(queue),
        1 => r.claim(queue()),
        2 => r.complete(queue()),
        3 => r.status(queue().as_deref()),
        _ => {}
    }
}
