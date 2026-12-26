#![allow(unsafe_code)]
//! The shaping service: fonts in, text in, text of `tokens` out.
//!
//! It keeps one shaper for each font file and style in use, the last used one first. They hold
//! their tables and the shaped runs, about 7 KB, until the fonts are unloaded or their caches
//! are released (`Shaping::release`), or the heap gets tight. Only the path of a font is kept:
//! no file handle and nothing borrowed stays between two texts.

use crate::{
    buffer::{Buffer, RunContext},
    cache::{append_known, hash, Cache, Memo, RunKey},
    face::{Face, Scale},
    heap::{set_heap_check, try_box},
    host::{Event, FontFile, Host, MAX_FACES},
    list::List,
    memory::{Memory, Stats},
    plan::{Plan, Script},
    scripts::{contains_indic, probe, run_character, scan_run, syllable_break_allowed},
    shaper::{language_tags_for, max_run_length, shape},
    shared::{Blocks, SharedFace},
    text::{append, Bytes},
    tokens,
};
use alloc::boxed::Box;
use core::{ffi::CStr, mem, ptr::NonNull, slice};

/// After a load that failed, skip this many texts, for at most a second, before the next try: a
/// heap that stays tight does not read the source again for every word, and a shaper that was
/// not used while memory came back shapes the next word it gets.
const RETRY_AFTER_TEXTS: u16 = 64;
const RETRY_AFTER_MS: u32 = 1000;

/// The three interface sizes and the reader font, regular and bold.
const MAX_KEPT: usize = 8;
/// The length limit of a loaded font's path (`sdfont/owner.rs`), with its NUL.
const MAX_PATH: usize = 128;

/// One font at one size.
struct Shaper {
    /// Names the owner of a shaped run. Never 0 and never used twice.
    id: u32,
    /// Pixels per em in 26.6 fixed point.
    scale: u32,
    /// The content of the source; 0 for a TTF or OTF file, which its `head` table names.
    key: u32,
    /// The face, valid while `Shaping::epoch` has this value.
    face: Option<(NonNull<SharedFace>, u32)>,
    retry_texts: u16,
    retry_since: u32,
    /// The source was read, but it is malformed.
    unusable: bool,
    /// One bit per script: whether it was looked up, and whether the font covers it. This is a
    /// property of the source, so it outlives the face.
    checked: u16,
    covered: u16,
}

impl Shaper {
    fn run_key(&self, text: &[u8]) -> RunKey {
        RunKey {
            owner: self.id,
            scale: self.scale,
            hash: hash(text),
        }
    }
}

/// Where the shaping table of a .cpfont file is.
#[derive(Clone, Copy)]
struct CardTable {
    offset: u32,
    length: u32,
    key: u32,
    scale: u32,
}

struct CardFont {
    path: [u8; MAX_PATH],
    style: u32,
    table: CardTable,
    shaper: Shaper,
}

impl CardFont {
    fn path(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.path).unwrap_or_default()
    }
}

