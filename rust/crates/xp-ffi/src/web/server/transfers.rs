use super::*;

fn value(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.len().saturating_sub(1)]
}
impl Context<'_> {
    fn cancel(&mut self) -> bool {
        let app = &mut self.app;
        let Some(latch) = app.cancel_latch.as_mut() else {
            return false;
        };
        let mut input = xp_ui::model::Input::default();
        // SAFETY: the loop task supplies one live input frame for this sample.
        let home = unsafe { crate::app::web_services::sample_back(&mut input) };
        app.cancelled = xp_ui::network::web::cancel(latch, input, home);
        app.cancelled
    }

    fn field(&self, index: usize) -> Span {
        let v = &self.app.text[index];
        if v.is_empty() {
            Span::new(&b"\0"[..0])
        } else {
            Span::new(value(v))
        }
    }
    fn set_field(&mut self, index: usize, bytes: &[u8]) {
        let v = &mut self.app.text[index];
        v.clear();
        if bytes.is_empty() {
            return;
        }
        if v.try_reserve_exact(bytes.len() + 1).is_err() {
            if self.usage != Use::Ws {
                self.app.http_oom = true;
            }
            return;
        }
        v.extend_from_slice(bytes);
        v.push(0);
    }
    fn joined(&mut self, websocket: bool) -> Span {
        let (parent, name) = if websocket {
            (Field::WsPath, Field::WsName)
        } else {
            (Field::UploadPath, Field::UploadName)
        };
        let dir = value(&self.app.text[parent as usize]);
        let name = value(&self.app.text[name as usize]);
        self.scratch.clear();
        if self
            .scratch
            .try_reserve_exact(dir.len() + name.len() + 2)
            .is_err()
        {
            return EMPTY;
        }
        self.scratch.extend_from_slice(dir);
        if !dir.ends_with(b"/") {
            self.scratch.push(b'/')
        }
        self.scratch.extend_from_slice(name);
        self.scratch.push(0);
        Span::new(value(&self.scratch))
    }
    fn send_ws(&mut self, client: u8, bytes: &[u8]) -> bool {
        if self.app.client != client || self.failed {
            return true;
        }
        let message = if self.ws_oom {
            b"ERROR:Out of memory".as_slice()
        } else {
            bytes
        };
        self.failed = ws::text(&mut self.channel, message).is_err();
        self.failed
    }
}
#[cfg(crust_shipping)]
impl Transfer<'_, '_> {
    pub(in crate::web) fn field(&self, field: Field) -> Span {
        self.r.visit(|c| c.field(field as usize))
    }
    pub(in crate::web) fn set(&self, field: Field, value: &[u8]) {
        self.r.visit(|c| c.set_field(field as usize, value))
    }
    pub(in crate::web) fn joined(&self, ws: bool) -> Span {
        self.r.visit(|c| c.joined(ws))
    }
    pub(in crate::web) fn time(&self) -> u32 {
        // SAFETY: the loop task reads the monotonic clock synchronously.
        unsafe { xp_web_ticks() }
    }
    pub(in crate::web) fn cancel(&self) -> bool {
        self.r.visit(|c| c.cancel())
    }
    pub(in crate::web) fn send_ws(&self, client: u8, bytes: &[u8]) -> bool {
        self.r.visit(|c| c.send_ws(client, bytes))
    }
    pub(in crate::web) fn memory_ws(&self, client: u8) -> bool {
        let mut message = [0u8; 160];
        let text = self.r.memory_error();
        let n = text.len().min(message.len() - 6);
        message[..6].copy_from_slice(b"ERROR:");
        message[6..6 + n].copy_from_slice(&text[..n]);
        self.send_ws(client, &message[..6 + n])
    }
}
#[cfg(not(crust_shipping))]
pub(super) use oracle::TRANSFERS;
#[cfg(not(crust_shipping))]
mod oracle {
    use super::*;
    unsafe extern "C" fn cancel(p: *mut c_void) -> bool {
        context(p).cancel()
    }
    unsafe extern "C" fn get(p: *mut c_void, i: u32) -> Span {
        context(p).field(i as usize)
    }
    unsafe extern "C" fn set(p: *mut c_void, i: u32, v: Span) {
        context(p).set_field(i as usize, v.bytes())
    }
    unsafe extern "C" fn joined(p: *mut c_void, ws: bool) -> Span {
        context(p).joined(ws)
    }
    unsafe extern "C" fn send_ws(p: *mut c_void, client: u8, v: Span) -> bool {
        context(p).send_ws(client, v.bytes())
    }
    unsafe extern "C" fn memory_ws(p: *mut c_void, client: u8) -> bool {
        let mut message = [0u8; 160];
        let text = CStr::from_ptr(xp_web_memory_error()).to_bytes();
        let n = text.len().min(message.len() - 6);
        message[..6].copy_from_slice(b"ERROR:");
        message[6..6 + n].copy_from_slice(&text[..n]);
        send_ws(p, client, Span::new(&message[..6 + n]))
    }
    pub(in crate::web::server) const TRANSFERS: Transfers = Transfers {
        files: &FILES,
        get,
        set,
        joined_path: joined,
        time,
        cancel,
        diagnostic: xp_web_transfer_log,
        ws_send: send_ws,
        ws_memory_error: memory_ws,
    };
}
impl Context<'_> {
    pub(super) fn upload(&mut self, event: u32, name: Span, bytes: &[u8]) {
        if event == 4 && self.app.failed_part && self.app.upload.success {
            self.send(400, b"text/plain", b"An earlier file in this upload failed");
        } else {
            let mut state = mem::take(&mut self.app.upload);
            unsafe {
                xp_web_upload(
                    self.entry(),
                    #[cfg(not(crust_shipping))]
                    &TRANSFERS,
                    &mut state,
                    event,
                    name,
                    bytes.as_ptr(),
                    bytes.len(),
                )
            };
            self.app.failed_part |= event == 3 || (event == 2 && !state.success);
            self.app.upload = state;
        }
        if !self.app.files.opened(Use::Upload) {
            self.app.text[Field::UploadStage as usize] = Vec::new()
        }
        if event == 4 {
            self.app.upload.success = false;
            self.app.text[Field::UploadError as usize].clear();
        }
    }
    pub(super) fn websocket(&mut self, event: u32, bytes: &[u8]) -> wire::Result<()> {
        let mut state = mem::take(&mut self.app.ws);
        let client = self.app.client;
        unsafe {
            xp_web_ws(
                self.entry(),
                #[cfg(not(crust_shipping))]
                &TRANSFERS,
                &mut state,
                client,
                event,
                bytes.as_ptr(),
                bytes.len(),
            )
        };
        self.app.ws = state;
        if self.failed {
            Err(wire::Error::Stalled)
        } else {
            Ok(())
        }
    }
}

