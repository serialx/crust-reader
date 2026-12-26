#![allow(unsafe_code)]
//! One font's tables and shaping plans, shared by every shaper whose source carries that font.

use crate::{
    face::{Face, FaceTables},
    heap::try_box,
    host::{FontFile, Host},
    memory::Memory,
    plan::{Plan, Script},
    scripts::SCRIPTS,
    table::{tag, Table},
};
use alloc::boxed::Box;
use core::{mem, ptr, ptr::NonNull, slice};

/// The tables that shaping reads, in `FaceTables` order.
const TABLES: [u32; 10] = [
    tag(b"head"),
    tag(b"hhea"),
    tag(b"maxp"),
    tag(b"hmtx"),
    tag(b"cmap"),
    tag(b"GDEF"),
    tag(b"GSUB"),
    tag(b"GPOS"),
    tag(b"CPac"),
    tag(b"CPpl"),
];
/// head to cmap; the layout tables are optional.
const REQUIRED_TABLES: usize = 5;

/// Where the bytes of a face are.
pub enum Blocks {
    /// A whole layout font in budgeted memory.
    Heap(*mut u8),
    /// A whole layout font, mapped from flash.
    Mapped(*const u8),
    /// The tables of a TTF or OTF file, each in budgeted memory or null.
    Tables([*mut u8; TABLES.len()]),
}

impl Blocks {
    pub fn free<H: Host>(self, memory: &mut Memory<H>) {
        // SAFETY: `memory` or the host made each block, and `self` was its only owner.
        unsafe {
            match self {
                Self::Heap(data) => memory.free(data),
                Self::Mapped(data) => H::unmap(data),
                Self::Tables(tables) => tables.iter().for_each(|&table| memory.free(table)),
            }
        }
    }
}

pub struct SharedFace {
    /// The font's identity.
    pub key: u32,
    /// Views into `blocks`, which live as long.
    pub face: Face<'static>,
    blocks: Blocks,
    /// Made on demand, in the document language.
    plans: [Option<Box<Plan>>; SCRIPTS.len()],
    /// Shapers that use this face.
    pub users: u32,
}

/// Blocks start after a header of one word.
const _: () = assert!(mem::align_of::<SharedFace>() <= mem::align_of::<usize>());

impl SharedFace {
    /// Takes the blocks, also when there is no face in them or no memory for it.
    ///
    /// # Safety
    /// `tables` views the bytes of `blocks`.
    unsafe fn new<H: Host>(
        memory: &mut Memory<H>,
        key: u32,
        blocks: Blocks,
        tables: Option<&FaceTables<'static>>,
    ) -> Option<NonNull<Self>> {
        let place = NonNull::new(memory.allocate(mem::size_of::<Self>()).cast::<Self>());
        if let Some(place) = place {
            if let Some(face) = tables.and_then(Face::new) {
                place.as_ptr().write(Self {
                    key,
                    face,
                    blocks,
                    plans: [const { None }; SCRIPTS.len()],
                    users: 0,
                });
                return Some(place);
            }
            memory.free(place.as_ptr().cast());
        }
        blocks.free(memory);
        None
    }

    /// The face of a whole layout font, whose plans the .cpfont converter compiled.
    #[inline(never)]
    pub fn from_layout_font<H: Host>(
        memory: &mut Memory<H>,
        key: u32,
        blocks: Blocks,
        length: u32,
    ) -> Option<NonNull<Self>> {
        let data = match blocks {
            Blocks::Heap(data) => data.cast_const(),
            Blocks::Mapped(data) => data,
            Blocks::Tables(_) => ptr::null(),
        };
        // SAFETY: the source filled `length` bytes, which stay until `blocks` is freed.
        unsafe {
            let tables = (!data.is_null())
                .then(|| slice::from_raw_parts(data, length as usize))
                .and_then(FaceTables::from_sfnt);
            Self::new(memory, key, blocks, tables.as_ref())
        }
    }

    /// The face of a TTF or OTF file. Its key is a hash of `head`, which carries the checksum
    /// and the times of the whole file. `known` gives a face that exists already.
    pub fn from_file<H: Host, F: FontFile>(
        memory: &mut Memory<H>,
        file: &mut F,
        known: impl FnOnce(u32) -> Option<NonNull<Self>>,
    ) -> Option<NonNull<Self>> {
        let mut blocks = [ptr::null_mut(); TABLES.len()];
        let mut views = [Table::EMPTY; TABLES.len()];
        let mut key = 0;
        let mut known = Some(known);
        // An optional table without data is absent, unless the load failed: the face would then
        // shape without it and not say so.
        let mut failures = memory.transient_failures();
        for (i, tag) in TABLES.iter().enumerate() {
            let table = load_table(memory, file, *tag);
            if table.is_none() && (i < REQUIRED_TABLES || memory.transient_failures() != failures) {
                Blocks::Tables(blocks).free(memory);
                return None;
            }
            let Some((data, length)) = table else {
                continue;
            };
            // SAFETY: `load_table` filled the bytes, which stay until `blocks` is freed.
            let bytes: &'static [u8] = unsafe { slice::from_raw_parts(data, length as usize) };
            if let (Some(block), Some(view)) = (blocks.get_mut(i), views.get_mut(i)) {
                *block = data;
                *view = Table::new(bytes);
            }
            if let Some(known) = known.take() {
                key = crate::cache::hash(bytes) | 1; // never 0
                if let Some(face) = known(key) {
                    Blocks::Tables(blocks).free(memory);
                    return Some(face);
                }
                failures = memory.transient_failures();
            }
        }
        let [head, hhea, maxp, hmtx, cmap, gdef, gsub, gpos, cpac, cppl] = views;
        let tables = FaceTables {
            head,
            hhea,
            maxp,
            hmtx,
            cmap,
            gdef,
            gsub,
            gpos,
            cpac,
            cppl,
        };
        // SAFETY: the views are those of `blocks`.
        unsafe { Self::new(memory, key, Blocks::Tables(blocks), Some(&tables)) }
    }

