//! Compact receipt for the reader toolbar.
//!
//! The parent module supplies the target types. `Ptr` and `Replay` are plain 4-byte pointers
//! on the device. The host test supplies 4-byte handles, so both sides use the device layout.
use super::{crc32, handles, scene, Ptr, Replay};
use core::{
    ffi::{c_void, CStr},
    mem::{offset_of, size_of},
    ops::DerefMut,
    ptr::NonNull,
};
use scene::{Kind, Rect};

/// Heap header charged with each allocation that lives beside the plan.
const HEADER: usize = 8;

/// Result of `xp_font_screen_load_pixels`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Failed,
    Resident,
    Reloaded,
    Bound,
    Degraded,
}

/// The committed page messages under the toolbar.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Actions {
    pub messages: [*const u8; 2],
    pub progress: [u8; 2],
}

impl Actions {
    const NO_PROGRESS: u8 = u8::MAX;

    /// A missing first message hides the second one as well.
    pub fn layers(&self) -> impl Iterator<Item = (*const u8, Option<u8>)> + '_ {
        self.messages
            .iter()
            .zip(self.progress)
            .take_while(|(message, _)| !message.is_null())
            .map(|(&message, value)| (message, (value != Self::NO_PROGRESS).then_some(value)))
    }
}

pub enum Leaf<'a> {
    Icon,
    Text(&'a CStr),
}

/// Bindings used while a scene is recorded.
pub trait Resources {
    fn valid(&self, handle: u32, generation: u32) -> bool;
    fn resolve(&self, command: &scene::Command) -> Option<Leaf<'_>>;
}

/// Physical services. Each implementation is chosen at compile time.
pub trait Ports: Sized {
    type Plan;
    type Metrics;
    type Commands: DerefMut<Target = [scene::Command]>;
    type Layers: AsMut<Option<Self::Plan>>;

    fn action_font(&self) -> i32;
    fn dialog_font(&self) -> i32;
    /// Lend the font files for measurement and declare the space of the action font.
    fn metrics(&mut self) -> Self::Metrics;
    fn plan(&mut self, budget: usize) -> Option<Self::Plan>;
    fn plan_ready(&mut self, plan: &Self::Plan) -> bool;
    fn scan(&mut self) -> bool;
    fn pin(&mut self) -> bool;
    fn end(&mut self) -> bool;
    fn generation(&mut self) -> u32;
    /// `None` closes the scan without lending a plan.
    fn load(&mut self, plan: Option<&mut Self::Plan>) -> Pixels;
    fn degraded(&mut self);
    fn actions(&mut self, plan: &mut Self::Plan, actions: &Actions);
    fn scene<R: Resources>(
        &mut self,
        plan: &mut Self::Plan,
        commands: &[scene::Command],
        resources: &R,
    ) -> bool;
    fn dialog(&mut self, plan: &mut Self::Plan, dialog: Ptr<c_void>, selection: i32);
    fn selection(&mut self, dialog: Ptr<c_void>) -> i32;

    /// Both allocations can be refused. `commands` returns zeroed entries.
    fn layers(&mut self) -> Option<Self::Layers>;
    fn commands(&mut self, count: usize) -> Option<Self::Commands>;

    fn orientation(&mut self) -> u8;
    fn font_identity(
        &mut self,
        reader: Ptr<c_void>,
        commands: &[scene::Command],
        extra: &[i32],
    ) -> Option<u32>;
    /// The dialog the reader has open now, or null.
    fn popup(&mut self, reader: Ptr<c_void>) -> Ptr<c_void>;
    /// Lend the rows of a toolbar that still waits for its baseline.
    fn borrow_pending(&mut self, source: &Source) -> bool;
    /// Read the chapter title again. Return false if the visitor did not run.
    fn title(
        &mut self,
        reader: Ptr<c_void>,
        visit: impl FnOnce(&mut Self, Option<&CStr>) -> bool,
    ) -> bool;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Source {
    pub owner: Ptr<c_void>,
    pub replay: Replay,
}

/// A text command stores its label in place of the handle.
#[repr(C)]
#[derive(Clone, Copy)]
union Operand {
    resource: u32,
    label: Ptr<u8>,
}

/// A toolbar scene has one generation and no inline text, so those fields are not stored.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Command {
    rect: Rect,
    operand: Operand,
    font: i32,
    kind: u8,
    paint: u8,
    radius: u8,
    width: u8,
    style: u8,
    align: u8,
    max_lines: u8,
    corners: u8,
}