/// What a face is built from.
enum Source<'a, F: FontFile> {
    Card { path: &'a CStr, table: CardTable },
    File(&'a mut F),
}

/// No TTF or OTF file.
enum NoFile {}
impl FontFile for NoFile {
    fn size(&self) -> u32 {
        match *self {}
    }
    fn read_at(&mut self, _: u32, _: &mut [u8]) -> bool {
        match *self {}
    }
}

/// Glyphs and characters of the run being shaped, kept between runs.
struct Workspace {
    buffer: Buffer,
    codepoints: List<u32>,
}

enum Attach {
    Failed,
    Unusable,
    Ready,
}

pub struct Shaping<H: Host> {
    memory: Memory<H>,
    faces: [Option<NonNull<SharedFace>>; MAX_FACES],
    /// Counts the times that all faces were dropped, whoever used them.
    epoch: u32,
    /// Shapers alive. The last one takes the cache and the workspace with it.
    shapers: u32,
    last_id: u32,
    cache: Cache,
    memo: Memo,
    workspace: Option<Box<Workspace>>,
    /// OpenType language systems that every run is shaped in.
    language: &'static [u32],
    /// The last used font first, then no gap.
    kept: [Option<Box<CardFont>>; MAX_KEPT],
    /// Open scopes.
    depth: u32,
    /// Fonts that were reported, to log one line for each.
    too_deep: u32,
    too_large: u32,
    shaped_runs: u32,
    reused_runs: u32,
}

// SAFETY: the pointers are to blocks that only this value owns.
unsafe impl<H: Host> Send for Shaping<H> {}

impl<H: Host> Default for Shaping<H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H: Host> Shaping<H> {
    pub const fn new() -> Self {
        Self {
            memory: Memory::new(),
            faces: [None; MAX_FACES],
            epoch: 0,
            shapers: 0,
            last_id: 0,
            cache: Cache::new(),
            memo: Memo::new(),
            workspace: None,
            language: &[],
            kept: [const { None }; MAX_KEPT],
            depth: 0,
            too_deep: 0,
            too_large: 0,
            shaped_runs: 0,
            reused_runs: 0,
        }
    }

    pub fn stats(&self) -> Stats {
        Stats {
            shaped_runs: self.shaped_runs,
            reused_runs: self.reused_runs,
            ..self.memory.stats()
        }
    }
    pub fn set_budget(&mut self, bytes: usize) {
        self.memory.budget = bytes;
    }

    // --- The device's entry points ---

    /// Shapes `text` with the shaping table for `style` of the .cpfont file at `path`. False,
    /// with `out` unspecified, when the text has no run to shape or the font could not be used:
    /// it is then drawn unshaped.
    #[must_use]
    pub fn shape_card(&mut self, path: &CStr, style: u32, text: &[u8], out: &mut Bytes) -> bool {
        let known = self.take_kept(path, style);
        let added = known.is_none();
        let Some(mut font) = known.or_else(|| self.open_card(path, style)) else {
            return false;
        };
        let failures = self.memory.failures;
        let mut shaped = self.shape_with(&mut font, text, out);
        let short = self.memory.failures != failures || font.shaper.retry_texts != 0;
        if !shaped && short && (self.first_kept().is_some() || (!added && self.depth == 0)) {
            // Free what is kept and try again with this font alone.
            self.retire(&mut font.shaper);
            drop(font);
            self.drop_kept(0);
            let Some(alone) = self.open_card(path, style) else {
                return false;
            };
            font = alone;
            shaped = self.shape_with(&mut font, text, out);
        }
        let mut moved = Some(font);
        for slot in &mut self.kept {
            core::mem::swap(slot, &mut moved);
        }
        self.trim_kept();
        shaped
    }

    /// Shapes `text` with a TTF or OTF file at `scale` pixels per em, in 26.6 fixed point.
    #[must_use]
    pub fn shape_file<F: FontFile>(
        &mut self,
        file: &mut F,
        scale: u32,
        text: &[u8],
        out: &mut Bytes,
    ) -> bool {
        let mut shaper = self.new_shaper(0, scale);
        let shaped = self.shape_text(&mut shaper, &mut Source::File(file), text, out);
        self.retire(&mut shaper);
        shaped
    }

    /// While a scope is open, a font that failed to load for lack of memory waits before it
    /// loads again, and plans stay.
    pub fn begin_scope(&mut self) {
        self.depth = self.depth.wrapping_add(1);
    }
    pub fn end_scope(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        self.trim_kept();
    }

    /// Frees every shaper with its tables, plans and shaped runs. The next text builds what it
    /// needs. A font file must not change before this call.
    pub fn release(&mut self) {
        self.drop_kept(0);
    }

    /// The language that text is written in (BCP 47, the book's dc:language; empty: unknown).
    /// Fonts can draw a script differently per language. Forgets every run and plan when it
    /// changes.
    pub fn set_language(&mut self, bcp47: &[u8]) {
        let language = language_tags_for(bcp47);
        if language == self.language {
            return;
        }
        self.language = language;
        self.free_plans();
        self.cache.forget();
        self.memo.forget();
    }

    /// From here to `end_memo` every shaped run and every text that failed to shape is kept, so
    /// that a second pass over a paragraph equals the first. Memos nest. CrossPoint uses this
    /// for its paragraph layout; nothing in Crust calls it.
    pub fn begin_memo(&mut self) {
        self.memo.depth = self.memo.depth.saturating_add(1);
    }
    pub fn end_memo(&mut self) {
        self.memo.depth = self.memo.depth.saturating_sub(1);
        if self.memo.depth == 0 {
            self.memo.free(&mut self.memory);
        }
    }

    // --- Kept card fonts ---

    fn first_kept(&self) -> Option<&CardFont> {
        self.kept.iter().flatten().next().map(|font| &**font)
    }

    fn take_kept(&mut self, path: &CStr, style: u32) -> Option<Box<CardFont>> {
        let found = self.kept.iter().position(|font| {
            font.as_ref()
                .is_some_and(|font| font.style == style && font.path() == path)
        })?;
        let mut moved = None;
        for slot in self.kept.iter_mut().skip(found).rev() {
            core::mem::swap(slot, &mut moved);
        }
        moved
    }

    /// Drops the kept fonts but the first `count`.
    fn drop_kept(&mut self, count: usize) {
        for index in count..MAX_KEPT {
            if let Some(mut font) = self.kept.get_mut(index).and_then(Option::take) {
                self.retire(&mut font.shaper);
            }
        }
    }

    /// Runs after each text and each scope. A failed load waits before the next try, and only a
    /// scope keeps that wait.
    fn trim_kept(&mut self) {
        let Some(first) = self.first_kept() else {
            return;
        };
        let waits = first.shaper.retry_texts != 0;
        let tight = H::free_heap() < H::LIMITS.keep_free;
        if self.depth == 0 && (tight || waits) {
            self.drop_kept(0);
        } else if tight {
            self.drop_kept(1);
        }
        if self.depth == 0 {
            // The kept runs serve the next draw. Only new words need a plan again.
            self.free_plans();
            self.workspace = None;
        }
    }

    /// Finds the shaping table of a card font and makes its shaper. The file is closed before
    /// the table is loaded.
    fn open_card(&mut self, path: &CStr, style: u32) -> Option<Box<CardFont>> {
        let table = H::with_file(path, |file| find_table(file, style))??;
        let name = path.to_bytes();
        if name.len() >= MAX_PATH {
            return None;
        }
        if !H::can_map(table.key, table.length) && !self.fits_heap(table.length) {
            self.report_too_large(table);
            return None;
        }
        let mut font = new_card_font(name, style, table).or_else(|| {
            self.drop_kept(0);
            new_card_font(name, style, table)
        })?;
        font.shaper = self.new_shaper(table.key, table.scale);
        // The new font comes in front of them.
        self.drop_kept(MAX_KEPT - 1);
        Some(font)
    }

    fn fits_heap(&self, length: u32) -> bool {
        length as usize <= self.memory.heap_source()
    }

    /// On a tight heap each text makes its own shaper, so this is one line per table.
    fn report_too_large(&mut self, table: CardTable) {
        if self.too_large != table.key {
            self.too_large = table.key;
            H::log(Event::TooLarge {
                bytes: table.length,
            });
        }
    }

    fn shape_with(&mut self, font: &mut CardFont, text: &[u8], out: &mut Bytes) -> bool {
        let table = font.table;
        let path = CStr::from_bytes_until_nul(&font.path).unwrap_or_default();
        let mut source: Source<'_, NoFile> = Source::Card { path, table };
        self.shape_text(&mut font.shaper, &mut source, text, out)
    }

    // --- Shapers and faces ---

    fn new_shaper(&mut self, key: u32, scale: u32) -> Shaper {
        self.shapers = self.shapers.wrapping_add(1);
        self.last_id = self.last_id.checked_add(1).unwrap_or(1);
        Shaper {
            id: self.last_id,
            scale,
            key,
            face: None,
            retry_texts: 0,
            retry_since: 0,
            unusable: false,
            checked: 0,
            covered: 0,
        }
    }

    /// Ends the life of a shaper.
    fn retire(&mut self, shaper: &mut Shaper) {
        if let Some((mut face, epoch)) = shaper.face.take() {
            if epoch == self.epoch {
                // SAFETY: faces live until `drop_faces`, which changes the epoch, or until
                // their last user goes, here.
                let users = unsafe { &mut face.as_mut().users };
                *users = users.saturating_sub(1);
                if *users == 0 {
                    self.drop_face(face);
                }
            }
        }
        self.shapers = self.shapers.saturating_sub(1);
        if self.shapers == 0 {
            self.cache.free(&mut self.memory);
            self.workspace = None;
        }
    }

    fn drop_face(&mut self, face: NonNull<SharedFace>) {
        for slot in &mut self.faces {
            if *slot == Some(face) {
                *slot = None;
                // SAFETY: this was the only slot that held it.
                unsafe { SharedFace::destroy(&mut self.memory, face) };
                return;
            }
        }
    }

    fn drop_faces(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        for face in mem::take(&mut self.faces).into_iter().flatten() {
            // SAFETY: the slot is empty now, and the handles of shapers are of an old epoch.
            unsafe { SharedFace::destroy(&mut self.memory, face) };
        }
    }

    fn free_plans(&mut self) {
        for face in self.faces.iter_mut().flatten() {
            // SAFETY: the faces in the slots are live, and no other reference is.
            unsafe { face.as_mut() }.free_plans(&mut self.memory);
        }
    }

    fn face(&self, shaper: &Shaper) -> Option<NonNull<SharedFace>> {
        match shaper.face {
            Some((face, epoch)) if epoch == self.epoch => Some(face),
            _ => None,
        }
    }

    /// Whether the shaper has its face, after loading it if necessary. The log lines come here,
    /// as they need more stack than there is below the load.
    fn ensure_face<F: FontFile>(&mut self, shaper: &mut Shaper, source: &mut Source<F>) -> bool {
        if self.face(shaper).is_some() {
            return true;
        }
        match self.attach_face(shaper, source) {
            Attach::Failed => return false,
            Attach::Unusable => {
                H::log(Event::Unusable);
                return false;
            }
            Attach::Ready => {}
        }
        self.report_ready(shaper);
        true
    }

    /// Not inlined: its frame would lie above the open font file.
    #[inline(never)]
    fn report_ready(&self, shaper: &Shaper) {
        if let Some(face) = self.face(shaper) {
            // SAFETY: a face of the current epoch is live.
            let face = unsafe { face.as_ref() };
            H::log(Event::FaceReady {
                scale: shaper.scale,
                glyphs: face.face.glyph_count(),
                users: face.users,
                in_use: self.memory.current(),
            });
        }
    }

    #[inline(never)]
    fn attach_face<F: FontFile>(&mut self, shaper: &mut Shaper, source: &mut Source<F>) -> Attach {
        if shaper.unusable || shaper.scale == 0 {
            return Attach::Failed;
        }
        if shaper.retry_texts > 0 {
            if H::millis().wrapping_sub(shaper.retry_since) < RETRY_AFTER_MS {
                shaper.retry_texts -= 1;
                return Attach::Failed;
            }
            shaper.retry_texts = 0;
        }
        let known = find_face(&self.faces, shaper.key);
        if known.is_none() && self.faces.iter().flatten().count() >= H::LIMITS.faces {
            // Make room. The other shapers load again at their next new run; the kept runs
            // still serve repeats.
            self.drop_faces();
        }
        let failures = self.memory.transient_failures();
        let Some(mut face) = known.or_else(|| self.load_face(shaper.key, source)) else {
            if self.memory.transient_failures() == failures {
                shaper.unusable = true;
                return Attach::Unusable;
            }
            shaper.retry_texts = RETRY_AFTER_TEXTS;
            shaper.retry_since = H::millis();
            return Attach::Failed;
        };
        // SAFETY: the face is new or in a slot, so it is live, and no other reference is.
        let users = unsafe { &mut face.as_mut().users };
        if *users == 0 {
            // `drop_faces` left a free slot when there was none.
            let Some(slot) = self.faces.iter_mut().find(|slot| slot.is_none()) else {
                // SAFETY: nothing else knows the new face.
                unsafe { SharedFace::destroy(&mut self.memory, face) };
                return Attach::Failed;
            };
            *slot = Some(face);
        }
        *users = users.saturating_add(1);
        shaper.face = Some((face, self.epoch));
        Attach::Ready
    }

    fn load_face<F: FontFile>(
        &mut self,
        key: u32,
        source: &mut Source<F>,
    ) -> Option<NonNull<SharedFace>> {
        match source {
            Source::Card { path, table } => {
                let blocks = self.load_card(path, table)?;
                SharedFace::from_layout_font(&mut self.memory, key, blocks, table.length)
            }
            Source::File(file) => {
                let faces = &self.faces;
                SharedFace::from_file(&mut self.memory, *file, |key| find_face(faces, key))
            }
        }
    }

    /// The layout font of a card font: mapped from flash where the board can, else in the heap.
    #[inline(never)]
    fn load_card(&mut self, path: &CStr, table: &CardTable) -> Option<Blocks> {
        let CardTable {
            offset,
            length,
            key,
            ..
        } = *table;
        if H::can_map(key, length) {
            let mapped = H::map(path, offset, key, length);
            if !mapped.is_null() {
                return Some(Blocks::Mapped(mapped));
            }
        }
        if !self.fits_heap(length) {
            if H::can_map(key, length) {
                self.note_unavailable(); // the flash copy may succeed later
            } else {
                self.report_too_large(*table);
            }
            return None;
        }
        let data = self.memory.allocate(length as usize);
        if data.is_null() {
            return None;
        }
        // SAFETY: the block has this many bytes, zeroed before they are lent.
        let bytes = unsafe {
            data.write_bytes(0, length as usize);
            slice::from_raw_parts_mut(data, length as usize)
        };
        if H::with_file(path, |file| file.read_at(offset, bytes)) != Some(true) {
            // SAFETY: nothing else points to the block.
            unsafe { self.memory.free(data) };
            self.note_unavailable();
            return None;
        }
        Some(Blocks::Heap(data))
    }

    fn note_unavailable(&mut self) {
        self.memory.unavailable = self.memory.unavailable.wrapping_add(1);
    }

    /// `ensure_face`. When that fails for lack of memory, drops every face and tries once more.
    fn ensure_face_making_room<F: FontFile>(
        &mut self,
        shaper: &mut Shaper,
        source: &mut Source<F>,
    ) -> bool {
        let failures = self.memory.failures;
        if self.ensure_face(shaper, source) {
            return true;
        }
        if self.memory.failures == failures {
            return false;
        }
        self.drop_faces();
        shaper.retry_texts = 0;
        self.ensure_face(shaper, source)
    }

    /// Whether the font maps the script. `None` when its face cannot be loaded now.
    fn covers<F: FontFile>(
        &mut self,
        shaper: &mut Shaper,
        source: &mut Source<F>,
        script: Script,
    ) -> Option<bool> {
        let bit = 1 << script as u16;
        if shaper.checked & bit == 0 {
            if !self.ensure_face_making_room(shaper, source) {
                return None;
            }
            // SAFETY: a face of the current epoch is live.
            let face = unsafe { self.face(shaper)?.as_ref() };
            if face.face.nominal_glyph(probe(script)).is_some() {
                shaper.covered |= bit;
            }
            shaper.checked |= bit;
        }
        Some(shaper.covered & bit != 0)
    }

    // --- Texts and runs ---

    /// Writes `text` with each run as tokens and all other text unchanged.
    fn shape_text<F: FontFile>(
        &mut self,
        shaper: &mut Shaper,
        source: &mut Source<F>,
        text: &[u8],
        out: &mut Bytes,
    ) -> bool {
        if !contains_indic(text) || shaper.unusable || shaper.scale == 0 {
            return false;
        }
        if self.memo.depth == 0 {
            return self.shape_runs(shaper, source, text, out);
        }
        let key = shaper.run_key(text);
        if self.memo.find(key, text, true).is_some() {
            return false;
        }
        let shaped = self.shape_runs(shaper, source, text, out);
        if !shaped {
            self.memo.store(&mut self.memory, key, text, &[]);
        }
        shaped
    }

    fn shape_runs<F: FontFile>(
        &mut self,
        shaper: &mut Shaper,
        source: &mut Source<F>,
        mut text: &[u8],
        out: &mut Bytes,
    ) -> bool {
        out.clear();
        if !out.reserve(text.len().saturating_mul(4)) && !out.reserve(text.len()) {
            self.note_failure();
            return false;
        }
        let mut shaped_any = false;
        while !text.is_empty() {
            let (length, script) = scan_run(text);
            // Other text is copied up to the next character that could start a run.
            let length = if length == 0 {
                other_text(text)
            } else {
                length
            };
            let Some((run, rest)) = text.split_at_checked(length) else {
                return false;
            };
            text = rest;
            // Shared characters alone and scripts that the font does not cover stay text.
            let covered = match script {
                Some(script) => match self.covers(shaper, source, script) {
                    Some(covered) => covered.then_some(script),
                    None => return false,
                },
                None => None,
            };
            if let Some(script) = covered {
                if !self.append_shaped(shaper, source, run, script, out) {
                    return false;
                }
                shaped_any = true;
            } else if !append(out, run) {
                self.note_failure();
                return false;
            }
        }
        shaped_any
    }

    fn note_failure(&mut self) {
        self.memory.failures = self.memory.failures.wrapping_add(1);
    }

    fn append_shaped<F: FontFile>(
        &mut self,
        shaper: &mut Shaper,
        source: &mut Source<F>,
        run: &[u8],
        script: Script,
        out: &mut Bytes,
    ) -> bool {
        let key = shaper.run_key(run);
        let start = out.len();
        let mut known = append_known(self.memo.find(key, run, false), out);
        if known.is_none() {
            known = append_known(self.cache.find(key, run), out);
            if known == Some(true) {
                self.store_memo(key, run, out, start);
            }
        }
        if let Some(appended) = known {
            if appended {
                self.reused_runs = self.reused_runs.wrapping_add(1);
            } else {
                self.note_failure();
            }
            return appended;
        }
        // The font file opens here, before the frames of the shaping step.
        self.ensure_face_making_room(shaper, source)
            && self.shape_run(shaper, key, run, script, out)
    }

    fn store_memo(&mut self, key: RunKey, run: &[u8], out: &Bytes, start: usize) {
        let shaped = out.get(start..).unwrap_or_default();
        self.memo.store(&mut self.memory, key, run, shaped);
    }

    /// Shapes a new run with the loaded face.
    #[inline(never)]
    fn shape_run(
        &mut self,
        shaper: &Shaper,
        key: RunKey,
        run: &[u8],
        script: Script,
        out: &mut Bytes,
    ) -> bool {
        let Some(mut face) = self.face(shaper) else {
            return false;
        };
        set_heap_check(Some(fits::<H>));
        // SAFETY: a face of the current epoch is live, and only this reference to it exists
        // while the run is shaped: nothing below uses `self.faces`.
        let shared = unsafe { face.as_mut() };
        let font = shared.key;
        let Some((face, plan)) = shared.plan(&mut self.memory, script, self.language) else {
            return false;
        };
        if self.workspace.is_none() {
            self.workspace = Workspace::new();
        }
        let Some(workspace) = &mut self.workspace else {
            self.note_failure();
            return false;
        };
        self.shaped_runs = self.shaped_runs.wrapping_add(1);
        let start = out.len();
        let shaped = workspace.shape(face, plan, shaper.scale, run, out);
        let too_deep = workspace.buffer.nested_too_deep;
        match shaped {
            Shaped::Whole => {
                let shaped = out.get(start..).unwrap_or_default();
                self.cache.store(&mut self.memory, key, run, shaped);
            }
            // The word shapes whole once memory is back.
            Shaped::InPieces => {}
            Shaped::NoMemory | Shaped::Failed => {
                out.truncate(start);
                if matches!(shaped, Shaped::NoMemory) {
                    self.note_failure();
                }
                if too_deep && self.too_deep != font {
                    self.too_deep = font;
                    H::log(Event::TooDeep);
                }
                return false;
            }
        }
        // The memo keeps either form: a second pass must match the first.
        self.store_memo(key, run, out, start);
        true
    }
}

impl<H: Host> Drop for Shaping<H> {
    fn drop(&mut self) {
        self.release();
        self.drop_faces();
        self.cache.free(&mut self.memory);
        self.memo.free(&mut self.memory);
    }
}

/// How many bytes at the start of `text`, one or more, cannot start a run.
fn other_text(text: &[u8]) -> usize {
    (1..text.len())
        .find(|&at| text.get(at..).and_then(run_character).is_some())
        .unwrap_or(text.len())
}

fn find_face(
    faces: &[Option<NonNull<SharedFace>>; MAX_FACES],
    key: u32,
) -> Option<NonNull<SharedFace>> {
    let mut faces = faces.iter().flatten();
    // SAFETY: the faces in the slots are live.
    let found = faces.find(|face| key != 0 && unsafe { face.as_ref() }.key == key);
    found.copied()
}

/// The heap check of plans, their filters and the glyph buffer: they leave the reserve free and
/// fit a free block.
fn fits<H: Host>(bytes: usize) -> bool {
    let reserve = H::LIMITS.reserve;
    let block = bytes.saturating_add(bytes / 4);
    reserve == 0 || (H::free_heap() >= block.saturating_add(reserve) && H::largest_block() >= block)
}

fn new_card_font(path: &[u8], style: u32, table: CardTable) -> Option<Box<CardFont>> {
    let mut font = try_box(|| CardFont {
        path: [0; MAX_PATH],
        style,
        table,
        shaper: Shaper {
            id: 0,
            scale: 0,
            key: 0,
            face: None,
            retry_texts: 0,
            retry_since: 0,
            unusable: false,
            checked: 0,
            covered: 0,
        },
    })?;
    for (to, from) in font.path.iter_mut().zip(path) {
        *to = *from;
    }
    Some(font)
}

/// Finds the shaping table for `style` in a .cpfont file (docs/file-formats.md).
fn find_table<F: FontFile>(file: &mut F, style: u32) -> Option<CardTable> {
    fn little(bytes: &[u8; 32], at: usize) -> u32 {
        let word = bytes.get(at..).and_then(<[u8]>::first_chunk);
        word.map_or(0, |word| u32::from_le_bytes(*word))
    }
    let mut header = [0; 32];
    if !file.read_at(0, &mut header) {
        return None;
    }
    let [b'C', b'P', b'F', b'O', b'N', b'T', 0, 0, 4, 0, _, _, styles @ 0..=4, ..] = header else {
        return None;
    };
    for i in 0..u32::from(styles) {
        if !file.read_at(32 + 32 * i, &mut header) {
            return None;
        }
        let [found, ..] = header;
        if u32::from(found) != style {
            continue;
        }
        let offset = little(&header, 28);
        let rest = file.size().checked_sub(offset)?;
        if offset == 0 || rest < 20 || !file.read_at(offset, header.get_mut(..20)?) {
            return None;
        }
        let table = CardTable {
            offset: offset + 20,
            length: little(&header, 12),
            key: little(&header, 16) | 1,
            scale: little(&header, 8),
        };
        let known = matches!(header, [b'C', b'P', b'S', b'H', 2, 0, ..]);
        let whole = table.scale != 0 && table.length != 0 && table.length <= rest - 20;
        return (known && whole).then_some(table);
    }
    None
}

enum Shaped {
    Whole,
    /// Split between syllables, because the glyph buffer could not hold the run.
    InPieces,
    /// The font's lookups failed the run, or not even one syllable fits the buffer.
    Failed,
    /// No memory for the characters or the text.
    NoMemory,
}

/// How much context a piece of a run gets on either side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    None,
    Character,
    Syllable,
}

