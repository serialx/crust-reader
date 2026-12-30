//! The loop owns each manifest and lends its rows to the canvas. Mutate
//! status only with the resource lock. Never wait for paint with it held.
use super::super::catalog::shell::{font_heap, transfer::font_get, transfer_home};
use super::*;
use crate::font_sd::catalog;
use manifest::{Catalog, Family};
use xp_ui::app::Services;
extern "C" {
    fn xp_update_url() -> *const c_char;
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
unsafe fn root(name: &CStr, fallback: bool) -> *const c_char {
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
    if fallback && r.is_null() {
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
        self.set_error(msg, detail)
    }
    pub(super) fn load_fonts(&self) {
        unsafe {
            self.event(Event::WifiResult, 1, 0);
            self.wait();
            self.release_caches();
            let cat = &mut *self.catalog.get();
            self.clear_rows();
            *cat = Catalog::default();
            {
                let _guard = self.app.render_lock();
                self.refresh()
            }
            if let Err(msg) = self.fetch(cat) {
                self.clear_rows();
                *cat = Catalog::default();
                self.fail(msg, c"");
                return;
            }
            let _guard = self.lock();
            if cat.groups == 0 {
                self.filter(0)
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
        for i in 0..cat.count {
            let loan = self.catalogue();
            let mut f = loan.families[i];
            let name = loan.name(f.name);
            let local = catalog::catalog(self.app.resources.font_owner.get().cast());
            let Some(local) = local.find(name) else {
                continue;
            };
            f.installed = true;
            f.loose = local.loose && root(name, false).is_null();
            // The manifest's bitmap files never update a vector family.
            if !local.vector {
                for j in 0..f.count {
                    let file = manifest::File::read(&loan.files, f.start + j);
                    let mut path = [0; 128];
                    xp_update_filename(
                        root(name, true),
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
            (*self.canvas.cast::<Content>())
                .catalogue
                .families
                .as_mut_slice()[i] = f;
        }
        let data = self.canvas.cast::<Content>();
        (*data).view.reserve_rows(&(*data).catalogue);
        Ok(())
    }
    pub(in crate::app) unsafe fn pump(&self, n: u32, total: u32) {
        self.event(Event::Progress, n, total);
        let app = self.app;
        app.poll_deferred();
        let mut input = Input::default();
        app.epub.input_snapshot(&mut input);
        self.event(
            Event::TransferInput,
            ((input.held | input.pressed) & BACK != 0).into(),
            transfer_home().into(),
        );
        self.cancel
            .set(self.model.with(|m| m.state.cancel_requested != 0));
        // One clock per visit, shared by all files. Only progress paints are limited.
        let last_paint_ms = &self.size;
        let now = app.runtime.now_ms;
        if now().wrapping_sub(last_paint_ms.get()) >= 5_000 {
            last_paint_ms.set(now());
            self.request(true)
        }
    }
    // Only the loop changes the catalogue. A render can read it at the
    // same time. Every mutation excludes the renderer with the resource lock.
    pub(super) fn catalogue(&self) -> &Catalogue {
        unsafe { &(*self.canvas.cast::<Content>()).catalogue }
    }
    fn change(&self, apply: impl FnOnce(&mut Content)) {
        let _guard = self.lock();
        // Only the loop replaces banks. Do not borrow a name or file
        // through change; the renderer releases its loan before unlock.
        unsafe { apply(&mut *self.canvas.cast::<Content>()) }
    }
    fn clear_rows(&self) {
        self.change(|data| {
            data.view.invalidate();
            data.catalogue.clear();
        })
    }
    fn filter(&self, group: i32) {
        self.change(|data| {
            data.catalogue.filter(group);
            data.view.dirty = true;
        })
    }
    fn status(&self, index: i32, installed: bool) {
        let _guard = self.lock();
        // The loop can still hold a file name on the error path. Keep
        // the mutation disjoint from the strings and packed files.
        unsafe {
            let data = self.canvas.cast::<Content>();
            let f = &mut (*data).catalogue.families.as_mut_slice()[index as usize];
            f.installed = installed;
            f.update = false;
            (*data).view.dirty = true;
        }
    }
    fn family(&self, index: i32) -> Option<Family> {
        self.catalogue().families.get(index as usize).copied()
    }
    pub(super) fn activate(&self, row: i32) {
        match self.model.with(|m| m.state.phase) {
            font::GROUPS => {
                let _guard = self.lock();
                if self.model.with(|m| m.gate.failed()) {
                    self.request(false)
                } else {
                    self.model.with(|m| m.ready = false);
                    self.filter(row);
                    self.event(Event::Group, 0, 0);
                }
                self.request(false);
            }
            font::FAMILIES => {
                if self.catalogue().visible(0) < 0 {
                    return;
                }
                let missing = self.catalogue().download_all(row);
                if missing || self.catalogue().update_all(row) {
                    let items = || {
                        (0..)
                            .map(|i| self.catalogue().visible(i))
                            .take_while(|&i| i >= 0)
                            .filter_map(|i| {
                                let f = self.family(i)?;
                                (if missing { !f.installed } else { f.update }).then_some((i, f))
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
                        if self.cancel.get() || self.model.with(|m| m.state.phase == font::FAILED) {
                            return self.wait();
                        }
                    }
                    self.event(Event::FontDone, 0, 0);
                } else {
                    let index = self.catalogue().index(row);
                    let Some(f) = self.family(index) else { return };
                    if f.loose {
                        return self.wait();
                    }
                    if f.installed && !f.update {
                        return self.confirm(STR_DELETE, self.catalogue().name(f.name).to_bytes());
                    }
                    self.event(Event::FontBatch, f.count, 0);
                    self.download(index, f)
                }
                self.wait()
            }
            _ => {}
        }
    }
    pub(super) fn retry(&self, i: i32) {
        if let Some(f) = self.family(i) {
            self.download(i, f);
            self.wait()
        }
    }
    pub(super) fn delete(&self, cancelled: bool) {
        if !cancelled {
            let i = self
                .catalogue()
                .index(self.model.with(|m| m.state.list.selected));
            if let Some(f) = self.family(i) {
                let name = self.catalogue().name(f.name);
                let remaining = unsafe {
                    self.suspend(name);
                    delete_files(name).then(|| {
                        let _guard = self.app.render_lock();
                        self.refresh();
                        let local =
                            catalog::catalog(self.app.resources.font_owner.get().cast()).find(name);
                        (local.is_some(), local.is_some_and(|f| f.loose))
                    })
                };
                if let Some((installed, loose)) = remaining {
                    if loose {
                        self.change(|data| data.catalogue.families[i as usize].loose = true);
                    }
                    self.status(i, installed);
                } else {
                    let _guard = self.app.render_lock();
                    self.model.with(|m| {
                        // Retry reloads the list, even after a previous download.
                        m.state.family_index = -1;
                        m.state.service(Event::FontError, 0, 0);
                    });
                    self.set_error(c"Failed to delete font", c"")
                }
            }
        }
        self.request(false)
    }
    #[inline(never)]
    fn download(&self, i: i32, f: Family) {
        self.event(Event::FontBegin, i as u32, 0);
        self.cancel.set(false);
        self.wait();
        self.release_caches();
        unsafe {
            let cat = &mut *self.catalog.get();
            let loan = &(*self.canvas.cast::<Content>()).catalogue;
            let name = loan.name(f.name);
            self.suspend(name);
            if !font_heap() {
                return self.fail(self.translate(STR_MEMORY_ERROR), c"");
            }
            if !xp_update_directory(root(name, true), name.as_ptr()) {
                return self.fail(c"Failed to create font directory", c"");
            }
            for j in 0..f.count {
                let file = manifest::File::read(&loan.files, f.start + j);
                self.event(Event::FontFile, file.size, 0);
                self.wait();
                let mut path = [0; 128];
                let part = loan.name(file.name);
                xp_update_filename(
                    root(name, true),
                    name.as_ptr(),
                    part.as_ptr(),
                    path.as_mut_ptr(),
                );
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
                self.status(i, false);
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
            self.status(i, true);
            self.event(Event::FontDone, 0, 0);
        }
    }
}
