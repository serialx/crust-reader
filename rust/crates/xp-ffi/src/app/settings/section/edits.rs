use super::*;

pub(super) struct Store<'a>(pub &'a Editor);

unsafe fn copy(dst: *mut c_char, value: &[u8]) {
    let n = value.len().min(127);
    ptr::copy_nonoverlapping(value.as_ptr(), dst.cast(), n);
    *dst.add(n) = 0;
}

impl Edits for Store<'_> {
    fn reset_home_input(&mut self) {
        self.0.app.input.borrow_mut().reset();
    }
    fn reset_ui(&mut self) {
        self.0.model.with(|m| m.reset_ui())
    }
    fn select(&mut self, i: i32, n: u16) {
        self.0.model.with(|m| m.select(i, n))
    }
    fn set(&mut self, i: u16, _: Field, value: u8) {
        unsafe { (*self.0.bank.get()).set(i, value) }
    }
    fn sleep(&self) -> (u8, bool) {
        const QUICK_RESUME: u8 = 6;
        let r = record();
        (
            r.get(at::quickResumeSleepScreen),
            r.get(at::sleepScreen) == QUICK_RESUME,
        )
    }
    fn timeout(&mut self, v: u8) {
        record().set(at::quickResumeSleepScreen, v);
    }
    fn interval(&mut self, v: u8) {
        record().set(at::sleepTimeoutMinutes, v);
    }
    fn plugins(&mut self, enabled: bool) {
        record().set(at::pluginsEnabled, enabled.into());
        if enabled {
            record().set(at::pluginHubPromptHidden, 0);
        }
    }
    fn subscriptions(&mut self) {
        crate::plugin::scan::refresh(record().get(at::pluginsEnabled) != 0)
    }
    fn dictionary(&mut self, name: &[u8]) {
        unsafe { copy(text(at::dictionaryName), name) }
    }
    fn save(&mut self) {
        crate::settings::save::save();
    }
    #[inline(never)]
    fn rebuild(&mut self) -> u16 {
        let owner = self.0;
        let _guard = owner.app.render_lock();
        owner.forget();
        unsafe {
            catalog::xp_sd_catalog_dirty(
                owner.app.resources.font_owner.get().cast(),
                1,
                cfg!(feature = "vector-fonts"),
            );
            let visit = Visit::new(owner.section as u8, owner.group).unwrap();
            let bank = &mut *owner.bank.get();
            if !bank.rebuild(&visit, &owner.host()) {
                bank.clear();
            }
            bank.count()
        }
    }
    fn change_theme(&mut self) {
        unsafe {
            super::super::xp_settings_shell_theme_reload(true);
        }
    }
    #[inline(never)]
    fn apply_font(&mut self, family: &[u8]) -> FontResult {
        unsafe {
            let saved = text(at::uiFontFamilyName);
            {
                let _guard = self.0.app.render_lock();
                let previous = physical::active_font(&_guard).to_bytes();
                if family == previous && CStr::from_ptr(saved).to_bytes() == family {
                    return FontResult::Unchanged;
                }
                let mut backup = [0; 128];
                copy(backup.as_mut_ptr(), previous);
                let name = if family.is_empty() {
                    c"".as_ptr()
                } else {
                    family.as_ptr().cast()
                };
                if !self.0.bind_font(name) {
                    if backup[0] != 0 {
                        self.0.bind_font(backup.as_ptr());
                    }
                    self.0.message(0, STR_UI_FONT_LOAD_FAILED, &[STR_OK_BUTTON]);
                    #[cfg(not(feature = "band-only"))]
                    self.0.redraw.store(true, Ordering::Release);
                    return FontResult::Failed;
                }
            }
            if CStr::from_ptr(saved).to_bytes() == family {
                return FontResult::Reloaded;
            }
            copy(saved, family);
            FontResult::Changed
        }
    }
    fn network_returned(&mut self) {
        unsafe {
            if !physical::disconnect() {
                return;
            }
            (self.0.app.runtime.delay_ms)(30);
            let _guard = self.0.app.render_lock();
            if physical::xp_settings_prepare_restart() {
                let r = self.0.app.resources;
                r.popup_draw(r.translate(STR_LOADING_POPUP));
                physical::xp_settings_restart();
            }
        }
    }
}

impl Editor {
    #[inline(never)]
    pub(super) unsafe fn rebuild_library(&self) {
        let _guard = self.app.render_lock();
        let r = self.app.resources;
        r.popup_draw(r.translate(STR_LIBRARY_REBUILDING));
        let result = super::super::actions::xp_ui_settings_menu_edit(
            xp_ui::settings::actions::REBUILD_LIBRARY,
            0,
            record().get(at::libraryUseMetadata),
            ptr::null(),
        );
        if result.kind != COMMIT {
            self.app.epub.log_line(
                1,
                abi::Text::from_bytes(b"SET"),
                abi::Text::from_bytes(b"library index build failed"),
            );
        }
        r.popup_draw(r.translate(result.value as u16));
        (self.app.runtime.delay_ms)(1000);
    }