/// The context to try, before and after a piece. With the syllable on either side, word-start
/// forms, lookahead rules and kerning across the split match the whole run. The others are for
/// when that does not fit.
const CONTEXTS: [[Context; 2]; 5] = [
    [Context::Syllable, Context::Syllable],
    [Context::Character, Context::Character],
    [Context::Character, Context::None],
    [Context::None, Context::Character],
    [Context::None, Context::None],
];

impl Workspace {
    fn new() -> Option<Box<Self>> {
        // SAFETY: `zeroed_box` gives zeroed memory, and `init` writes the fields that need more.
        unsafe {
            crate::heap::zeroed_box(|place: *mut Self| {
                Buffer::init(&raw mut (*place).buffer);
                (&raw mut (*place).codepoints).write(List::new());
            })
        }
    }

    /// Shapes one run and appends it to `out`.
    fn shape(
        &mut self,
        face: &Face,
        plan: &Plan,
        size: u32,
        run: &[u8],
        out: &mut Bytes,
    ) -> Shaped {
        self.codepoints.clear();
        if !self.codepoints.reserve(run.len() / 3) {
            return Shaped::NoMemory;
        }
        let mut rest = run;
        while let Some(cp) = run_character(rest) {
            self.codepoints.push(cp);
            rest = rest.get(3..).unwrap_or_default();
        }
        let scale = Scale::new(size as i32, size.wrapping_add(32) >> 6, face.upem());
        let none = RunContext::default();
        if shape(face, &scale, plan, &self.codepoints, &mut self.buffer, none) {
            return if append_glyphs(&self.buffer, out) {
                Shaped::Whole
            } else {
                Shaped::NoMemory
            };
        }
        if !self.buffer.successful {
            return Shaped::Failed;
        }
        // The buffer's reservation was refused: on a tight heap it stays as large as the longest
        // run that was shaped while memory was free. Rather than drop a longer word to unshaped
        // text, shape it in pieces.
        self.shape_pieces(face, plan, &scale, out)
    }

