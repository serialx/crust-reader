use super::*;
use crate::web_jobs::dav::{self as policy, Op};
use wire::Dav;

#[derive(Default)]
pub(super) struct Put {
    state: policy::State,
    path: Vec<u8>,
    temp: Vec<u8>,
    oom: bool,
}

fn path(input: &[u8], destination: bool) -> Result<Vec<u8>> {
    if destination && input.is_empty() {
        return Ok(Vec::new());
    }
    let offset = if destination {
        unsafe { policy::xp_dav_destination_offset(input.as_ptr(), input.len()) }
    } else {
        0
    };
    let decoded = wire::decode(&input[offset..]).map_err(|_| ())?;
    let value = c_bytes(&decoded);
    let mut path = Vec::new();
    path.try_reserve_exact(value.len() + 2).map_err(|_| ())?;
    path.resize(value.len() + 2, 0);
    let n = unsafe { policy::xp_dav_normalize(value.as_ptr(), value.len(), path.as_mut_ptr()) };
    path.truncate(n + 1);
    Ok(path)
}

impl Put {
    fn begin(&mut self, uri: &[u8]) -> Result<()> {
        *self = Self::default();
        self.path = path(uri, false)?;
        self.temp
            .try_reserve_exact(self.path.len() + 7)
            .map_err(|_| ())?;
        self.temp.extend_from_slice(c_bytes(&self.path));
        self.temp.extend_from_slice(b".davtmp\0");
        Ok(())
    }
}

impl Context<'_> {
    fn dav_services(&mut self, path: &mut [u8], dest: &mut [u8]) -> policy::Services {
        let req = self.request().unwrap();
        let (depth, overwrite) = (&req.headers[2], &req.headers[4]);
        let flags = unsafe {
            policy::xp_dav_headers(
                depth.as_ptr(),
                depth.len(),
                overwrite.as_ptr(),
                overwrite.len(),
            )
        };
        let body = req.length > 0;
        policy::Services {
            ctx: self.ptr(),
            operation,
            response,
            content,
            header,
            diagnostic: None,
            path: path.as_mut_ptr(),
            path_len: path.len().saturating_sub(1),
            destination: dest.as_mut_ptr(),
            destination_len: dest.len().saturating_sub(1),
            temp: if self.app.dav.temp.is_empty() {
                ptr::null()
            } else {
                self.app.dav.temp.as_ptr()
            },
            depth: flags & 1,
            overwrite: flags & 2 != 0,
            body,
        }
    }
    pub(super) fn dav_raw(&mut self, event: u32, total: usize, data: &[u8]) {
        if event == 0 {
            let Channel::Part(req) = self.channel else {
                return;
            };
            if self.app.dav.begin(&req.path).is_err() {
                self.app.dav.oom = true
            }
        }
        if self.app.dav.oom {
            return;
        }
        let mut path = mem::take(&mut self.app.dav.path);
        let mut state = mem::take(&mut self.app.dav.state);
        let api = self.dav_services(&mut path, &mut []);
        unsafe { policy::xp_dav_raw(&api, &mut state, event, data.as_ptr(), data.len(), total) };
        if event != 3 {
            self.app.dav.path = path;
            self.app.dav.state = state;
        } else {
            self.app.dav = Put::default();
        }
    }
    pub(super) fn dav(&mut self, method: Dav) -> Result<()> {
        let mut path = if method == Dav::Put {
            if self.app.dav.oom {
                self.app.dav = Put::default();
                return Err(());
            }
            mem::take(&mut self.app.dav.path)
        } else {
            path(&self.request().unwrap().path, false)?
        };
        let mut dest = if matches!(method, Dav::Copy | Dav::Move) {
            self.destination()?
        } else {
            Vec::new()
        };
        let api = self.dav_services(&mut path, &mut dest);
        let state = mem::take(&mut self.app.dav.state);
        unsafe { policy::xp_dav_handle(&api, &state, method as u32) };
        self.app.dav = Put::default();
        Ok(())
    }
    fn destination(&self) -> Result<Vec<u8>> {
        path(&self.request().unwrap().headers[3], true)
    }
}

unsafe extern "C" fn operation(
    p: *mut c_void,
    op: Op,
    a: usize,
    b: usize,
    bytes: *const u8,
) -> usize {
    let c = context(p);
    let path = bytes.cast();
    let slot = match a {
        1 => 2,
        2 => Use::Dav as usize,
        _ => 0,
    };
    let io = match op {
        Op::Exists => Io::Exists,
        Op::Open => Io::Open,
        Op::Close => {
            if c.file(Io::IsOpen, slot, path, ptr::null_mut(), 0) == 0 {
                return 1;
            }
            Io::Close
        }
        Op::Directory => Io::IsDir,
        Op::Size => Io::Size,
        Op::Next => Io::Next,
        Op::Name => Io::Name,
        Op::Read => Io::Read,
        Op::Write => Io::Write,
        Op::Available => Io::Available,
        Op::Remove => Io::Remove,
        Op::Rmdir => Io::Rmdir,
        Op::Mkdir => Io::Mkdir,
        Op::Replace => {
            return c.file(
                Io::Replace,
                0,
                c.app.dav.temp.as_ptr().cast(),
                bytes.cast_mut(),
                0,
            )
        }
        Op::Changed => return storage::book(c, if a != 0 { 3 } else { 2 }, path, path) as usize,
        Op::OpenWrite => return storage::create_dav(c.app.files.at(slot), path) as usize,
        Op::RemoveBook => return storage::book(c, 1, path, ptr::null()) as usize,
        Op::ClearCache => return storage::book(c, 0, path, ptr::null()) as usize,
        Op::Stream => {
            return match &mut c.channel {
                Channel::Http { client, .. } => client.copy_file(CStr::from_ptr(path)) as usize,
                _ => 0,
            }
        }
        Op::Watchdog => {
            xp_web_watchdog();
            return 0;
        }
        Op::Yield => {
            xp_web_yield();
            return 0;
        }
        Op::Length => {
            c.reply.length(a);
            return 0;
        }
        Op::IsOpen => Io::IsOpen,
    };
    c.file(io, slot, path, bytes.cast_mut(), b)
}
unsafe extern "C" fn response(p: *mut c_void, status: u32, mime: *const u8, body: *const u8) {
    context(p).send(
        status as u16,
        CStr::from_ptr(mime.cast()).to_bytes(),
        CStr::from_ptr(body.cast()).to_bytes(),
    )
}
unsafe extern "C" fn header(p: *mut c_void, key: *const u8, value: *const u8) {
    context(p).reply.header(
        CStr::from_ptr(key.cast()).to_bytes(),
        CStr::from_ptr(value.cast()).to_bytes(),
    )
}
unsafe extern "C" fn content(p: *mut c_void, op: u32, data: *const u8, len: usize) {
    let c = context(p);
    if c.failed {
        return;
    }
    let span = Span { data, len };
    match op {
        0 => c.scratch.clear(),
        1 => {
            if c.scratch.try_reserve(len).is_err() {
                c.failed = true
            } else {
                c.scratch.extend_from_slice(span.bytes())
            }
        }
        2 => c.failed = c.reply.content(&mut c.channel, &c.scratch).is_err(),
        3 => c.failed = c.content(span).is_err(),
        _ => {}
    }
}
