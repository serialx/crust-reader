// SAFETY(unsafe_code): The canvas stores static translations and lends rows under the resource lock.
use super::{
    bank::{Bank, Heap},
    buffers::{decimal, Label},
    *,
};
use xp_ui::settings::settings_ffi::DataRow;

// Native C3 sizes for the two row banks are 64 and 24 bytes per
// element. The allocator preserves those request sizes on every resize.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<DataRow>() == 20 && size_of::<Label>() == 20);

// Release order follows the canvas. A cached row refers only to a static
// label, a string in the current arena or its own reserved label.
pub(super) struct Content {
    pub catalogue: Catalogue,
    pub view: View,
}
impl Drop for Content {
    fn drop(&mut self) {
        // Release rows and transient labels before their arena. The
        // version and result strings follow it, as in the native canvas.
        let view = &mut self.view;
        view.rows = Bank::new_in(Heap);
        view.values = Bank::new_in(Heap);
        view.status = Label::default();
        view.error = Label::default();
    }
}
impl Content {
    pub fn new(labels: [*const c_char; 45]) -> Self {
        Self {
            catalogue: Catalogue::default(),
            view: View::new(labels),
        }
    }
}

// During a download the loop reads names and file records between
// paints. Neither build nor replay can take an exclusive catalogue loan.
pub(super) struct View {
    pub rows: Bank<DataRow, 64>,
    values: Bank<Label, 24>,
    pub status: Label,
    pub error: Label,
    result: Label,
    latest: Label,
    current: Label,
    labels: [*const c_char; 45],
    pub painting: State,
    pub dirty: bool,
    pub selected: i32,
    phase: u8,
    percent: [u8; 16],
    bytes: [u8; 32],
}
impl View {
    fn new(labels: [*const c_char; 45]) -> Self {
        Self {
            rows: Bank::new_in(Heap),
            values: Bank::new_in(Heap),
            status: Label::default(),
            error: Label::default(),
            result: Label::default(),
            latest: Label::default(),
            current: Label::default(),
            labels,
            painting: State::default(),
            selected: 0,
            dirty: true,
            phase: 255,
            percent: [0; 16],
            bytes: [0; 32],
        }
    }
    fn label(&self, i: usize) -> &'static [u8] {
        // SAFETY: Each entry is from NativeHost::translate and lives for the boot.
        unsafe { CStr::from_ptr(self.labels[i]) }.to_bytes()
    }
    pub fn invalidate(&mut self) {
        // Keep the cached count through a failed reload, without retaining
        // any pointer into the outgoing arena.
        self.rows.fill(DataRow::default());
    }
    pub fn reserve_rows(&mut self, c: &Catalogue) {
        let n = (c.families.len() + 2).max(c.groups.len() + 1);
        self.values
            .reserve_exact(n.saturating_sub(self.values.len()));
        self.rows.reserve_exact(n.saturating_sub(self.rows.len()));
        self.dirty = true;
    }
    fn prepare_rows(&mut self, c: &Catalogue) {
        let phase = self.painting.phase;
        let old = mem::replace(&mut self.phase, phase);
        if !matches!(phase, font::GROUPS | font::FAMILIES)
            || (!mem::take(&mut self.dirty) && phase == old)
        {
            return;
        }
        self.rows.clear();
        self.values.clear();
        let n = c.rows(phase) as usize;
        // Fixture screens have no manifest pass to preallocate either bank.
        self.values.reserve_exact(n);
        self.values.resize_with(n, Label::default);
        self.rows.reserve_exact(n);
        for i in 0..n {
            let mut row = DataRow::default();
            if phase == font::GROUPS {
                let count = if i == 0 {
                    row.label = self.labels[0];
                    c.families.len()
                } else {
                    row.label = c.name(c.groups[i - 1]).as_ptr();
                    c.families
                        .iter()
                        .filter(|f| f.mask & (1 << (i - 1)) != 0)
                        .count()
                };
                self.values[i] = Label::join(&[decimal(&mut [0; 10], count as u32)]);
                row.value = self.values[i].ptr();
            } else if let Some(f) = c.families.get(c.index(i as i32) as usize) {
                row.label = c.name(f.name).as_ptr();
                if f.description != 0 {
                    row.subtitle = c.name(f.description).as_ptr();
                }
                if f.update {
                    row.value = self.labels[40]
                } else if f.installed {
                    row.value = self.labels[23]
                }
            } else {
                let download = c.download_all(i as i32);
                let bytes = c
                    .listed()
                    .filter(|f| if download { !f.installed } else { f.update })
                    .fold(0u32, |n, f| n.wrapping_add(f.total));
                self.values[i] = Label::join(&[
                    self.label(if download { 17 } else { 39 }),
                    b" (",
                    size(bytes, &mut [0; 16]),
                    b")",
                ]);
                row.label = self.values[i].ptr();
            }
            self.rows.push(row);
        }
    }
    pub fn chrome(&self, c: &Catalogue, kind: u8, selected: i32) -> [*const c_char; 6] {
        let p = self.painting;
        let l = &self.labels;
        let empty = c"".as_ptr();
        let mut out = [empty; 6];
        out[0] = match p.kind {
            OTA => l[38],
            SD if p.recovery != 0 => l[32],
            SD => l[36],
            FONTS => l[20],
            CACHE => l[10],
            _ => empty,
        };
        out[1] = if p.phase == font::FAMILIES && !c.groups.is_empty() {
            c.groups
                .get(p.groups.selected.wrapping_sub(1) as usize)
                .map_or(l[0], |g| c.name(*g).as_ptr())
        } else {
            ptr::null()
        };
        out[2] = if kind == 1 { l[3] } else { l[1] };
        out[3] = match kind {
            2 => l[37],
            3 => l[30],
            5 => l[35],
            4 if !c.indices.is_empty() => {
                if c.update_all(selected) {
                    l[38]
                } else if c
                    .families
                    .get(c.index(selected) as usize)
                    .is_some_and(|f| f.installed && !f.update)
                {
                    l[12]
                } else {
                    l[15]
                }
            }
            _ => empty,
        };
        if matches!(kind, 2 | 3) || (kind == 4 && !self.rows.is_empty()) {
            out[4] = l[14];
            out[5] = l[13]
        }
        out
    }
    pub fn lend(&mut self, c: &Catalogue) {
        let p = &self.painting;
        if p.phase == font::PROGRESS {
            if let Some(f) = c.families.get(p.family_index as usize) {
                self.status = Label::join(&[
                    self.label(16),
                    b" ",
                    c.name(f.name).to_bytes(),
                    b" (",
                    decimal(&mut [0; 10], p.file_index.wrapping_add(1)),
                    b"/",
                    decimal(&mut [0; 10], p.file_count),
                    b")",
                ]);
            }
        }
    }
    #[inline(never)]
    pub fn prepare(&mut self, c: &Catalogue, versions: [&CStr; 2], counts: [u32; 2]) {
        let p = self.painting;
        match p.kind {
            OTA => {
                if p.phase == ota::CONFIRM && self.current.empty() {
                    self.current = Label::join(&[self.label(11), versions[0].to_bytes()]);
                    self.latest = Label::join(&[self.label(27), versions[1].to_bytes()]);
                }
                join(
                    &mut self.bytes,
                    &[
                        decimal(&mut [0; 10], p.processed),
                        b" / ",
                        decimal(&mut [0; 10], p.total),
                    ],
                );
            }
            CACHE if p.phase == cache::COMPLETE => {
                self.result =
                    Label::join(&[decimal(&mut [0; 10], counts[0]), b" ", self.label(24)]);
                if counts[1] > 0 {
                    let extra = Label::join(&[
                        b", ",
                        decimal(&mut [0; 10], counts[1]),
                        b" ",
                        self.label(18),
                    ]);
                    self.result.append(&extra);
                }
            }
            FONTS => {
                self.prepare_rows(c);
                self.lend(c);
            }
            _ => {}
        }
        let n = p.percent() as i32;
        join(
            &mut self.percent,
            &[
                if n < 0 { b"-" } else { b"" },
                decimal(&mut [0; 10], n.unsigned_abs()),
                b"%",
            ],
        );
    }
    pub fn text(&self, h: u32) -> *const c_char {
        if (1..0x40000000).contains(&h) {
            let Some(row) = self.rows.get(((h - 1) / 4) as u16 as usize) else {
                return ptr::null();
            };
            return match (h - 1) % 4 {
                0 => row.label,
                1 => row.subtitle,
                2 => row.value,
                _ => ptr::null(),
            };
        }
        let ota = self.painting.kind == OTA;
        let l = &self.labels;
        match h.wrapping_sub(0x40000000) {
            i @ 1..=18 => {
                l[[
                    4, 43, 29, 42, 41, 31, 44, 19, 34, 33, 25, 28, 21, 22, 6, 2, 8, 5,
                ][i as usize - 1]]
            }
            19 => self.error.ptr(),
            20 => self.current.ptr(),
            21 => self.latest.ptr(),
            22 => self.bytes.as_ptr().cast(),
            23 => self.status.ptr(),
            24 => self.result.ptr(),
            25 => self.percent.as_ptr().cast(),
            26 => l[if ota { 26 } else { 10 }],
            27 => l[9],
            28 => l[3],
            29 => l[if ota { 38 } else { 7 }],
            _ => c"".as_ptr(),
        }
    }
}
// Keep the original libc formatting edge. On newlib, the first float
// conversion allocates task-local decimal storage. Integer rounding alone
// gives the same text but changes the order of heap requests.
fn size(bytes: u32, out: &mut [u8; 16]) -> &[u8] {
    extern "C" {
        fn snprintf(dst: *mut u8, capacity: usize, format: *const c_char, ...) -> i32;
    }
    let (format, divisor) = if bytes >= 1 << 20 {
        (c"%.1f MB", 1048576.0)
    } else if bytes >= 1024 {
        (c"%.0f KB", 1024.0)
    } else {
        let mut buf = [0; 10];
        let n = decimal(&mut buf, bytes);
        out[..n.len()].copy_from_slice(n);
        out[n.len()..n.len() + 2].copy_from_slice(b" B");
        return &out[..n.len() + 2];
    };
    // SAFETY: both constant formats take one promoted double, and the
    // 16-byte buffer covers even the largest 32-bit byte count.
    let len = unsafe {
        snprintf(
            out.as_mut_ptr(),
            out.len(),
            format.as_ptr(),
            f64::from(bytes) / divisor,
        )
    };
    &out[..(len.max(0) as usize).min(out.len() - 1)]
}
fn join(out: &mut [u8], parts: &[&[u8]]) {
    let mut n = 0;
    for part in parts {
        out[n..n + part.len()].copy_from_slice(part);
        n += part.len();
    }
    out[n] = 0;
}

#[cfg(feature = "ui-oracle")]
impl Content {
    pub fn fixture(&mut self, kind: Kind, phase: u8, wrong: &CStr) -> bool {
        if kind == Kind::Sd || (kind == Kind::Ota && phase == ota::FAILED) {
            self.view.error.assign(wrong, c"");
        }
        if kind != Kind::Fonts {
            return true;
        }
        let c = &mut self.catalogue;
        let strings = b"\0Fixture family\0A synthetic font family description\0Latin\0\0";
        if c.strings.try_reserve_exact(strings.len()).is_err() {
            return false;
        }
        c.strings.extend_from_slice(strings);
        let family = manifest::Family {
            name: 1,
            description: 16,
            start: 0,
            count: 2,
            total: 2048,
            mask: 1,
            installed: false,
            update: false,
        };
        c.families.reserve_exact(2);
        c.families.extend_from_slice(&[
            family,
            manifest::Family {
                installed: true,
                ..family
            },
        ]);
        c.groups.reserve_exact(1);
        c.groups.push(52);
        c.indices.reserve_exact(2);
        c.indices.extend_from_slice(&[0, 1]);
        self.view.error.assign(c"Fixture transfer error", c"");
        true
    }
}