    /// Each piece takes as many syllables as the buffer holds, or one when it holds fewer (its
    /// smaller reservation may still pass).
    #[inline(never)]
    fn shape_pieces(&mut self, face: &Face, plan: &Plan, scale: &Scale, out: &mut Bytes) -> Shaped {
        let Self { buffer, codepoints } = self;
        let count = codepoints.len();
        let mut begin = 0;
        while begin < count {
            let limit = max_run_length(buffer);
            let from = previous_break(codepoints, begin);
            let mut end = next_break(codepoints, begin);
            while end < count {
                let next = next_break(codepoints, end);
                if next_break(codepoints, next) - from > limit {
                    break;
                }
                end = next;
            }
            let mut shaped = false;
            for [want_before, want_after] in CONTEXTS {
                let before = match want_before {
                    _ if begin == 0 => 0,
                    Context::None => 0,
                    Context::Character => 1,
                    Context::Syllable => begin - from,
                };
                let after = match want_after {
                    _ if end == count => 0,
                    Context::None => 0,
                    Context::Character => 1,
                    Context::Syllable => next_break(codepoints, end) - end,
                };
                let context = RunContext {
                    before,
                    after,
                    partial: (begin != 0 && want_before == Context::Character)
                        || (end != count && want_after == Context::Character),
                };
                let piece = codepoints.get(begin - before..end + after);
                let piece = piece.unwrap_or_default();
                shaped = shape(face, scale, plan, piece, buffer, context);
                if shaped || !buffer.successful {
                    break;
                }
            }
            if !shaped {
                return Shaped::Failed;
            }
            if !append_glyphs(buffer, out) {
                return Shaped::NoMemory;
            }
            begin = end;
        }
        Shaped::InPieces
    }
}