impl Command {
    fn compact(c: &scene::Command, operand: Operand) -> Self {
        Self {
            rect: c.rect,
            operand,
            font: c.font,
            kind: c.kind,
            paint: c.paint,
            radius: c.radius,
            width: c.width,
            style: c.style,
            align: c.align,
            max_lines: c.max_lines,
            corners: c.corners,
        }
    }

    fn is_text(&self) -> bool {
        self.kind == Kind::TextHandle as u8
    }

    /// A text handle becomes the position of its label, counted from 1.
    fn expand(&self, position: u32) -> scene::Command {
        scene::Command {
            rect: self.rect,
            resource: if self.is_text() {
                position
            } else {
                unsafe { self.operand.resource }
            },
            generation: 1,
            font: self.font,
            text_start: 0,
            text_len: 0,
            kind: self.kind,
            paint: self.paint,
            radius: self.radius,
            width: self.width,
            style: self.style,
            align: self.align,
            max_lines: self.max_lines,
            corners: self.corners,
        }
    }
}

/// Lives behind its commands in the toolbar arena. The toolbar forgets the source before it
/// draws again or closes.
#[repr(C)]
pub struct Receipt {
    pub source: Source,
    reader: Ptr<c_void>,
    dialog: Ptr<c_void>,
    commands: Ptr<Command>,
    title_crc: u32,
    identity: u32,
    selection: i16,
    count: u16,
    orientation: u8,
    reopen_title: bool,
}

#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(size_of::<Command>() == 24 && size_of::<Receipt>() == 36);
    assert!(align_of::<Command>() == 4 && align_of::<Receipt>() == 4);
    assert!(offset_of!(Command, operand) == 8 && offset_of!(Command, font) == 12);
    assert!(offset_of!(Command, kind) == 16 && offset_of!(Command, corners) == 23);
    assert!(offset_of!(Receipt, source) == 0 && offset_of!(Receipt, reader) == 8);
    assert!(offset_of!(Receipt, dialog) == 12 && offset_of!(Receipt, commands) == 16);
    assert!(offset_of!(Receipt, title_crc) == 20 && offset_of!(Receipt, identity) == 24);
    assert!(offset_of!(Receipt, selection) == 28 && offset_of!(Receipt, count) == 30);
    assert!(offset_of!(Receipt, orientation) == 32 && offset_of!(Receipt, reopen_title) == 33);
};

/// The whole command arena. The finished scene starts at `commands`; `end` closes the spare tail.
pub struct Arena {
    pub commands: *mut scene::Command,
    pub count: u16,
    pub end: *mut u8,
}

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub reader: Ptr<c_void>,
    pub actions: Option<&'a Actions>,
    pub dialog: Ptr<c_void>,
    pub replay: Replay,
}

/// What a replay request can do with a stored receipt.
#[derive(Debug, PartialEq, Eq)]
pub enum Admission {
    /// The pending toolbar has already lent its rows.
    Borrowed,
    /// The orientation or the reader's dialog changed.
    Expired,
    /// Rebuild the page and record the toolbar again.
    Current,
}

fn font_identity<P: Ports>(
    ports: &mut P,
    reader: Ptr<c_void>,
    commands: &[scene::Command],
    actions: Option<&Actions>,
    dialog: Ptr<c_void>,
) -> Option<u32> {
    let mut extra = [0; 2];
    let mut count = 0;
    if actions.is_some_and(|a| !a.messages[0].is_null()) {
        extra[count] = ports.action_font();
        count += 1;
    }
    if !dialog.is_null() {
        extra[count] = ports.dialog_font();
        count += 1;
    }
    ports.font_identity(reader, commands, &extra[..count])
}

