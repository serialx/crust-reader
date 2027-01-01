use super::*;

unsafe extern "C" fn cancel(p: *mut c_void) -> bool {
    let app = &mut context(p).app;
    let Some(latch) = app.cancel_latch.as_mut() else {
        return false;
    };
    let mut input = xp_ui::model::Input::default();
    let home = crate::app::web_services::sample_back(&mut input);
    app.cancelled = xp_ui::network::web::cancel(latch, input, home);
    app.cancelled
}

fn value(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.len().saturating_sub(1)]
}
unsafe extern "C" fn get(p: *mut c_void, index: u32) -> Span {
    let v = &context(p).app.text[index as usize];
    if v.is_empty() {
        Span::new(&b"\0"[..0])
    } else {
        Span::new(value(v))
    }
}
unsafe extern "C" fn set(p: *mut c_void, index: u32, span: Span) {
    let c = context(p);
    let v = &mut c.app.text[index as usize];
    v.clear();
    if span.len == 0 {
        return;
    }
    if v.try_reserve_exact(span.len + 1).is_err() {
        if c.usage != Use::Ws {
            c.app.http_oom = true;
        }
        return;
    }
    v.extend_from_slice(span.bytes());
    v.push(0);
}
unsafe extern "C" fn joined(p: *mut c_void, websocket: bool) -> Span {
    let c = context(p);
    let (parent, name) = if websocket {
        (Field::WsPath, Field::WsName)
    } else {
        (Field::UploadPath, Field::UploadName)
    };
    let dir = value(&c.app.text[parent as usize]);
    let name = value(&c.app.text[name as usize]);
    c.scratch.clear();
    if c.scratch
        .try_reserve_exact(dir.len() + name.len() + 2)
        .is_err()
    {
        return EMPTY;
    }
    c.scratch.extend_from_slice(dir);
    if !dir.ends_with(b"/") {
        c.scratch.push(b'/')
    }
    c.scratch.extend_from_slice(name);
    c.scratch.push(0);
    Span::new(value(&c.scratch))
}
unsafe extern "C" fn send_ws(p: *mut c_void, client: u8, bytes: Span) -> bool {
    let c = context(p);
    if c.app.client != client || c.failed {
        return true;
    }
    let message = if c.ws_oom {
        b"ERROR:Out of memory".as_slice()
    } else {
        bytes.bytes()
    };
    c.failed = ws::text(&mut c.channel, message).is_err();
    c.failed
}
unsafe extern "C" fn memory_ws(p: *mut c_void, client: u8) -> bool {
    let mut message = [0u8; 160];
    let text = CStr::from_ptr(xp_web_memory_error()).to_bytes();
    let n = text.len().min(message.len() - 6);
    message[..6].copy_from_slice(b"ERROR:");
    message[6..6 + n].copy_from_slice(&text[..n]);
    send_ws(p, client, Span::new(&message[..6 + n]))
}
pub(super) const TRANSFERS: Transfers = Transfers {
    #[cfg(not(crust_shipping))]
    files: &FILES,
    get,
    set,
    joined_path: joined,
    time,
    cancel,
    #[cfg(not(crust_shipping))]
    diagnostic: xp_web_transfer_log,
    ws_send: send_ws,
    ws_memory_error: memory_ws,
};

impl Context<'_> {
    pub(super) fn upload(&mut self, event: u32, name: Span, bytes: &[u8]) {
        if event == 4 && self.app.failed_part && self.app.upload.success {
            self.send(400, b"text/plain", b"An earlier file in this upload failed");
        } else {
            let mut state = mem::take(&mut self.app.upload);
            unsafe {
                xp_web_upload(
                    self.entry(),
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
