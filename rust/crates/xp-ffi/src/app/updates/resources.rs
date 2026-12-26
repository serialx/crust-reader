// SAFETY(unsafe_code): C++ owns the locked canvas, manifest vectors and borrowed renderer strings.
//! Native canvas adapters. The resource guard pins the manifest, rows and
//! strings through each build or replay. The SDK retains no Rust references.
use super::{
    canvas::{self, List, Row},
    manifest::Family,
    *,
};
use core::{ffi::CStr, slice};
#[cfg(not(feature = "band-only"))]
use xp_ui::ffi::SceneView;
use xp_ui::{
    scene::{Command, Rect},
    settings::settings_ffi::DataRow,
    updates::view,
};

type Label = *const c_char;

#[repr(C)]
pub struct ListView {
    families: *const Family,
    count: usize,
    visible: *const i32,
    len: usize,
}
impl ListView {
    fn list(&self) -> List<'_> {
        // SAFETY: native vectors are pinned for this visit. An empty vector
        // can have a null data pointer and must not form a raw slice.
        unsafe {
            List {
                families: if self.count == 0 {
                    &[]
                } else {
                    slice::from_raw_parts(self.families, self.count)
                },
                visible: if self.len == 0 {
                    &[]
                } else {
                    slice::from_raw_parts(self.visible, self.len)
                },
            }
        }
    }
}

// Existing UpdateStorage methods use the same selection rules as the painter.
#[no_mangle]
unsafe extern "C" fn xp_font_list_count(v: ListView) -> i32 {
    v.list().count() as i32
}
#[no_mangle]
unsafe extern "C" fn xp_font_list_family(v: ListView, i: i32) -> i32 {
    match v.list().row(i) {
        Row::Family(i) => i,
        _ => -1,
    }
}
#[no_mangle]
unsafe extern "C" fn xp_font_list_missing(v: ListView, i: i32) -> bool {
    matches!(v.list().row(i), Row::Missing)
}
#[no_mangle]
unsafe extern "C" fn xp_font_list_newer(v: ListView, i: i32) -> bool {
    matches!(v.list().row(i), Row::Newer)
}
#[no_mangle]
unsafe extern "C" fn xp_font_filter(
    f: *const Family,
    n: usize,
    group: i32,
    out: *mut i32,
) -> usize {
    // SAFETY: UpdateStorage passes distinct vectors of n elements under its lock.
    unsafe { filter_into(f, n, group, out) }
}

unsafe fn filter_into(f: *const Family, n: usize, group: i32, out: *mut i32) -> usize {
    if n == 0 {
        return 0;
    }
    // SAFETY: UpdateStorage holds the lock and resized the separate index vector to n.
    let (families, indices) = unsafe {
        (
            slice::from_raw_parts(f, n),
            slice::from_raw_parts_mut(out, n),
        )
    };
    canvas::filter(families, indices, group)
}

#[repr(C)]
struct View {
    list: ListView,
    groups: *const u32,
    group_count: usize,
    arena: Label,
    labels: *const [Label; 45],
    state: *const State,
    selected: i32,
    rows: i32,
}

extern "C" {
    #[cfg(not(feature = "band-only"))]
    fn xp_update_buffered(c: Raw, scene: &SceneView, region: Rect) -> bool;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_line(c: Raw) -> i32;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_a4() -> bool;
    fn xp_update_resize(c: Raw, n: usize) -> *mut i32;
    fn xp_update_view(c: Raw, view: *mut View);
    fn xp_update_begin(c: Raw, s: &State, list: bool) -> bool;
    fn xp_update_reset_rows(c: Raw, n: usize);
    fn xp_update_add_row(c: Raw, label: Label, subtitle: Label, value: Label);
    fn xp_update_count_text(c: Raw, count: i32) -> Label;
    fn xp_update_size_text(
        c: Raw,
        label: Label,
        format: Label,
        bytes: usize,
        divisor: usize,
    ) -> Label;
    fn xp_update_versions(c: Raw, current: Label, new: Label);
    fn xp_update_bytes(c: Raw, format: Label, done: u32, total: u32);
    fn xp_update_result(c: Raw, removed: Label, failed: Label);
    fn xp_update_status_text(c: Raw, downloading: Label, name: Label, index: u32, count: u32);
    fn xp_update_string(c: Raw, slot: u8) -> Label;
    fn xp_update_is_ota(c: Raw) -> bool;
    fn xp_update_map(c: Raw, labels: *mut Label);
    fn xp_update_screen(c: Raw, spacing: *mut i32, kind: *mut u8) -> Rect;
    pub(super) fn xp_update_row(c: Raw, i: u16, out: *mut DataRow) -> u8;
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    fn xp_update_log_bar(percent: i32);
}

