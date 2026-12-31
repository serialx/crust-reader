//! Fixed browser-executed job queue. Storage is acquired on the first valid submission.
#[cfg(not(crust_shipping))]
use super::Span;
use super::{c_bytes, component, Output, Request, Services};
use core::ffi::{c_char, c_ulong, c_void, CStr};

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

#[repr(C)]
pub struct JobServices {
    pub(super) files: *const Services,
    pub(super) time: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(super) send: unsafe extern "C" fn(*mut c_void, u16, *const c_char),
    #[cfg(not(crust_shipping))]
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
// Only xp_web_job_route pairs the live context and callbacks. Handlers
// cannot request another argument and invalidate a borrow from that call.
struct JobRequest<'a> {
    ctx: *mut c_void,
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
impl JobRequest<'_> {
    fn send(&self, code: u16, text: &CStr) {
        // SAFETY: the live service copies the terminated text synchronously.
        unsafe { (self.s.send)(self.ctx, code, text.as_ptr()) }
    }
    fn reply(&self, bytes: &mut [u8]) {
        if let Some(last) = bytes.last_mut() {
            *last = 0;
            // SAFETY: this request's service consumes the nonempty, now
            // NUL-terminated buffer before the caller can reuse it.
            unsafe { (self.s.send)(self.ctx, 200, bytes.as_ptr().cast()) }
        }
    }
    fn event(&self, event: Event, job: &Job) {
        #[cfg(crust_shipping)]
        {
            crate::net_log::job(event, job.id, c_bytes(&job.plugin), c_bytes(&job.action));
        }
        #[cfg(not(crust_shipping))]
        if let Some(diagnostic) = self.s.diagnostic {
            // SAFETY: diagnostics copy both job fields before returning.
            unsafe {
                diagnostic(
                    self.ctx,
                    event as u32,
                    job.id,
                    Span::new(c_bytes(&job.plugin)),
                    Span::new(c_bytes(&job.action)),
                )
            }
        }
    }
    fn time(&self) -> u32 {
        // SAFETY: the route holds the live context for this clock call.
        unsafe { (self.s.time)(self.ctx) }
    }
    fn document<'a>(&self, body: Option<&'a [u8]>) -> Option<crate::json::Value<'a>> {
        let Some(body) = body else {
            self.send(400, c"{\"error\":\"missing body\"}");
            return None;
        };
        let root = crate::json::Value::parse(body, xp_core::json::reader::MAX_DEPTH).ok();
        if root.is_none() {
            self.send(400, c"{\"error\":\"bad json\"}");
        }
        root
    }

    // Keep the submission buffers off the claim, completion and status stacks.
    #[inline(never)]
    fn submit<'a>(&self, body: Option<&[u8]>, allocate: impl FnOnce() -> Option<&'a mut Queue>) {
        let Some(root) = self.document(body) else {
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
        // SAFETY: this slot is exclusive and zero is valid for all its fields,
        // including State::Empty. Initialize in place to avoid a large stack copy.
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
        self.reply(&mut bytes);
    }
    fn claim(&self, q: Option<&mut Queue>, plugin: &[u8]) {
        let plugin = c_bytes(plugin);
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
    fn complete(&self, q: Option<&mut Queue>, body: Option<&[u8]>) {
        let Some(root) = self.document(body) else {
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
    fn status(&self, q: Option<&Queue>, id: &[u8]) {
        let id = status_id(id);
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
        self.reply(&mut bytes);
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
        self.reply(&mut bytes);
    }
}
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
/// # Safety
/// Match the live request to its services and allocator. Lend the queue
/// exclusively to this route. The argument remains readable until the next
/// lookup or return, separate from the queue and response storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_job_route(
    ctx: *mut c_void,
    services: *const JobServices,
    queue: *mut Queue,
    allocate: unsafe extern "C" fn(*mut c_void) -> *mut Queue,
    route: u32,
) {
    let Some(s) = (unsafe { services.as_ref() }) else {
        return;
    };
    let Some(files) = (unsafe { s.files.as_ref() }) else {
        return;
    };
    let request = Request {
        ctx,
        services: files,
    };
    if request.flags() & 32 == 0 {
        request.send(403, b"plugin system disabled");
        return;
    }
    let r = JobRequest { ctx, s };
    let key = match route {
        0 | 2 => c"plain",
        1 => c"plugin",
        3 => c"id",
        _ => return,
    };
    // SAFETY: the active request owns the argument until another lookup.
    let raw = unsafe { (files.argument)(ctx, key.as_ptr()) };
    let arg = if raw.data.is_null() {
        None
    } else {
        // SAFETY: this is the only lookup. Each handler consumes the bytes
        // before returning and the queue has separate storage.
        Some(unsafe { raw.bytes() })
    };
    match route {
        0 => r.submit(arg, || {
            // SAFETY: the allocator belongs to this live request. Only a
            // validated submission asks for the queue, at most once.
            let allocated = unsafe { allocate(ctx) };
            // SAFETY: the owner lends the initialized queue exclusively to
            // this route. No other queue reference exists on this branch.
            unsafe { allocated.as_mut() }
        }),
        1 => r.claim(unsafe { queue.as_mut() }, arg.unwrap_or_default()),
        2 => r.complete(unsafe { queue.as_mut() }, arg),
        _ => r.status(unsafe { queue.as_ref() }, arg.unwrap_or_default()),
    }
}