    unsafe fn bind_font(&self, name: *const c_char) -> bool {
        bind_ui(self.app, &self.facts.fonts, name)
    }

    #[inline(never)]
    pub(super) unsafe fn font_picker(&self) {
        let saved = CStr::from_ptr(text(at::uiFontFamilyName));
        let fonts = catalog::catalog(self.app.resources.font_owner.get().cast()).families();
        let mut labels = Vec::new();
        if labels.try_reserve_exact(fonts.len() + 1).is_err() {
            self.failed_push();
            return;
        }
        labels.push(self.host().translate(STR_DEFAULT_VALUE).as_ptr());
        let mut selected = 0;
        for f in fonts {
            let supported = if f.vector {
                cfg!(feature = "vector-fonts")
            } else {
                [8, 10, 12]
                    .iter()
                    .all(|&size| f.files().iter().any(|file| file.size == size))
            };
            if !supported {
                continue;
            }
            if f.name() == saved {
                selected = labels.len() as i32;
            }
            labels.push(f.name().as_ptr());
        }
        self.show(STR_UI_FONT, 0, labels.len(), selected, |i| labels[i]);
    }

    pub(super) unsafe fn message(&self, title: u16, message: u16, options: &[u16]) {
        self.show(title, message, options.len(), 0, |i| {
            self.host().translate(options[i]).as_ptr()
        });
    }
    pub(super) unsafe fn show<F: Fn(usize) -> *const c_char>(
        &self,
        title: u16,
        message: u16,
        count: usize,
        current: i32,
        labels: F,
    ) {
        // popup_show copies labels synchronously. Only the stable editor
        // pointer survives that call, until dismissal or the choice callback.
        unsafe extern "C" fn label<F: Fn(usize) -> *const c_char>(
            p: *mut c_void,
            i: u32,
            sink: abi::TextSink,
            ctx: *mut c_void,
        ) -> u8 {
            let s = (&*p.cast::<F>())(i as usize);
            sink(
                ctx,
                abi::Text::from_terminated(CStr::from_ptr(s).to_bytes_with_nul()),
            )
        }
        unsafe extern "C" fn choose(p: *mut c_void, i: i32) {
            (*p.cast::<Editor>()).choose(i);
        }
        let label_text = |id| {
            if id == 0 {
                abi::Text::from_bytes(b"")
            } else {
                self.app.resources.translate(id)
            }
        };
        (self.app.epub.popup_show)(
            self.popup,
            label_text(title),
            label_text(message),
            count as u32,
            current,
            label::<F>,
            ptr::from_ref(&labels).cast_mut().cast(),
            choose,
            ptr::from_ref(self).cast_mut().cast(),
        );
        self.app.request(false);
    }
    #[inline(never)]
    unsafe fn choose(&self, i: i32) {
        if let Some(menu) = self.menu {
            return self.choose_menu(menu, i);
        }
        if self.calibration.replace(false) {
            if i == 1 {
                let _guard = self.app.render_lock();
                physical::xp_settings_clear();
                let r = self.app.resources;
                let [title, _, measuring] = physical::facts().calibration;
                r.popup_draw(r.translate(measuring));
                let done = if physical::xp_settings_calibrate() {
                    STR_DONE
                } else {
                    STR_ERROR_GENERAL_FAILURE
                };
                self.message(title, done, &[STR_OK_BUTTON]);
                #[cfg(not(feature = "band-only"))]
                self.redraw.store(true, Ordering::Release);
            }
            return;
        }
        // SAFETY: the popup supplied this index and holds its text. A replacement
        // error popup is allowed only after the font binder releases the name.
        let name = physical::option(self, i as u32);
        (*self.visit.get()).confirm(Some(i as usize), Some(name.to_bytes()), &mut Store(self));
    }
}

extern "C" {
    fn xp_settings_font_bound(name: *const c_char, ok: bool, vector: bool);
}

fn font_bound(name: &CStr, ok: bool, vector: bool) {
    // SAFETY: uiFontBound copies the name before returning.
    unsafe { xp_settings_font_bound(name.as_ptr(), ok, vector) }
}

pub(super) unsafe fn bind_ui(app: &App, fonts: &[i32; 3], name: *const c_char) -> bool {
    let owner = app.resources.font_owner.get().cast();
    let ok = catalog::xp_sd_bind_ui(owner, name, fonts);
    let vector = cfg!(feature = "vector-fonts")
        && ok
        && catalog::catalog(owner)
            .find(CStr::from_ptr(name))
            .is_some_and(|f| f.vector);
    font_bound(CStr::from_ptr(name), ok, vector);
    ok
}