/// Construct only for the duration of the locked paint or replay.
#[derive(Clone, Copy)]
pub(super) struct Canvas(Raw);
impl Canvas {
    pub(super) unsafe fn locked(c: Raw) -> Self {
        Self(c)
    }
    pub(super) fn filter(self, group: i32) {
        let v = self.view();
        // SAFETY: the resource lock covers both resizes. The manifest has
        // reserved count indices. Its family vector is a separate allocation.
        unsafe {
            let out = xp_update_resize(self.0, v.list.count);
            let n = filter_into(v.list.families, v.list.count, group, out);
            xp_update_resize(self.0, n);
        }
    }
    pub(super) fn counts(self, phase: u8) -> (i32, i32) {
        let v = self.view();
        let rows = match phase {
            font::GROUPS => v.group_count + 1,
            font::FAMILIES => v.list.list().count(),
            _ => 0,
        };
        (rows as i32, v.list.count as i32)
    }
    fn view(self) -> View {
        let mut v = MaybeUninit::uninit();
        // SAFETY: the lock pins the initialized canvas and the leaf fills all fields.
        unsafe {
            xp_update_view(self.0, v.as_mut_ptr());
            v.assume_init()
        }
    }
    #[inline(never)]
    pub(super) fn prepare(self, s: &State) {
        // SAFETY: the guard covers replacement of the feedback bank and string buffers.
        let rebuild =
            unsafe { xp_update_begin(self.0, s, matches!(s.phase, font::GROUPS | font::FAMILIES)) };
        if rebuild {
            self.rows(s.phase);
        }
        match s.kind {
            OTA => {
                if s.phase == ota::CONFIRM {
                    // SAFETY: the canvas owns both translations and copies them synchronously.
                    unsafe {
                        xp_update_versions(
                            self.0,
                            xp_update_string(self.0, 11),
                            xp_update_string(self.0, 27),
                        )
                    }
                }
                // SAFETY: the format is static and matches both unsigned arguments.
                unsafe { xp_update_bytes(self.0, c"%u / %u".as_ptr(), s.processed, s.total) }
            }
            CACHE if s.phase == cache::COMPLETE => {
                // SAFETY: both translations are pinned through the synchronous copy.
                unsafe {
                    xp_update_result(
                        self.0,
                        xp_update_string(self.0, 24),
                        xp_update_string(self.0, 18),
                    )
                }
            }
            FONTS if s.phase == font::PROGRESS => self.status(),
            _ => {}
        }
    }
    pub(super) fn status(self) {
        let v = self.view();
        let s = v.state();
        if s.kind != FONTS || s.phase != font::PROGRESS {
            return;
        }
        if let Some(f) = v.list.list().families.get(s.family_index as usize) {
            // SAFETY: the family and translation are pinned until the native copy finishes.
            unsafe {
                xp_update_status_text(
                    self.0,
                    v.label(16),
                    v.string(f.name),
                    s.file_index.wrapping_add(1),
                    s.file_count,
                )
            }
        }
    }
    #[inline(never)]
    fn rows(self, phase: u8) {
        let v = self.view();
        let list = v.list.list();
        let groups = phase == font::GROUPS;
        let count = if groups {
            v.group_count + 1
        } else {
            list.count()
        };
        let null = ptr::null();
        // SAFETY: the native vectors have count slots for the strings and
        // reserve count items. Each iteration publishes exactly one pinned row.
        unsafe { xp_update_reset_rows(self.0, count) }
        for i in 0..count {
            if groups {
                let members = if i == 0 {
                    list.families.len()
                } else {
                    list.families
                        .iter()
                        .filter(|f| canvas::member(f, i as i32))
                        .count()
                };
                // SAFETY: the next row has a reserved string slot.
                let value = unsafe { xp_update_count_text(self.0, members as i32) };
                self.add_row(v.group(i as i32), null, value);
                continue;
            }
            match list.row(i as i32) {
                row @ (Row::Missing | Row::Newer) => {
                    let newer = matches!(row, Row::Newer);
                    let bytes = list.total(newer);
                    let (format, divisor) = match bytes {
                        1048576.. => (c"%.1f MB", 1048576),
                        1024.. => (c"%.0f KB", 1024),
                        _ => (c"%zu B", 0),
                    };
                    // SAFETY: static format matches divisor and the row slot is reserved.
                    let text = unsafe {
                        xp_update_size_text(
                            self.0,
                            v.label(if newer { 39 } else { 17 }),
                            format.as_ptr(),
                            bytes,
                            divisor,
                        )
                    };
                    self.add_row(text, null, null);
                }
                Row::Family(index) => {
                    let Some(f) = list.families.get(index as usize) else {
                        return;
                    };
                    let subtitle = if f.description == 0 {
                        null
                    } else {
                        v.string(f.description)
                    };
                    let value = if f.update {
                        v.label(40)
                    } else if f.installed {
                        v.label(23)
                    } else {
                        null
                    };
                    self.add_row(v.string(f.name), subtitle, value);
                }
            }
        }
    }
    fn add_row(self, label: Label, subtitle: Label, value: Label) {
        // SAFETY: rows() supplies only pinned strings or null, once per reserved slot.
        unsafe { xp_update_add_row(self.0, label, subtitle, value) }
    }
    pub(super) fn chrome(self, kind: u8) -> [Label; 6] {
        let v = self.view();
        let s = v.state();
        let title = v.label(canvas::title(s.kind, s.recovery != 0));
        let subtitle = if s.phase == font::FAMILIES && v.group_count != 0 {
            v.group(s.groups.selected)
        } else {
            ptr::null()
        };
        let mut hints = canvas::hints(kind, v.rows != 0, || v.list.list().confirm(v.selected))
            .map(|i| v.label(i));
        // SAFETY: the mapper reads and replaces exactly four label pointers.
        unsafe { xp_update_map(self.0, hints.as_mut_ptr()) }
        [title, subtitle, hints[0], hints[1], hints[2], hints[3]]
    }
    pub(super) fn progress(self, commands: &[Command], line: i32, band: bool) -> Rect {
        let mut bars = commands.iter().filter(|c| c.resource == 0x8000_0003);
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if band {
            for bar in bars.clone() {
                // SAFETY: the native logger takes a scalar only.
                unsafe { xp_update_log_bar(bar.font) }
            }
        }
        let Some(bar) = bars.next() else {
            return Rect::default();
        };
        let (mut spacing, mut kind) = (0, 0);
        // SAFETY: the leaf reads current geometry and fills both output values.
        let screen = unsafe { xp_update_screen(self.0, &mut spacing, &mut kind) };
        if band && kind == CACHE {
            return Rect::default();
        }
        canvas::region(kind, bar.rect, screen, line, spacing)
    }
}
impl View {
    fn state(&self) -> &State {
        // SAFETY: the canvas owns this immutable snapshot throughout the visit.
        unsafe { &*self.state }
    }
    fn label(&self, i: u8) -> Label {
        // SAFETY: xp_update_canvas copies all 45 labels before publication.
        unsafe { &*self.labels }
            .get(i as usize)
            .copied()
            .unwrap_or(c"".as_ptr())
    }
    fn string(&self, offset: u32) -> Label {
        if self.arena.is_null() {
            return c"".as_ptr();
        }
        self.arena.wrapping_add(offset as usize)
    }
    fn group(&self, i: i32) -> Label {
        let index = i.wrapping_sub(1) as usize;
        if index >= self.group_count {
            return self.label(0);
        }
        // SAFETY: the group vector has group_count entries and stays locked.
        self.string(unsafe { *self.groups.add(index) })
    }
}

