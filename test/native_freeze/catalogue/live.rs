// SAFETY(unsafe_code): A single synchronous driver owns the canvas. Its lock holds row pointers
// through each dump. The allocator lends each bank until the matching release on the same thread.
mod bank;
mod buffers;
mod catalogue;
mod content;
mod row_bank;
use catalogue::Catalogue;
use content::Content;
use std::{cell::Cell, mem};
use xp_ui::{settings::settings_ffi as rows, updates::state::*};
include!("methods.rs");

extern "C" {
    fn fault(name: *const c_char) -> bool;
    fn emit(text: *const u8, n: usize);
    fn octets(text: *const u8, n: usize);
    fn completed(result: *const c_char);
    fn acquire(n: usize, name: *const c_char, width: usize, checked: bool) -> Raw;
    fn relinquish(p: Raw);
    fn exhausted() -> !;
}
fn planted(name: &CStr) -> bool {
    unsafe { fault(name.as_ptr()) }
}
fn output(text: String) {
    unsafe { emit(text.as_ptr(), text.len()) }
}
macro_rules! event {
    ($($arg:tt)*) => {output(format!("{}\n",format_args!($($arg)*)))};
}
thread_local! {
    static SITE: Cell<(&'static CStr,usize,bool)> = const {Cell::new((c"unknown",0,false))};
}
fn tag<T>(name: &'static CStr, checked: bool) {
    SITE.set((name, size_of::<T>(), checked));
}
unsafe fn request(n: usize) -> Raw {
    let (site, width, checked) = SITE.get();
    acquire(n, site.as_ptr(), width, checked)
}
impl Catalogue {
    fn observed_allocate(
        &mut self,
        bytes: usize,
        files: usize,
        groups: usize,
        families: usize,
    ) -> bool {
        event!("loan {bytes} {files} {groups} {families}");
        let ok = self.allocate(bytes, files, groups, families);
        event!(
            "loan storage {} {} {} {} {}",
            ok as u8,
            (ok && !self.strings.is_empty()) as u8,
            (ok && !self.files.is_empty()) as u8,
            (ok && !self.groups.is_empty()) as u8,
            (ok && !self.families.is_empty()) as u8
        );
        ok
    }
}
fn dump(data: &Content) {
    let c = &data.catalogue;
    let v = &data.view;
    event!(
        "owners {} {} {} {} {} {} {} {} {}",
        (c.strings.capacity() != 0) as u8,
        (c.files.capacity() != 0) as u8,
        c.groups.capacity(),
        c.families.capacity(),
        c.indices.capacity(),
        v.values.capacity(),
        v.rows.capacity(),
        v.phase,
        v.dirty as u8
    );
    if !c.strings.is_empty() {
        output("arena ".into());
        unsafe { octets(c.strings.as_ptr(), c.strings.len()) };
    }
    for i in 0..c.files.len() / size_of::<manifest::File>() {
        let f = manifest::File::read(&c.files, i as u32);
        event!("file {} {} {}", f.name, f.size, f.crc);
    }
    for i in &c.indices {
        event!("visible {i}");
    }
    for g in &c.groups {
        event!("group {g}");
    }
    for f in &c.families {
        event!(
            "family {} {} {} {} {} {} {} {}",
            f.name,
            f.description,
            f.start,
            f.count,
            f.total,
            f.mask,
            f.installed as u8,
            f.update as u8
        );
    }
}

unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        "<null>".into()
    } else {
        CStr::from_ptr(p).to_str().unwrap().to_owned()
    }
}
impl Screen {
    unsafe fn paint(&self, phase: u8) {
        let _guard = self.lock();
        let data = self.canvas.cast::<Content>();
        let c = &(*data).catalogue;
        let v = &mut (*data).view;
        v.painting.phase = phase;
        let count = c.rows(phase);
        event!(
            "phase {phase} {count} {} {} {} {}",
            c.families.len(),
            v.phase,
            v.dirty as u8,
            text(v.chrome(c, 4, 0)[1])
        );
        let mut before = [rows::DataRow::default(); 40];
        for pass in 0..2 {
            (*data).view.prepare_rows(c);
            let v = &(*data).view;
            event!(
                "paint {pass} {} {} {}",
                v.phase,
                v.dirty as u8,
                v.rows.len()
            );
            if !matches!(phase, font::GROUPS | font::FAMILIES) {
                continue;
            }
            assert_eq!(v.rows.len(), count as usize);
            // SAFETY: This pass borrows both the prepared view and the
            // catalogue backing its strings until the last row observation.
            let bank = row_bank::Sealed::seal(&v.rows, (), (v, &*c));
            let frozen = bank.freeze();
            for i in 0..=count {
                let mut r = mem::zeroed::<rows::DataRow>();
                let ok = u8::from(frozen.row(i as u16).is_ok());
                if ok != 0 {
                    r = v.rows[i as usize];
                }
                let previous = &mut before[i as usize];
                let same = r.label == previous.label
                    && r.subtitle == previous.subtitle
                    && r.value == previous.value;
                for s in [r.label, r.subtitle, r.value] {
                    if s.is_null() {
                        event!("null");
                    } else {
                        let b = CStr::from_ptr(s).to_bytes_with_nul();
                        octets(b.as_ptr(), b.len());
                    }
                }
                event!(
                    "row {i} {ok} {} {} {} {} {} {} {}",
                    same as u8,
                    r.icon,
                    r.toggle,
                    r.checked,
                    r.enabled,
                    r.reserved,
                    if ok != 0 { i } else { -1 }
                );
                assert_eq!(ok != 0, i < count);
                if ok != 0 && pass != 0 {
                    assert!(same);
                }
                *previous = r;
                if phase == font::FAMILIES {
                    event!(
                        "action {} {} {} {} {}",
                        c.index(i),
                        c.visible(i as usize),
                        c.download_all(i + i32::from(planted(c"all"))) as u8,
                        c.update_all(i) as u8,
                        text(v.chrome(c, 4, i)[3])
                    );
                }
            }
        }
    }
    unsafe fn trace_rows(&self, status: i32) {
        let _guard = self.lock();
        let data = self.canvas.cast::<Content>();
        event!("reserve rows");
        (*data).view.reserve_rows(&(*data).catalogue);
        for (i, f) in (*data).catalogue.families.iter_mut().enumerate() {
            let _family = self.lock();
            let mode = if status == 3 { (i % 3) as i32 } else { status };
            f.installed = mode > 0;
            f.update = mode == 2;
        }
        dump(&*data);
        for phase in [font::WIFI, font::MANIFEST, font::GROUPS] {
            self.paint(phase);
        }
        for g in 0..=(*data).catalogue.groups.len() as i32 {
            (*data).view.painting.groups.selected = g;
            self.filter(g);
            let c = &(*data).catalogue;
            for i in 0..=c.families.len() {
                event!("index {i} {}", c.visible(i));
            }
            let download: u32 = c.listed().filter(|f| !f.installed).map(|f| f.total).sum();
            let update: u32 = c.listed().filter(|f| f.update).map(|f| f.total).sum();
            event!(
                "filter {g} {} {download} {update} {}",
                c.special(),
                c.index(-1)
            );
            self.paint(font::FAMILIES);
            let first = c.visible(0);
            if first >= 0 {
                let installed = !c.families[first as usize].installed;
                if !planted(c"status") && !planted(c"late-status") {
                    self.status(first, installed);
                }
                self.paint(font::FAMILIES);
                if planted(c"late-status") {
                    self.status(first, installed);
                }
                self.status(first, true);
                self.paint(font::FAMILIES);
            }
        }
        for phase in [font::PROGRESS, font::FAMILIES, font::COMPLETE, font::FAILED] {
            self.paint(phase);
        }
        dump(&*data);
    }
}
#[no_mangle]
unsafe extern "C" fn exercise(status: i32, expected: i32, groups: i32, reserve: i32) {
    std::alloc::set_alloc_error_hook(|_| unsafe { exhausted() });
    let mut labels = [c"label".as_ptr(); 45];
    for (i, s) in [
        (0, c"All fonts"),
        (12, c"Delete"),
        (15, c"Download"),
        (17, c"Download all missing fonts"),
        (23, c"Installed"),
        (38, c"Update"),
        (39, c"Update all installed fonts"),
        (40, c"Update available"),
    ] {
        labels[i] = s.as_ptr();
    }
    event!("create");
    let mut data = Content::new(labels);
    data.view.painting.kind = FONTS;
    let screen = Screen {
        canvas: (&raw mut data).cast(),
    };
    if reserve < 0 {
        let result = parse_catalogue(screen.canvas);
        completed(result);
        dump(&data);
        assert_eq!(text(result) == "ok", expected >= 0);
        if expected >= 0 {
            assert_eq!(data.catalogue.families.len(), expected as usize);
            assert_eq!(data.catalogue.groups.len(), groups.min(32) as usize);
            screen.trace_rows(status);
        }
        event!("end row loans");
    } else if data.catalogue.observed_allocate(
        64,
        reserve as usize,
        groups as usize,
        reserve as usize,
    ) {
        screen.trace_rows(status);
    }
    event!("clear catalogue");
    screen.clear_rows();
    if planted(c"extra-clear") {
        screen.clear_rows();
    }
    dump(&data);
    event!("delete");
}