    /// The plan for `script`, made on first use. `None` when there is no memory for it.
    pub fn plan<H: Host>(
        &mut self,
        memory: &mut Memory<H>,
        script: Script,
        language: &[u32],
    ) -> Option<(&Face<'static>, &Plan)> {
        let slot = self.plans.get_mut(script as usize)?;
        if slot.is_none() {
            let reserve = H::LIMITS.reserve;
            let mut made = if reserve != 0 && H::free_heap() < reserve {
                None
            } else {
                try_box(Plan::new)
            };
            if let Some(plan) = &mut made {
                let whole = match self.blocks {
                    Blocks::Tables(_) if H::FONT_FILES => plan.build(&self.face, script, language),
                    _ => plan.load(&self.face, script, language),
                };
                if !whole {
                    made = None;
                }
            }
            match &made {
                Some(plan) => memory.note_plan(plan.memory_bytes()),
                None => memory.failures = memory.failures.wrapping_add(1),
            }
            *slot = made;
        }
        slot.as_deref().map(|plan| (&self.face, plan))
    }

    pub fn free_plans<H: Host>(&mut self, memory: &mut Memory<H>) {
        for slot in &mut self.plans {
            if let Some(plan) = slot.take() {
                memory.drop_plan(plan.memory_bytes());
            }
        }
    }

    /// # Safety
    /// `face` came from this module and is not used afterwards.
    pub unsafe fn destroy<H: Host>(memory: &mut Memory<H>, mut face: NonNull<Self>) {
        face.as_mut().free_plans(memory);
        // Moves the blocks out. Nothing else in the face owns anything now.
        let blocks = ptr::read(&face.as_ref().blocks);
        memory.free(face.as_ptr().cast());
        blocks.free(memory);
    }
}

/// Reads one table of a TTF or OTF file, or of the first font in a collection. `None` when the
/// file has no such table, or when the load failed, which `memory` then counts.
fn load_table<H: Host, F: FontFile>(
    memory: &mut Memory<H>,
    file: &mut F,
    tag: u32,
) -> Option<(*mut u8, u32)> {
    let mut bytes = [0; 16];
    let mut base = 0;
    read_or_note(memory, file, 0, bytes.get_mut(..12)?)?;
    if Table::new(&bytes).u32(0) == self::tag(b"ttcf") {
        read_or_note(memory, file, 12, bytes.get_mut(..4)?)?;
        base = Table::new(&bytes).u32(0);
        read_or_note(memory, file, base, bytes.get_mut(..12)?)?;
    }
    let count = u32::from(Table::new(&bytes).u16(4));
    let records = base.wrapping_add(12);
    if count > 256 || count > file.size().wrapping_sub(records) / 16 {
        return None;
    }
    for i in 0..count {
        read_or_note(memory, file, records.wrapping_add(i * 16), &mut bytes)?;
        let record = Table::new(&bytes);
        if record.u32(0) != tag {
            continue;
        }
        let (offset, length) = (record.u32(8), record.u32(12));
        if length == 0 || length as usize > memory.budget {
            return None;
        }
        let table = memory.allocate(length as usize);
        if table.is_null() {
            return None;
        }
        // SAFETY: the block has this many bytes, and `read_at` only writes to them.
        let filled = unsafe {
            ptr::write_bytes(table, 0, length as usize);
            read_or_note(
                memory,
                file,
                offset,
                slice::from_raw_parts_mut(table, length as usize),
            )
        };
        if filled.is_none() {
            // SAFETY: nothing else points to the block.
            unsafe { memory.free(table) };
            return None;
        }
        return Some((table, length));
    }
    None
}

/// A read outside the file is a fault of the font. A read that the card refuses may work later.
fn read_or_note<H: Host, F: FontFile>(
    memory: &mut Memory<H>,
    file: &mut F,
    offset: u32,
    bytes: &mut [u8],
) -> Option<()> {
    let size = file.size() as usize;
    if offset as usize > size || bytes.len() > size - offset as usize {
        return None;
    }
    if !file.read_at(offset, bytes) {
        memory.unavailable = memory.unavailable.wrapping_add(1);
        return None;
    }
    Some(())
}