/// Record actions, toolbar and dialog into one plan. If loading SD glyphs moved the font tables,
/// record once more with pinned fonts. The caller's slot keeps a refused plan until it is dropped.
#[allow(clippy::too_many_arguments)]
pub fn record_overlay<P: Ports, R: Resources>(
    ports: &mut P,
    slot: &mut Option<P::Plan>,
    commands: &[scene::Command],
    resources: &R,
    actions: Option<&Actions>,
    dialog: Ptr<c_void>,
    selection: i32,
    budget: usize,
) -> bool {
    let _metrics = ports.metrics();
    for pinned in [false, true] {
        // Release the first plan before asking for the second one.
        *slot = None;
        *slot = ports.plan(budget);
        let Some(plan) = slot.as_mut() else {
            return false;
        };
        if !(if pinned { ports.pin() } else { ports.scan() }) {
            return false;
        }
        let generation = ports.generation();
        if let Some(actions) = actions.filter(|a| !a.messages[0].is_null()) {
            ports.actions(plan, actions);
        }
        let ready = ports.scene(plan, commands, resources);
        if !dialog.is_null() {
            ports.dialog(plan, dialog, selection);
        }
        if pinned {
            if !ports.end() {
                return false;
            }
        } else {
            let lend = ready && generation == ports.generation();
            match ports.load(lend.then_some(&mut *plan)) {
                Pixels::Resident => {}
                Pixels::Reloaded => continue,
                // Binding the glyphs is allowed to move the tables.
                pixels @ (Pixels::Bound | Pixels::Degraded) => {
                    if pixels == Pixels::Degraded {
                        ports.degraded();
                    }
                    return ports.plan_ready(plan);
                }
                Pixels::Failed => return false,
            }
        }
        return ready && ports.plan_ready(plan) && generation == ports.generation();
    }
    false
}

/// Record the live toolbar, then compact its scene. A refusal leaves the previous receipt to the
/// caller. The arena may already be partly rewritten, so the scene must be built again.
///
/// # Safety
/// As for `Receipt::save`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn prepare<P: Ports, R: Resources>(
    ports: &mut P,
    arena: Arena,
    resources: &R,
    label: impl Fn(u32) -> *const u8,
    request: Request<'_>,
    budget: usize,
    staged: usize,
    image_state: impl FnOnce() -> u32,
) -> Option<(P::Layers, NonNull<Receipt>)> {
    if staged >= budget {
        return None;
    }
    let mut layers = ports.layers()?;
    let selection = if request.dialog.is_null() {
        0
    } else {
        ports.selection(request.dialog)
    };
    let commands = core::slice::from_raw_parts(arena.commands, arena.count.into());
    if !record_overlay(
        ports,
        layers.as_mut(),
        commands,
        resources,
        request.actions,
        request.dialog,
        selection,
        budget - staged,
    ) {
        return None;
    }
    let state = image_state();
    let receipt = Receipt::save(ports, arena, label, request, state)?;
    Some((layers, receipt))
}

impl Receipt {
    /// Compact the scene in place and put the receipt and its transient strings behind it.
    ///
    /// # Safety
    /// The caller owns the arena exclusively. `count` commands are initialized and `end` is in the
    /// same allocation. Labels are terminated, lie outside the arena and outlive the receipt,
    /// except the title, progress and page indicator, which are copied here.
    pub unsafe fn save<P: Ports>(
        ports: &mut P,
        arena: Arena,
        label: impl Fn(u32) -> *const u8,
        request: Request<'_>,
        image_state: u32,
    ) -> Option<NonNull<Self>> {
        #[cfg(all(crust_shipping, target_pointer_width = "64"))]
        crate::require_slot::<Receipt, [u32; 9]>("epub.toolbar.receipt");
        let count = usize::from(arena.count);
        let identity = font_identity(
            ports,
            request.reader,
            core::slice::from_raw_parts(arena.commands, count),
            request.actions,
            request.dialog,
        )?;
        let base = arena.commands.cast::<u8>();
        let records = count * size_of::<Command>();
        if (arena.end.offset_from(base) as usize) < records + size_of::<Self>() {
            return None;
        }
        let entries = base.cast::<Command>();
        let (mut chapter, mut progress, mut indicator) = (None, None, None);
        for i in 0..count {
            // A compact entry never reaches past the original it replaces.
            let c = arena.commands.add(i).read();
            let text = c.kind == Kind::TextHandle as u8;
            let operand = if text {
                Operand {
                    label: Ptr::new(label(c.resource)),
                }
            } else {
                Operand {
                    resource: c.resource,
                }
            };
            let entry = entries.add(i);
            entry.write(Command::compact(&c, operand));
            if !text {
                continue;
            }
            if operand.label.is_null() {
                return None;
            }
            match c.resource {
                handles::TITLE => chapter = Some(entry),
                handles::PROGRESS => progress = Some(entry),
                handles::PAGE => indicator = Some(entry),
                _ => {}
            }
        }
        // Rows and the panel title belong to the toolbar or to flash. The strings can overwrite
        // the end of the original scene, so copy them only after every command was consumed.
        let storage = base.add(records);
        let mut strings = storage.add(size_of::<Self>());
        let mut copy = |entry: *mut Command| {
            let text = CStr::from_ptr((*entry).operand.label.get().cast()).to_bytes_with_nul();
            if text.len() > arena.end.offset_from(strings) as usize {
                return false;
            }
            strings.copy_from_nonoverlapping(text.as_ptr(), text.len());
            (*entry).operand.label = Ptr::new(strings);
            strings = strings.add(text.len());
            true
        };
        for entry in [progress, indicator].into_iter().flatten() {
            if !copy(entry) {
                return None;
            }
        }
        // A title that does not fit is read from the book again and checked by its CRC.
        let mut title_crc = 0;
        let mut reopen_title = false;
        if let Some(entry) = chapter.filter(|&entry| !copy(entry)) {
            reopen_title = true;
            title_crc = crc32(CStr::from_ptr((*entry).operand.label.get().cast()).to_bytes());
            (*entry).operand.label = Ptr::null();
        }
        let item = storage.cast::<Self>();
        let selection = if request.dialog.is_null() {
            0
        } else {
            ports.selection(request.dialog) as i16
        };
        item.write(Self {
            source: Source {
                owner: Ptr::new(item.cast_const().cast()),
                replay: request.replay,
            },
            reader: request.reader,
            dialog: request.dialog,
            commands: Ptr::new(entries),
            title_crc,
            identity: identity ^ image_state,
            selection,
            count: arena.count,
            orientation: ports.orientation(),
            reopen_title,
        });
        NonNull::new(item)
    }

