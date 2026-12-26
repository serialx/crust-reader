//! The loop owns each manifest and lends its rows to the canvas. Mutate
//! status only with the resource lock. Never wait for paint with it held.
use super::super::catalog::shell::{font_heap, transfer::font_get, transfer_home};
use super::*;
use crate::font_sd::catalog;
use manifest::{Catalog, Family};
use xp_ui::app::Services;
extern "C" {
    fn xp_update_url() -> *const c_char;
    fn xp_update_clear_rows(c: Raw);
    fn xp_update_rows(c: Raw);
    fn xp_update_visible(c: Raw, i: usize) -> i32;
    fn xp_update_status(c: Raw, index: i32, installed: bool);
    fn xp_update_active(name: *const c_char) -> bool;
    fn xp_update_delete(name: *const c_char, changed: *mut bool) -> bool;
    fn xp_update_directory(root: *const c_char, name: *const c_char) -> bool;
    fn xp_update_filename(
        root: *const c_char,
        family: *const c_char,
        file: *const c_char,
        out: *mut c_char,
    );
    fn xp_update_matches(path: *const c_char, size: u32) -> bool;
    fn xp_update_crc(path: *const c_char, crc: *mut u32) -> bool;
    fn xp_update_magic(path: *const c_char) -> bool;
    fn xp_web_font_released();
}
unsafe fn delete_files(name: &CStr) -> bool {
    let mut changed = false;
    let result = xp_update_delete(name.as_ptr(), &mut changed);
    if changed {
        crate::settings::save::save();
    }
    result
}
unsafe fn root(name: &CStr) -> *const c_char {
    let find = |p, w| {
        xp_core::font::registry::root(
            p,
            c"/.fonts".as_ptr(),
            c"/fonts".as_ptr(),
            catalog::xp_native_sd_path_exists,
            w,
        )
    };
    let r = find(name.as_ptr(), false);
    if r.is_null() {
        find(ptr::null(), true)
    } else {
        r
    }
}
impl Screen {
    fn release_caches(&self) {
        let _guard = self.app.render_lock();
        unsafe {
            crate::font_runtime::release(self.app.resources.font_owner.get().cast(), 1);
        }
    }
    unsafe fn refresh(&self) {
        catalog::xp_sd_catalog_dirty(
            self.app.resources.font_owner.get().cast(),
            2,
            cfg!(feature = "vector-fonts"),
        );
        if self.suspended.replace(false) {
            settings::section::restore_ui_font(self.app)
        }
    }
    pub(super) fn restore_fonts(&self) {
        if self.suspended.get() {
            unsafe { self.refresh() }
        }
    }
    unsafe fn suspend(&self, name: &CStr) {
        if self.suspended.get() || !xp_update_active(name.as_ptr()) {
            return;
        }
        let _guard = self.app.render_lock();
        catalog::xp_sd_release_for_storage(self.app.resources.font_owner.get().cast());
        xp_web_font_released();
        self.suspended.set(true)
    }
    fn fail(&self, msg: &CStr, detail: &CStr) {
        let _guard = self.app.render_lock();
        self.event(Event::FontError, 0, 0);
        unsafe { xp_update_error(self.canvas, msg.as_ptr(), detail.as_ptr()) }
    }
    pub(super) fn load_fonts(&self) {
        unsafe {
            self.event(Event::WifiResult, 1, 0);
            self.wait();
            self.release_caches();
            let cat = &mut *self.catalog.get();
            xp_update_clear_rows(self.canvas);
            *cat = Catalog::default();
            {
                let _guard = self.app.render_lock();
                self.refresh()
            }
            if let Err(msg) = self.fetch(cat) {
                xp_update_clear_rows(self.canvas);
                *cat = Catalog::default();
                self.fail(msg, c"");
                return;
            }
            let _guard = self.lock();
            if cat.groups == 0 {
                resources::Canvas::locked(self.canvas).filter(0)
            }
            self.event(Event::Manifest, 1, (cat.groups != 0).into());
        }
    }
    #[inline(never)]
    unsafe fn fetch(&self, cat: &mut Catalog) -> Result<(), &'static CStr> {
        if !font_heap() {
            return Err(self.translate(STR_MEMORY_ERROR));
        }
        if font_get(
            self,
            CStr::from_ptr(xp_update_url()).to_bytes(),
            b"/fonts_manifest.tmp",
            false,
        ) != 0
        {
            manifest::xp_update_close_manifest(ptr::null_mut(), ptr::null_mut());
            return Err(c"Failed to fetch font list");
        }
        self.read_manifest(cat)?;
        let _guard = self.lock();
        let loan = cat.loan;
        for i in 0..cat.count {
            let f = &mut *loan.families.add(i);
            let name = loan.name(f.name);
            f.installed = catalog::catalog(self.app.resources.font_owner.get().cast())
                .families()
                .iter()
                .any(|v| v.name() == name);
            if !f.installed {
                continue;
            }
            for j in 0..f.count {
                let file = *loan.files.add((f.start + j) as usize);
                let mut path = [0; 128];
                xp_update_filename(
                    root(name),
                    name.as_ptr(),
                    loan.name(file.name).as_ptr(),
                    path.as_mut_ptr(),
                );
                if !xp_update_matches(path.as_ptr(), file.size) {
                    f.update = true;
                    break;
                }
            }
        }
        xp_update_rows(self.canvas);
        Ok(())
    }
    pub(in crate::app) unsafe fn pump(&self, n: u32, total: u32) {
        self.event(Event::Progress, n, total);
        let app = self.app;
        let shared = app.settings().short_power == 1;
        let sample = (app.runtime.input_poll)(0, shared.into());
        crate::hal::gpio::xp_hal_input_update(sample.state, sample.buttons, sample.usb);
        (app.runtime.input_poll)(1, 0);
        app.input_polled(true);
        (app.runtime.input_poll)(2, 0);
        let mut input = Input::default();
        app.epub.input_snapshot(&mut input);
        self.event(
            Event::TransferInput,
            ((input.held | input.pressed) & BACK != 0).into(),
            transfer_home().into(),
        );
        self.cancel
            .set(self.model.with(|m| m.state.cancel_requested != 0));
        self.request(true)
    }
    unsafe fn family(&self, index: i32) -> Option<Family> {
        let cat = &*self.catalog.get();
        ((index as usize) < cat.count).then(|| *cat.loan.families.add(index as usize))
    }
    pub(super) fn activate(&self, row: i32) {
        let phase = self.model.with(|m| m.state.phase);
        // SAFETY: this activity owns the catalogue. Filtering holds the resource lock.
        unsafe {
            match phase {
                font::GROUPS => {
                    let _guard = self.lock();
                    if self.model.with(|m| m.gate.failed()) {
                        self.request(false)
                    } else {
                        self.model.with(|m| m.ready = false);
                        resources::Canvas::locked(self.canvas).filter(row);
                        self.event(Event::Group, 0, 0);
                    }
                    self.request(false);
                }
                font::FAMILIES => {
                    if xp_update_visible(self.canvas, 0) < 0 {
                        return;
                    }
                    let selected = self.selected_row(row);
                    if let canvas::Row::Family(index) = selected {
                        let Some(f) = self.family(index) else { return };
                        if f.installed && !f.update {
                            return self.confirm(
                                STR_DELETE,
                                (*self.catalog.get()).loan.name(f.name).to_bytes(),
                            );
                        }
                        self.event(Event::FontBatch, f.count, 0);
                        self.download(index, f)
                    } else {
                        let missing = matches!(selected, canvas::Row::Missing);
                        let items = || {
                            (0..)
                                .map(|i| xp_update_visible(self.canvas, i))
                                .take_while(|&i| i >= 0)
                                .filter_map(|i| {
                                    let f = self.family(i)?;
                                    (if missing { !f.installed } else { f.update })
                                        .then_some((i, f))
                                })
                        };
                        self.event(
                            Event::FontBatch,
                            items().fold(0u32, |a, (_, f)| a.wrapping_add(f.count)),
                            0,
                        );
                        self.cancel.set(false);
                        for (i, f) in items() {
                            self.download(i, f);
                            if self.cancel.get()
                                || self.model.with(|m| m.state.phase == font::FAILED)
                            {
                                return self.wait();
                            }
                        }
                        self.event(Event::FontDone, 0, 0);
                    }
                    self.wait()
                }
                _ => {}
            }
        }
    }
    pub(super) fn retry(&self, i: i32) {
        unsafe {
            if let Some(f) = self.family(i) {
                self.download(i, f);
                self.wait()
            }
        }
    }
    pub(super) fn delete(&self, cancelled: bool) {
        if !cancelled {
            let i = match self.selected_row(self.model.with(|m| m.state.list.selected)) {
                canvas::Row::Family(i) => i,
                _ => -1,
            };
            // SAFETY: the activity owns the catalogue loan throughout deletion.
            unsafe {
                if let Some(f) = self.family(i) {
                    let name = (*self.catalog.get()).loan.name(f.name);
                    self.suspend(name);
                    if delete_files(name) {
                        {
                            let _guard = self.app.render_lock();
                            self.refresh()
                        }
                        xp_update_status(self.canvas, i, false);
                    } else {
                        self.fail(c"Failed to delete font", c"")
                    }
                }
            }
        }
        self.request(false)
    }
    #[inline(never)]
    unsafe fn download(&self, i: i32, f: Family) {
        self.event(Event::FontBegin, i as u32, 0);
        self.cancel.set(false);
        self.wait();
        self.release_caches();
        let cat = &mut *self.catalog.get();
        let loan = cat.loan;
        let name = loan.name(f.name);
        self.suspend(name);
        if !font_heap() {
            return self.fail(self.translate(STR_MEMORY_ERROR), c"");
        }
        if !xp_update_directory(root(name), name.as_ptr()) {
            return self.fail(c"Failed to create font directory", c"");
        }
        for j in 0..f.count {
            let file = *loan.files.add((f.start + j) as usize);
            self.event(Event::FontFile, file.size, 0);
            self.wait();
            let mut path = [0; 128];
            let part = loan.name(file.name);
            xp_update_filename(root(name), name.as_ptr(), part.as_ptr(), path.as_mut_ptr());
            let mut crc = 0;
            let status = if cat
                .url
                .assign_parts(&[cat.base.bytes(), part.to_bytes()])
                .is_ok()
            {
                font_get(
                    self,
                    cat.url.bytes(),
                    CStr::from_ptr(path.as_ptr()).to_bytes(),
                    true,
                )
            } else {
                u32::MAX
            };
            let error = match status {
                0 if !xp_update_crc(path.as_ptr(), &mut crc) => c"Failed to compute checksum: ",
                0 if crc != file.crc => c"Checksum mismatch: ",
                0 if !xp_update_magic(path.as_ptr()) => c"Invalid font file: ",
                0 => {
                    self.event(Event::FontFileDone, 0, 0);
                    continue;
                }
                _ => c"Download failed: ",
            };
            delete_files(name);
            xp_update_status(self.canvas, i, false);
            if status == 3 {
                if self.event(Event::FontAborted, 0, 0) == Action::Home as u8 {
                    self.app.go_home(0, false);
                }
            } else if status == u32::MAX {
                self.fail(self.translate(STR_MEMORY_ERROR), c"")
            } else {
                self.fail(error, part)
            }
            return;
        }
        {
            let _guard = self.app.render_lock();
            self.refresh()
        }
        xp_update_status(self.canvas, i, true);
        self.event(Event::FontDone, 0, 0);
    }
}
