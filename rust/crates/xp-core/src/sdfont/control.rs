//! Loaded-family ownership, reader selection and variant policy.
use super::{
    catalog::{Allocation, Catalog, Family},
    catalog_storage::{Array, Name},
    owner::FaceOwner,
    parser::Allocator,
};
use crate::font::{
    loaded::{Entry, Registry},
    manager::Mode,
    registry,
};
use core::{ffi::CStr, mem};

#[repr(C)]
struct Loaded<'a> {
    face: Option<FaceOwner<'a>>,
    id: i32,
    size: u8,
    ui: bool,
}
#[repr(C)]
struct Variant {
    id: i32,
    used: u32,
}
#[repr(C)]
pub struct Control<'a> {
    name: Name,
    size: u8,
    loaded: Array<Loaded<'a>>,
    variants: Array<Variant>,
    clock: u32,
    memory: &'a Allocator,
}
#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    Path,
    Face,
    Collision,
    Allocation,
    NotInitialized,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    Vector {
        unload: bool,
    },
    Disappeared,
    Builtin {
        unload: bool,
        points: u8,
    },
    Keep {
        points: u8,
    },
    Reload {
        unload: bool,
        snap_before: Option<u8>,
    },
    Missing {
        unload: bool,
    },
}
impl<'a> Control<'a> {
    /// # Safety
    /// Internal allocator contract matches Catalog; all registry targets must be
    /// unregistered or unusable before this owner is dropped. Access is serialized.
    pub const unsafe fn new(memory: &'a Allocator) -> Self {
        Self {
            name: Name::new(),
            size: 0,
            loaded: Array::new(),
            variants: Array::new(),
            clock: 0,
            memory,
        }
    }
    pub fn begin(&mut self) -> Result<(), Allocation> {
        self.begin_with(self.memory)
    }
    pub fn begin_with(&mut self, memory: &Allocator) -> Result<(), Allocation> {
        if self.variants.reserve_exact(5, memory) {
            Ok(())
        } else {
            Err(Allocation)
        }
    }
    pub fn family(&self) -> &CStr {
        self.name.cstr()
    }
    /// # Safety
    /// Control is initialized and serialized. Replacement, full unload or drop
    /// ends the loan; queries and additional faces leave the name unchanged.
    pub unsafe fn family_pointer(control: *const Self) -> *const core::ffi::c_char {
        Name::pointer_raw(core::ptr::addr_of!((*control).name)).cast()
    }
    pub fn points(&self) -> u8 {
        self.size
    }
    pub fn get(&self, name: &CStr, size: u8) -> i32 {
        self.get_bytes(name.to_bytes(), size)
    }
    pub fn get_bytes(&self, name: &[u8], size: u8) -> i32 {
        if name != self.name.bytes() {
            return 0;
        }
        self.loaded
            .values()
            .iter()
            .find(|f| !f.ui && (size == 0 || f.size == size))
            .map_or(0, |f| f.id)
    }
    /// # Safety
    /// The registry is live/serialized and no view survives removal or destruction.
    pub unsafe fn unload(&mut self, registry: *mut Registry, id: Option<i32>) {
        if let Some(id) = id {
            if let Some(index) = self.loaded.values().iter().position(|f| f.id == id) {
                (*registry).remove(id);
                drop(self.loaded.remove(index));
            }
        } else {
            self.variants.clear();
            (*registry).clear_fallbacks();
            let mut index = 0;
            while index < self.loaded.values().len() {
                let font = &self.loaded.values()[index];
                if font.ui {
                    index += 1;
                } else {
                    (*registry).remove(font.id);
                    drop(self.loaded.remove(index));
                }
            }
            let _ = self.name.assign(b"", self.memory);
            self.size = 0;
        }
    }
    /// # Safety
    /// read opens the file of the reserved face. No registry/catalog loan
    /// survives it; it cannot reenter this control or catalog. Registry targets are stable face-owned slots.
    pub unsafe fn load(
        &mut self,
        family: &Family,
        points: u8,
        id: i32,
        mode: Mode,
        registry: *mut Registry,
        read: impl FnOnce(FaceOwner<'a>) -> Option<FaceOwner<'a>>,
    ) -> Result<i32, LoadError> {
        self.load_borrowed(&family.borrowed(), points, id, mode, registry, read)
    }
    /// # Safety
    /// The family descriptor and strings are borrowed for this call only. The
    /// registry and loader follow load's serialized, non-reentrant contract.
    pub unsafe fn load_borrowed(
        &mut self,
        family: &crate::font::manager::Family,
        points: u8,
        id: i32,
        mode: Mode,
        registry: *mut Registry,
        read: impl FnOnce(FaceOwner<'a>) -> Option<FaceOwner<'a>>,
    ) -> Result<i32, LoadError> {
        if mode == Mode::Replace && !self.name.bytes().is_empty() {
            self.unload(registry, None);
        }
        let index = registry::nearest(&family.files, points, 0, mode != Mode::Replace);
        if index < 0 {
            return Ok(0);
        }
        let file = family.files.at(index as usize);
        let name = CStr::from_ptr(family.name);
        if mode == Mode::ExtraSize {
            let existing = self.get(name, points);
            if existing != 0 {
                return Ok(existing);
            }
        }
        let face = read(self.reserve(family, &file)?).ok_or(LoadError::Face)?;
        let id = if id == 0 {
            registry::font_id(face.parsed().content_hash(), name.to_bytes(), file.size)
        } else {
            id
        };
        if (*registry).contains(id) {
            return Err(LoadError::Collision);
        }
        let slots = core::array::from_fn(|style| face.font_slot(style as u8));
        if self
            .loaded
            .push(
                Loaded {
                    face: Some(face),
                    id,
                    size: file.size,
                    ui: false,
                },
                self.memory,
            )
            .is_err()
        {
            return Err(LoadError::Allocation);
        }
        // Native insertFont also ignores a rejected normal-less registration.
        let _ = (*registry).insert(Entry {
            id,
            points: u16::from(file.size),
            slots,
            fallback: 0,
        });
        if mode == Mode::Replace {
            if !self.name.assign(name.to_bytes(), self.memory) {
                self.unload(registry, None);
                return Err(LoadError::Allocation);
            }
            self.size = file.size;
        }
        Ok(id)
    }
    // Keep the path buffer out of the frames below which the file opens.
    #[inline(never)]
    unsafe fn reserve(
        &self,
        family: &crate::font::manager::Family,
        file: &registry::File,
    ) -> Result<FaceOwner<'a>, LoadError> {
        let mut path = [0; 160];
        if !registry::path(
            family.root,
            family.name,
            file.name,
            file.size,
            family.loose,
            path.as_mut_ptr(),
            path.len(),
        ) {
            return Err(LoadError::Path);
        }
        FaceOwner::reserve(CStr::from_ptr(path.as_ptr().cast()), self.memory).ok_or(LoadError::Face)
    }
    pub fn mark_ui(&mut self, id: i32) {
        if let Some(font) = self.loaded.values_mut().iter_mut().find(|f| f.id == id) {
            font.ui = true;
        }
    }
    pub fn end_first_page_records(&mut self) {
        for entry in self.loaded.values_mut() {
            if let Some(face) = entry.face.as_mut() {
                face.end_first_page_records();
            }
        }
    }

    pub fn face(&mut self, id: i32) -> Option<&mut FaceOwner<'a>> {
        self.loaded
            .values_mut()
            .iter_mut()
            .find(|f| f.id == id)?
            .face
            .as_mut()
    }
    pub fn update(&self, catalog: &Catalog<'_>, wanted: &CStr, points: u8, dirty: bool) -> Update {
        let unload = !self.name.bytes().is_empty();
        if wanted.to_bytes().is_empty() {
            return Update::Builtin {
                unload,
                points: snap(&[12, 14, 16, 18], points),
            };
        }
        let Some(family) = catalog.find(wanted) else {
            return if wanted.to_bytes() == self.name.bytes() {
                Update::Disappeared
            } else {
                Update::Missing { unload }
            };
        };
        if family.vector {
            return Update::Vector { unload };
        }
        if wanted.to_bytes() == self.name.bytes() {
            let selected = family.nearest(points, false).map_or(0, |f| f.size);
            if !dirty && selected == self.size {
                return Update::Keep { points: selected };
            }
            return Update::Reload {
                unload,
                snap_before: (selected != 0).then_some(selected),
            };
        }
        Update::Reload {
            unload,
            snap_before: None,
        }
    }
    /// # Safety
    /// Same registry/loader loan contract as load. begin reserves the native five
    /// records after discovery; no extra variant allocation occurs on this path.
    pub unsafe fn variant(
        &mut self,
        family: &Family,
        points: u8,
        id: i32,
        largest: u32,
        registry: *mut Registry,
        read: impl FnOnce(FaceOwner<'a>) -> Option<FaceOwner<'a>>,
    ) -> Result<bool, LoadError> {
        self.variant_with(family, points, id, || largest, registry, read)
    }
    /// # Safety
    /// Same loan contract as variant; heap is queried only for a new variant.
    pub unsafe fn variant_with(
        &mut self,
        family: &Family,
        points: u8,
        id: i32,
        largest: impl FnOnce() -> u32,
        registry: *mut Registry,
        read: impl FnOnce(FaceOwner<'a>) -> Option<FaceOwner<'a>>,
    ) -> Result<bool, LoadError> {
        if let Some(v) = self.variants.values_mut().iter_mut().find(|v| v.id == id) {
            self.clock = self.clock.wrapping_add(1);
            v.used = self.clock;
            return Ok(true);
        }
        if self.get(family.name(), points) == id {
            return Ok(true);
        }
        if largest() < 48 * 1024 {
            return Ok(false);
        }
        if self.variants.capacity() < 5 {
            return Err(LoadError::NotInitialized);
        }
        if self.variants.values().len() >= 5 {
            let index = self
                .variants
                .values()
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.used)
                .map(|(i, _)| i)
                .expect("five variants");
            let oldest = self.variants.remove(index);
            self.unload(registry, Some(oldest.id));
        }
        if self.load(family, points, id, Mode::Variant, registry, read)? == 0 {
            return Ok(false);
        }
        self.clock = self.clock.wrapping_add(1);
        if self
            .variants
            .push(
                Variant {
                    id,
                    used: self.clock,
                },
                self.memory,
            )
            .is_err()
        {
            return Err(LoadError::Allocation);
        }
        Ok(true)
    }
}
impl Drop for Control<'_> {
    fn drop(&mut self) {
        self.variants.release(self.memory);
        self.loaded.release(self.memory);
        self.name.release(self.memory);
    }
}
pub fn variant_id(reader: i32, points: u8) -> i32 {
    let mut hash = 2166136261u32;
    for byte in reader.to_le_bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
    }
    hash = (hash ^ u32::from(points)).wrapping_mul(16777619);
    hash ^= 0x56415200;
    if hash == 0 {
        1
    } else {
        hash as i32
    }
}
pub fn choose_variant(family: &Family, base: u8, scale: f32) -> u8 {
    let target = f32::from(base) * scale;
    let mut chosen = base;
    if scale < 1.0 {
        let mut below = 0;
        let mut smallest = base;
        for file in family.files() {
            if f32::from(file.size) <= target && file.size > below {
                below = file.size;
            }
            smallest = smallest.min(file.size);
        }
        chosen = if below != 0 { below } else { smallest };
    } else {
        for file in family.files() {
            if (f32::from(file.size) - target).abs() < (f32::from(chosen) - target).abs() {
                chosen = file.size;
            }
        }
    }
    chosen
}
fn snap(sizes: &[u8], points: u8) -> u8 {
    sizes
        .iter()
        .copied()
        .min_by_key(|size| size.abs_diff(points))
        .unwrap_or(points)
}
/// One letter per script, in the order of 2.1.0. The second group is letter KA
/// of each Indic script: `probe` of indic::SCRIPTS in lib/Utf8/IndicScripts.h.
const FALLBACK_PROBES: [u32; 24] = [
    0x4E00, 0x3042, 0x30A2, 0xAC00, 0x03B1, 0x0430, 0x05D0, 0x0627, 0x0531, 0x10D0, 0x1200, 0x13A0,
    0x2D30, 0x0259, //
    0x0915, 0x0995, 0x0A15, 0x0A95, 0x0B15, 0x0B95, 0x0C15, 0x0C95, 0x0D15, 0x0D9A,
];
/// Whether a reader face draws a script that the built-in UI fonts may lack.
pub fn has_fallback_script(mut covers: impl FnMut(u32) -> bool) -> bool {
    FALLBACK_PROBES.iter().any(|&cp| covers(cp))
}
pub const UI_POINTS: [u8; 3] = [8, 10, 12];
const _: () = {
    assert!(mem::size_of::<Variant>() == 8);
    assert!(!cfg!(target_pointer_width = "32") || mem::size_of::<Loaded<'_>>() == 12);
};

pub fn builtin_variant(ids: &[i32; 4], font: i32, scale: f32) -> i32 {
    let Some(base) = ids.iter().position(|id| *id == font) else {
        return 0;
    };
    let sizes = [12u8, 14, 16, 18];
    let target = f32::from(sizes[base]) * scale;
    let mut pick = if scale < 1.0 { 0 } else { base };
    for (index, size) in sizes.iter().enumerate() {
        if if scale < 1.0 {
            f32::from(*size) <= target
        } else {
            (f32::from(*size) - target).abs() < (f32::from(sizes[pick]) - target).abs()
        } {
            pick = index;
        }
    }
    ids[pick]
}

/// Select the loaded SD family or the nearest builtin size, keeping the lower tie.
pub fn reader_font(ids: &[i32; 4], points: u8, loaded: i32) -> i32 {
    if loaded != 0 {
        return loaded;
    }
    match snap(&[12, 14, 16, 18], points) {
        12 => ids[0],
        16 => ids[2],
        18 => ids[3],
        _ => ids[1],
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::font::{
        raw::{FontData, Interval},
        Font,
    };
    use std::vec::Vec;

    /// The probes of 2.1.0 in its order: SdCardFontSystem.cpp, then indic::SCRIPTS.
    const PROBES: [u32; 24] = [
        0x4E00, 0x3042, 0x30A2, 0xAC00, 0x03B1, 0x0430, 0x05D0, 0x0627, 0x0531, 0x10D0, 0x1200,
        0x13A0, 0x2D30, 0x0259, 0x0915, 0x0995, 0x0A15, 0x0A95, 0x0B15, 0x0B95, 0x0C15, 0x0C95,
        0x0D15, 0x0D9A,
    ];

    /// The decision for a font that maps ASCII and the given range.
    fn accepted(first: u32, last: u32) -> bool {
        let intervals =
            [(0x20, 0x7E, 0), (first, last, 95)].map(|(first, last, offset)| Interval {
                first,
                last,
                offset,
            });
        let mut data: FontData = unsafe { mem::MaybeUninit::zeroed().assume_init() };
        data.intervals = intervals.as_ptr();
        data.interval_count = 2;
        let font = unsafe { Font::new(&data) };
        has_fallback_script(|cp| font.has_codepoint(cp) == Some(true))
    }

    #[test]
    fn each_indic_script_accepts_the_ui_fallback() {
        // The C++ table names the scripts and the letter that proves each one.
        let header = include_str!("../../../../../lib/Utf8/IndicScripts.h");
        let mut scripts = 0;
        for row in header.lines().filter(|row| row.contains("isoTag(\"")) {
            let hex = |field: &str| {
                let digits = field.trim().trim_end_matches(|c| "},".contains(c));
                u32::from_str_radix(digits.strip_prefix("0x").unwrap(), 16).unwrap()
            };
            let fields: Vec<_> = row.split("//").next().unwrap().trim().split(',').collect();
            let (first, probe) = (hex(fields[1]), hex(fields[3]));
            assert!(accepted(first, first + 0x7F), "{row}");
            assert!(accepted(probe, probe), "{row}");
            assert!(!accepted(probe + 1, first + 0x7F), "{row}");
            assert_eq!(PROBES[14 + scripts], probe, "{row}");
            scripts += 1;
        }
        assert_eq!(scripts, 10);
    }

    #[test]
    fn a_font_without_a_fallback_script_is_refused() {
        assert!(!accepted(0xA0, 0x17F)); // Latin
        assert!(!accepted(0x0E00, 0x0E7F)); // Thai
        assert!(!accepted(0x0964, 0x0965)); // The dandas alone
    }

    #[test]
    fn probes_run_in_order_and_stop_at_the_first_hit() {
        let mut seen = Vec::new();
        assert!(!has_fallback_script(|cp| {
            seen.push(cp);
            false
        }));
        assert_eq!(seen, PROBES);
        for (index, &wanted) in PROBES.iter().enumerate() {
            let mut calls = 0;
            assert!(has_fallback_script(|cp| {
                calls += 1;
                cp == wanted
            }));
            assert_eq!(calls, index + 1);
        }
    }
}