fn is_break(codepoints: &[u32], i: usize) -> bool {
    match i.checked_sub(1).and_then(|at| codepoints.get(at..=i)) {
        Some(&[previous, current]) => syllable_break_allowed(previous, current),
        _ => true, // the start or the end
    }
}

/// The last break before `i`; 0 at the start.
fn previous_break(codepoints: &[u32], i: usize) -> usize {
    (0..i)
        .rev()
        .find(|&at| is_break(codepoints, at))
        .unwrap_or(0)
}
/// The first break after `i`; the end at the end.
fn next_break(codepoints: &[u32], i: usize) -> usize {
    let count = codepoints.len();
    (i.saturating_add(1)..count)
        .find(|&at| is_break(codepoints, at))
        .unwrap_or(count)
}

/// Appends the shaped glyphs as tokens.
fn append_glyphs(buffer: &Buffer, out: &mut Bytes) -> bool {
    /// 26.6 to whole pixels, rounding half away from zero.
    fn pixels(v: i32) -> i32 {
        let whole = (v.unsigned_abs().wrapping_add(32) / 64) as i32;
        if v >= 0 {
            whole
        } else {
            -whole
        }
    }
    for (glyph, position) in buffer.info.iter().zip(buffer.pos.iter()) {
        // 26.6 to 12.4, rounded.
        let advance = tokens::advance(position.x_advance.wrapping_add(2) >> 2);
        let dx = pixels(position.x_offset);
        let dy = -pixels(position.y_offset); // font y grows up, the screen's down
        let moved = dx != 0 || dy != 0;
        let mut appended = append(out, &tokens::utf8(advance));
        if moved {
            appended = appended && append(out, &tokens::utf8(tokens::offset(dx, dy)));
        }
        if !appended || !append(out, &tokens::utf8(tokens::glyph(glyph.codepoint))) {
            return false;
        }
    }
    true
}