#[cfg(not(feature = "band-only"))]
#[no_mangle]
unsafe extern "C" fn xp_update_buffer_text(c: Raw, id: u32) -> Label {
    // SAFETY: the caller is the synchronous renderer under the canvas lock.
    unsafe { Canvas::locked(c) }.label(id)
}

impl Canvas {
    pub(super) fn text(&self, id: u32) -> Option<&CStr> {
        let p = self.label(id);
        if p.is_null() {
            return None;
        }
        // SAFETY: the canvas pins each NUL-terminated resource for this build.
        Some(unsafe { CStr::from_ptr(p) })
    }
    pub(super) fn label(self, id: u32) -> Label {
        let c = self.0;
        if (1..view::TEXT_BASE).contains(&id) {
            let mut row = DataRow::default();
            // SAFETY: the renderer keeps the canvas locked. The leaf bounds-checks the row.
            if unsafe { xp_update_row(c, ((id - 1) / 4) as u16, &mut row) } == 0 {
                return ptr::null();
            }
            return match (id - 1) % 4 {
                0 => row.label,
                1 => row.subtitle,
                2 => row.value,
                _ => ptr::null(),
            };
        }
        // SAFETY: the locked canvas has an initialized state.
        let ota = matches!(id, view::ACCEPT | view::POPUP_TITLE) && unsafe { xp_update_is_ota(c) };
        let slot = canvas::slot(id, ota);
        // SAFETY: the slot identifies a string in this locked canvas.
        unsafe { xp_update_string(c, slot) }
    }
}