    pub fn reader(&self) -> *const c_void {
        self.reader.get()
    }

    /// `live` means a visitor that needs rows now, not a detached copy.
    pub fn admit<P: Ports>(&self, ports: &mut P, live: bool) -> Admission {
        if live && ports.borrow_pending(&self.source) {
            return Admission::Borrowed;
        }
        if self.orientation != ports.orientation()
            || (!self.dialog.is_null() && ports.popup(self.reader) != self.dialog)
        {
            return Admission::Expired;
        }
        Admission::Current
    }

    /// Expand the commands and record them against the current page, fonts and title.
    ///
    /// # Safety
    /// The arena and all saved labels are still alive, under the render lock.
    pub unsafe fn record<P: Ports>(
        &self,
        ports: &mut P,
        slot: &mut Option<P::Plan>,
        actions: Option<&Actions>,
        budget: usize,
        image_state: u32,
    ) -> bool {
        let count = usize::from(self.count);
        // Expanded commands and the plan share one budget.
        let bytes = count * size_of::<scene::Command>() + HEADER;
        if bytes >= budget {
            return false;
        }
        let Some(mut expanded) = ports.commands(count) else {
            return false;
        };
        let saved = core::slice::from_raw_parts(self.commands.get().cast_const(), count);
        for (position, (out, command)) in (1..).zip(expanded.iter_mut().zip(saved)) {
            *out = command.expand(position);
        }
        let mut record = |ports: &mut P, title: Option<&CStr>| {
            if self.reopen_title && title.map(|t| crc32(t.to_bytes())) != Some(self.title_crc) {
                return false;
            }
            font_identity(ports, self.reader, &expanded, actions, self.dialog)
                .is_some_and(|fonts| fonts ^ image_state == self.identity)
                && record_overlay(
                    ports,
                    slot,
                    &expanded,
                    &Saved {
                        commands: saved,
                        title,
                    },
                    actions,
                    self.dialog,
                    self.selection.into(),
                    budget - bytes,
                )
        };
        if self.reopen_title {
            ports.title(self.reader, record)
        } else {
            record(ports, None)
        }
    }
}

struct Saved<'a> {
    commands: &'a [Command],
    title: Option<&'a CStr>,
}

impl Resources for Saved<'_> {
    fn valid(&self, _: u32, generation: u32) -> bool {
        generation == 1
    }

    fn resolve(&self, command: &scene::Command) -> Option<Leaf<'_>> {
        if command.kind == Kind::Bitmap as u8 {
            return (handles::CONTENTS..=handles::NEXT)
                .contains(&command.resource)
                .then_some(Leaf::Icon);
        }
        if command.kind != Kind::TextHandle as u8 {
            return None;
        }
        let index = command.resource.checked_sub(1)?;
        let label = unsafe { self.commands.get(index as usize)?.operand.label };
        // Only a title that was too long has no saved label.
        if label.is_null() {
            self.title
        } else {
            Some(unsafe { CStr::from_ptr(label.get().cast()) })
        }
        .map(Leaf::Text)
    }
}
