#![forbid(unsafe_code)]
//! Synchronous jobs. The model is locked only for the decision and mutation.
//! The loop retains the owner across paint waits and progress notifications.
use super::*;

impl Screen {
    pub(super) fn event(&self, event: Event, a: u32, b: u32) -> u8 {
        self.model.with(|m| m.state.service(event, a, b))
    }
    pub(super) fn begin(&self, event: Event, a: u32, b: u32) -> Option<Firmware> {
        let (action, job) = self.model.with(|m| {
            let job = m.state.firmware(event, a, b);
            (m.state.service(event, a, b), job)
        });
        self.action(action, 0);
        job
    }
    pub(super) fn start(&self) {
        match self.kind {
            Kind::Sd => self.picker(),
            Kind::Cache => self.request(false),
            Kind::Fonts | Kind::Ota => {
                if self.kind == Kind::Fonts {
                    self.request(false)
                }
                self.station();
                self.wifi();
            }
        }
    }
    pub(super) fn leave(&self) {
        if self.kind == Kind::Fonts {
            self.restore_fonts()
        }
        if matches!(self.kind, Kind::Fonts | Kind::Ota) && self.disconnect() {
            self.delay(30);
            self.silent_restart();
        }
    }
    pub(super) fn joined(&self, success: bool) {
        if self.kind == Kind::Fonts && success {
            self.load_fonts();
            return;
        }
        if self.begin(Event::WifiResult, success.into(), 0) != Some(Firmware::Check) {
            return;
        }
        self.wait();
        let result = self.check();
        let newer = result == 0 && self.newer();
        self.event(Event::OtaChecked, result, newer.into());
        if newer {
            self.request(false)
        }
    }
    pub(super) fn progress(&self, done: u32, total: u32) {
        self.event(Event::Progress, done, total);
        self.request(true);
    }
    #[inline(never)]
    pub(super) fn install(&self) {
        if self.begin(Event::InstallBegin, 0, 0) != Some(Firmware::Install) {
            return;
        }
        let (done, total) = self.sizes();
        self.event(Event::Progress, done, total);
        self.wait();
        let result = self.install_job();
        if result != 0 {
            self.error(if result == 7 {
                Some(STR_FIRMWARE_WRONG_DEVICE)
            } else {
                None
            });
            self.event(Event::Installed, result, 0);
            self.request(false);
            return;
        }
        self.event(Event::Installed, 0, 0);
        self.wait();
        self.delay(3000);
        self.event(Event::Shutdown, 0, 0);
    }
    #[inline(never)]
    pub(super) fn picked(&self, path: Option<Text>) {
        let Some(path) = path else {
            self.begin(Event::Picked, 1, 0);
            return;
        };
        self.path.set(Some(path));
        if self.begin(Event::Picked, 0, 1) != Some(Firmware::Validate) {
            return;
        }
        self.wait();
        let path = self.path.take().unwrap();
        let result = self.validate(&path);
        match result {
            Err(error) => {
                self.error(Some(error));
                self.event(Event::Validated, 0, 0);
                self.request(false);
            }
            Ok(size) => {
                self.size.set(size);
                self.event(Event::Validated, 1, 0);
                let name = path
                    .bytes()
                    .rsplit(|&c| c == b'/')
                    .next()
                    .unwrap_or_default();
                self.confirm(STR_FIRMWARE_UPDATE_PROMPT, name);
            }
        }
        self.path.set(Some(path));
    }
    #[inline(never)]
    pub(super) fn confirmed(&self, cancelled: bool) {
        if self.begin(Event::Confirmed, cancelled.into(), 0) != Some(Firmware::Write) {
            return;
        }
        self.event(Event::Progress, 0, self.size.get());
        self.wait();
        let path = self.path.take().unwrap();
        let result = self.write_job(&path);
        self.path.set(Some(path));
        if result != 0 {
            self.error(Some(if matches!(result, 8 | 9) {
                STR_FIRMWARE_WRONG_DEVICE
            } else {
                STR_FIRMWARE_WRITE_FAILED
            }));
            self.event(Event::Installed, 1, 0);
            self.request(false);
            return;
        }
        self.event(Event::Installed, 0, 0);
        self.wait();
        self.delay(1500);
        self.restart();
    }
    pub(super) fn action(&self, action: u8, value: i32) {
        match action {
            x if x == Action::Finish as u8 => self.finish(),
            x if x == Action::Picker as u8 => self.picker(),
            x if x == Action::Restart as u8 => self.restart(),
            x if x == Action::Install as u8 => self.install(),
            x if x == Action::Clear as u8 => {
                self.event(Event::CacheBegin, 0, 0);
                self.wait();
                let ok = self.clear_cache();
                self.event(Event::CacheResult, ok.into(), 0);
                self.request(false)
            }
            x if x == Action::FontManifestRetry as u8 => {
                self.load_fonts();
                self.request(false)
            }
            x if x == Action::EnterGroup as u8 || x == Action::FontActivate as u8 => {
                self.activate(value)
            }
            x if x == Action::FontRetry as u8 => self.retry(value),
            _ => {}
        }
    }
    #[inline(never)]
    pub(super) fn dispatch(&self, mut input: Input, rows: i32, families: i32) {
        let (cancel, retry, consume) = self.model.with(|m| {
            let a = m.gate.input(&input);
            (m.gate.failed(), a.retry, a.consume)
        });
        if retry {
            self.request(false)
        }
        if cancel {
            input = Input {
                pressed: input.pressed & BACK,
                released: input.released & BACK,
                now_ms: input.now_ms,
                ..Input::default()
            };
        } else if consume {
            return;
        }
        if !self.model.with(|m| m.update(input, rows, families, cancel)) {
            return;
        }
        if !cancel && self.model.with(|m| m.gate.failed()) {
            self.request(false);
            return;
        }
        let (effect, haptic) = self.model.with(|m| core::mem::take(&mut m.pending));
        if effect.repaint == 2 {
            self.request(effect.immediate != 0)
        }
        self.action(effect.action, effect.value);
        if haptic {
            self.haptic()
        }
        if effect.repaint == 1 {
            self.request(effect.immediate != 0)
        }
    }
}