#[cfg(not(feature = "band-only"))]
#[no_mangle]
unsafe extern "C" fn xp_update_buffer_chrome(c: Raw, kind: u8, out: *mut [Label; 6]) {
    // SAFETY: the buffered renderer supplies six writable pointers under the lock.
    unsafe { out.write(Canvas::locked(c).chrome(kind)) }
}

#[cfg(not(feature = "band-only"))]
pub(super) unsafe fn buffered(c: Raw, s: &State, scene: &mut SceneView, next: *mut Feedback) -> u8 {
    use canvas::Paint;
    use xp_ui::scene::{Kind, Refresh};
    if scene.refresh == Refresh::None as u8 {
        return 2;
    }
    // SAFETY: the built scene points into the locked command bank for this draw.
    let commands =
        unsafe { core::slice::from_raw_parts(scene.commands, scene.command_count.into()) };
    let repeat = if s.kind == FONTS {
        s.processed > 0
    } else {
        s.last_percent <= 100
    };
    let region = if repeat {
        // SAFETY: the resource guard covers font measurement and the command loan.
        unsafe { Canvas::locked(c).progress(commands, xp_update_line(c), false) }
    } else {
        Rect::default()
    };
    // SAFETY: the feedback bank is initialized and exclusively writable
    // before the synchronous renderer borrows its selected row.
    let last = unsafe { (*next).last_percent };
    // SAFETY: this leaf reads a build-time board flag only.
    match canvas::buffered(
        s.kind,
        s.last_percent,
        last,
        unsafe { xp_update_a4() },
        region.h != 0,
    ) {
        Paint::Skip => return 2,
        Paint::Full => {
            scene.refresh = Refresh::Full as u8;
            // SAFETY: no renderer has borrowed the bank yet.
            unsafe {
                (*next).last_percent = 101;
            }
        }
        Paint::Draw => {}
    }
    // Clear bypasses clipping. The renderer fills only the progress rectangle.
    if region.h != 0
        && commands
            .first()
            .is_some_and(|cmd| cmd.kind == Kind::Clear as u8)
    {
        scene.commands = scene.commands.wrapping_add(1);
        scene.command_count -= 1;
    }
    // SAFETY: the synchronous renderer borrows the locked bank, restoring its clip.
    unsafe { xp_update_buffered(c, scene, region) as u8 }
}

impl Screen {
    pub(super) fn selected_row(&self, index: i32) -> Row {
        let _guard = self.lock();
        // SAFETY: the guard pins both vectors until the selected value has been copied.
        unsafe { Canvas::locked(self.canvas) }
            .view()
            .list
            .list()
            .row(index)
    }
}