impl wire::Handler for Handlers {
    fn ending(&mut self, connected: bool) {
        self.connected = connected
    }
    fn cancelled(&self) -> bool {
        self.cancelled
    }
    fn data(
        &mut self,
        req: &wire::Request,
        part: Option<&wire::Part<'_>>,
        stage: wire::Stage,
        total: usize,
        bytes: &[u8],
    ) {
        let event = stage as u32;
        let name = part.map_or(EMPTY, |p| Span::new(p.filename));
        let channel = Channel::Part(req);
        match req.route {
            Route::Dav(wire::Dav::Put) => {
                Context::new(self, channel, Use::General).dav_raw(event, total, bytes)
            }
            Route::Application(A::UploadPost) => {
                Context::new(self, channel, Use::Upload).upload(event, name, bytes)
            }
            Route::Application(A::FontUpload) => {
                Context::new(self, channel, Use::Font).font_upload(event, name, bytes)
            }
            Route::Application(A::PluginFs) => {
                Context::new(self, channel, Use::Plugin).plugin_upload(event, bytes)
            }
            _ => {}
        }
    }
}
impl ws::Events for Handlers {
    fn digest(&self, key: &[u8], guid: &[u8]) -> [u8; 20] {
        let mut hash = [0; 20];
        unsafe { xp_web_sha1(Span::new(key), Span::new(guid), hash.as_mut_ptr()) };
        hash
    }
    fn event(&mut self, e: ws::Event, bytes: &[u8], out: &mut impl Write) -> wire::Result<()> {
        let action = match e {
            ws::Event::Disconnect => 0,
            ws::Event::Connect => 1,
            ws::Event::Text => 2,
            ws::Event::Binary => 3,
            _ => return Ok(()),
        };
        Context::new(self, Channel::Ws(out), Use::Ws).websocket(action, bytes)
    }
}
