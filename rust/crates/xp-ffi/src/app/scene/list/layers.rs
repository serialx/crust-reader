//! Popup layers above a recorded list, and the description of a completed picture.
//!
//! This part owns no font, panel or renderer. `Ports` supplies them, so the host
//! checks run the same text as the device. The caller holds the render lock.
extern crate alloc;
use crate::app::stable_owner::allocate;
use alloc::boxed::Box;
use core::{ffi::c_void, mem::size_of, ptr};

pub(in crate::app) type Raw = *const c_void;
pub(super) const ROWS: usize = 80;
/// The list, the popups and their array share one budget.
pub(in crate::app) const BUDGET: usize = 24 * 1024;
pub(super) const SEED: u32 = 2166136261;
/// A label without a progress bar.
pub(in crate::app) const NO_BAR: i16 = i16::MIN;
const LAYERS: usize = 2;
const POPUP_WINDOW: u8 = 5;

/// Why no picture was shown or lent. A refused block is always `Memory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Refusal {
    /// A block, the plan budget, a font load or a complete recording was refused.
    Memory,
    /// The font table, the panel polarity or the render target changed.
    Stale,
    /// The complete recording is not the picture of the receipt.
    Changed,
    /// The popup does not fit on the present layers.
    Request,
    /// The panel or a band refused.
    Display,
}

/// One popup of a completed picture. A label is a flash string.
#[derive(Clone, Copy)]
pub(in crate::app) enum Entry {
    Message(*const u8, i16),
    /// The live widget and the painted selection.
    Options(Raw, i16),
    /// The copied texts of a widget that may be gone.
    Saved(Raw, i16),
}

pub(in crate::app) enum Request<'a> {
    Message(*const u8),
    Options(Raw, i16),
    Progress(&'a [i32; 4], i32),
}

/// The last completed picture. Only a completed update changes it.
#[derive(Clone, Copy, Default)]
pub(in crate::app) struct Receipt {
    pub(in crate::app) digest: u32,
    popup_digest: u32,
    pub(in crate::app) commands: u16,
    // A refused item or glyph shortened the shown picture, so a complete recording
    // of the same source can differ from it.
    partial: bool,
    pub(super) windows: bool,
    popups: [Option<Entry>; LAYERS],
}

impl Receipt {
    pub(in crate::app) fn count(&self) -> usize {
        self.popups.iter().take_while(|p| p.is_some()).count()
    }

    /// Glyphs or items were missing. Cuts measured for this picture are not valid.
    pub(in crate::app) fn partial(&self) -> bool {
        self.partial
    }

    /// The same list without the popups above it.
    pub(in crate::app) fn without_popups(mut self) -> Self {
        self.popups = [None; LAYERS];
        self.popup_digest = 0;
        self
    }

    /// An option dialog lies above the list. Its texts belong to the screen.
    pub(in crate::app) fn has_options(&self) -> bool {
        let mut popups = self.popups.iter().flatten();
        popups.any(|p| !matches!(p, Entry::Message(..)))
    }

    /// Copy the live options, so that the picture can outlive its widgets.
    /// A refused copy returns no receipt, because half of one cannot be replayed.
    pub(in crate::app) fn keep<S: Saved>(
        mut self,
        mut save: impl FnMut(Raw) -> Option<S>,
    ) -> Result<Kept<S>, Refusal> {
        let mut saved = [None, None];
        for (popup, copy) in self.popups.iter_mut().zip(&mut saved) {
            if let Some(Entry::Options(widget, selection)) = *popup {
                let owner = copy.insert(save(widget).ok_or(Refusal::Memory)?);
                *popup = Some(Entry::Saved(owner.raw(), selection));
            }
        }
        Ok(Kept {
            receipt: self,
            _saved: saved,
        })
    }

    /// The layer that a request changes, and its new content.
    fn propose<P: Ports>(
        &self,
        count: usize,
        request: &Request<'_>,
        ports: &mut P,
    ) -> Result<(usize, Entry), Refusal> {
        let last = count.checked_sub(1);
        let (index, next) = match *request {
            Request::Message(text) => (count, Entry::Message(text, NO_BAR)),
            Request::Options(widget, selection) => {
                // A repaint of the same widget replaces its own layer.
                let same = last.filter(|&i| {
                    matches!(self.popups[i], Some(Entry::Options(old, _)) if ptr::eq(old, widget))
                });
                (same.unwrap_or(count), Entry::Options(widget, selection))
            }
            Request::Progress(bounds, value) => {
                let index = last.ok_or(Refusal::Request)?;
                let Some(Entry::Message(text, old)) = self.popups[index] else {
                    return Err(Refusal::Request);
                };
                let value = i16::try_from(value).map_err(|_| Refusal::Request)?;
                if value == NO_BAR || value < old || unsafe { ports.bounds(text) } != *bounds {
                    return Err(Refusal::Request);
                }
                (index, Entry::Message(text, value))
            }
        };
        if index < LAYERS {
            Ok((index, next))
        } else {
            Err(Refusal::Request)
        }
    }
}

/// A popup that is recorded above the list and not yet on the panel.
pub(super) struct Raised {
    next: Entry,
    /// It takes the place of the popup that is on the panel.
    replaced: bool,
}

/// The owner of copied option texts. Its drop releases them.
pub(in crate::app) trait Saved {
    fn raw(&self) -> Raw;
}

/// A receipt that owns the option texts its entries name.
pub(in crate::app) struct Kept<S> {
    pub(in crate::app) receipt: Receipt,
    _saved: [Option<S>; LAYERS],
}

pub(in crate::app) trait Plan {
    fn bytes(&self) -> usize;
    fn signature(&self, seed: u32) -> u32;
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) height: usize,
    pub(super) stride: usize,
    /// The first transferred band is at the top.
    pub(super) forward: bool,
}

impl Panel {
    /// The bands in transfer order.
    pub(super) fn bands(self) -> impl Iterator<Item = (usize, usize)> {
        let count = self.height.div_ceil(ROWS);
        (0..count).map(move |i| {
            let y = if self.forward { i } else { count - i - 1 } * ROWS;
            (y, ROWS.min(self.height - y))
        })
    }
}

/// The rows, fonts and panel of one update.
pub(super) trait Ports {
    type Plan: Plan;
    fn panel(&self) -> Panel;
    /// This panel compares pixels. The others compare the recorded operations.
    fn pixels(&self) -> bool;
    /// This panel and orientation can refresh a column window.
    fn windowed(&self) -> bool;
    fn strip(&self) -> *mut u8;
    /// Fill the rows with the page below the list, if there is one.
    unsafe fn below(&self, _out: *mut u8, _first: usize, _rows: usize) -> bool {
        true
    }
    unsafe fn replay(&self, plan: &Self::Plan, out: *mut u8, first: usize, rows: usize) -> bool;
    /// Record one popup. `partial` tells that a glyph was not available.
    unsafe fn record(
        &mut self,
        entry: &Entry,
        budget: usize,
        partial: &mut bool,
    ) -> Result<Self::Plan, Refusal>;
    unsafe fn bounds(&mut self, message: *const u8) -> [i32; 4];
    /// Lend `source` to the panel until `detach`.
    unsafe fn install(&mut self, source: *mut Frame<Self>) -> Result<(), Refusal>
    where
        Self: Sized;
    unsafe fn detach(&mut self);
    /// Compare the columns of `plan` with the last picture of `screen`.
    unsafe fn window(&mut self, screen: u8, plan: &Self::Plan, seed: u32);
    /// The picture is new for this window. Transfer it completely.
    fn forget_window(&mut self);
    /// Touch input may use the hit table of the recorded widget.
    unsafe fn geometry(&mut self, widget: Raw);
    unsafe fn flash(&self, message: *const u8) -> bool;
}

// An array of plan owners with its element count, as C++ allocated it.
#[repr(C)]
pub(in crate::app) struct Slots<P, const N: usize> {
    _count: usize,
    plans: [Option<P>; N],
}
pub(in crate::app) enum Plans<P> {
    None,
    One(Box<Slots<P, 1>>),
    Two(Box<Slots<P, 2>>),
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    type Owner = Box<u32>;
    assert!(size_of::<Slots<Owner, 1>>() == 8 && size_of::<Slots<Owner, 2>>() == 12);
    assert!(size_of::<Plans<Owner>>() == 8 && size_of::<Receipt>() == 28);
};

impl<P> Plans<P> {
    pub(in crate::app) fn slots(&self) -> &[Option<P>] {
        match self {
            Self::None => &[],
            Self::One(s) => &s.plans,
            Self::Two(s) => &s.plans,
        }
    }
    pub(in crate::app) fn slots_mut(&mut self) -> &mut [Option<P>] {
        match self {
            Self::None => &mut [],
            Self::One(s) => &mut s.plans,
            Self::Two(s) => &mut s.plans,
        }
    }
    /// A refusal keeps the present array and its plans.
    unsafe fn reserve(&mut self, count: usize) -> Result<(), Refusal> {
        if self.slots().len() >= count {
            return Ok(());
        }
        *self = if count == 1 {
            Self::One(
                allocate(|p: *mut Slots<P, 1>| {
                    p.write(Slots {
                        _count: 1,
                        plans: [None],
                    });
                })
                .ok_or(Refusal::Memory)?,
            )
        } else {
            let mut new = allocate(|p: *mut Slots<P, 2>| {
                p.write(Slots {
                    _count: 2,
                    plans: [None, None],
                });
            })
            .ok_or(Refusal::Memory)?;
            new.plans[0] = self.slots_mut().first_mut().and_then(Option::take);
            Self::Two(new)
        };
        Ok(())
    }
}

impl<P: Plan> Plans<P> {
    #[inline(always)]
    fn bytes(&self) -> usize {
        // Keep this query a leaf during detached replay. A slot under
        // replacement still owns its array entry but has no plan yet.
        let plan = |slot: &Option<P>| slot.as_ref().map_or(0, Plan::bytes);
        match self {
            Self::None => 0,
            Self::One(one) => array_bytes::<P>(1) + plan(&one.plans[0]),
            Self::Two(two) => array_bytes::<P>(2) + plan(&two.plans[0]) + plan(&two.plans[1]),
        }
    }

    /// Keep the old array until its replacement fits. Release only the plan
    /// being replaced, then return the budget for its successor.
    pub(in crate::app) fn replace(&mut self, index: usize, below: usize) -> Result<usize, Refusal> {
        if index >= LAYERS {
            return Err(Refusal::Memory);
        }
        if self.slots().len() <= index {
            if below + self.bytes() + array_bytes::<P>(index + 1) > BUDGET {
                return Err(Refusal::Memory);
            }
            // SAFETY: reserve initializes the new array before publishing it.
            unsafe {
                self.reserve(index + 1)?;
            }
        }
        self.slots_mut()[index] = None;
        BUDGET
            .checked_sub(below + self.bytes())
            .filter(|bytes| *bytes != 0)
            .ok_or(Refusal::Memory)
    }
}

/// The heap header, the element count and the owners also cost heap.
const fn array_bytes<P>(slots: usize) -> usize {
    8 + size_of::<usize>() + slots * size_of::<Option<P>>()
}

/// A recorded list and the popups above it. The plans own what a replay needs.
pub(super) struct Stack<P> {
    pub(super) list: P,
    plans: Plans<P>,
    count: u8,
    /// The scene is drawn in white on black.
    pub(super) invert: bool,
    /// The part of the budget that a page below the list already holds.
    pub(super) underlay: u16,
}

impl<P: Plan> Stack<P> {
    pub(super) fn new(list: P, invert: bool, underlay: u16) -> Self {
        Self {
            list,
            plans: Plans::None,
            count: 0,
            invert,
            underlay,
        }
    }

    #[inline(always)]
    pub(super) fn bytes(&self) -> usize {
        usize::from(self.underlay) + self.list.bytes() + self.plans.bytes()
    }

    pub(super) fn recorded(list: P, plans: Plans<P>) -> Self {
        let count = plans.slots().len() as u8;
        Self {
            list,
            plans,
            count,
            invert: false,
            underlay: 0,
        }
    }

    fn popups(&self) -> impl Iterator<Item = Option<&P>> {
        self.plans
            .slots()
            .iter()
            .take(self.count.into())
            .map(Option::as_ref)
    }

    /// Paint the list, then each popup in its order.
    #[inline(always)]
    pub(super) unsafe fn paint(
        &self,
        panel: Panel,
        out: *mut u8,
        first: usize,
        rows: usize,
        below: impl FnOnce(*mut u8, usize, usize) -> bool,
        replay: impl Fn(&P, *mut u8, usize, usize) -> bool,
    ) -> bool {
        if out.is_null() || rows == 0 || rows > panel.height || first > panel.height - rows {
            return false;
        }
        if !below(out, first, rows)
            || !replay(&self.list, out, first, rows)
            || !self
                .popups()
                .all(|plan| plan.is_some_and(|p| replay(p, out, first, rows)))
        {
            return false;
        }
        if self.invert {
            invert(out, rows * panel.stride);
        }
        true
    }
}

pub(in crate::app) unsafe fn invert(bytes: *mut u8, count: usize) {
    for byte in core::slice::from_raw_parts_mut(bytes, count) {
        *byte = !*byte;
    }
}

/// Order-dependent digest of transferred rows. A frame that differs in one word
/// always gives another value.
pub(super) fn digest(mut value: u32, pixels: &[u8]) -> u32 {
    let mut step = |word: u32| value = (value.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B1);
    let mut words = pixels.chunks_exact(4);
    for word in &mut words {
        step(u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
    }
    for &byte in words.remainder() {
        step(byte.into());
    }
    value
}

/// What the panel has read since the last installation.
#[derive(Clone, Copy, Default)]
struct Meter {
    calls: u16,
    completed: u16,
    digest: u32,
    operations: bool,
}

/// One update: the stack, its panel and what the panel has read.
pub(super) struct Frame<P: Ports> {
    pub(super) ports: P,
    pub(super) stack: Stack<P::Plan>,
    meter: Meter,
    /// The popup count of the last picture that matched its receipt.
    checked: Option<u8>,
    /// The popups of the receipt are not recorded yet.
    deferred: bool,
    /// A refused item or glyph shortened a recording. The picture is usable, but
    /// a mismatch does not prove that the source changed.
    partial: bool,
    installed: bool,
    pub(super) wire_inverted: bool,
}

impl<P: Ports> Frame<P> {
    pub(super) fn new(ports: P, stack: Stack<P::Plan>, wire_inverted: bool, partial: bool) -> Self {
        Self {
            ports,
            stack,
            meter: Meter::default(),
            checked: None,
            deferred: false,
            partial,
            installed: false,
            wire_inverted,
        }
    }

    pub(super) unsafe fn paint(&self, out: *mut u8, first: usize, rows: usize) -> bool {
        self.stack.paint(
            self.ports.panel(),
            out,
            first,
            rows,
            |out, y, n| self.ports.below(out, y, n),
            |plan, out, y, n| self.ports.replay(plan, out, y, n),
        )
    }

    unsafe fn first_band(&self) -> bool {
        self.ports
            .panel()
            .bands()
            .next()
            .is_some_and(|(y, n)| self.paint(self.ports.strip(), y, n))
    }

    /// The digest of the operations, if this panel uses it. A checked list lends
    /// its stored digest to a new popup.
    fn signature(&self, receipt: Option<&Receipt>) -> Option<u32> {
        if self.ports.pixels() {
            return None;
        }
        let stored = receipt
            .filter(|_| self.stack.count != 0 && self.checked == Some(0))
            .map(|r| r.digest);
        let list = stored.unwrap_or_else(|| {
            self.stack
                .list
                .signature(SEED ^ u32::from(self.stack.invert))
        });
        self.stack
            .popups()
            .try_fold(list, |seed, plan| Some(plan?.signature(seed)))
    }

    /// Compare the present stack with a stored digest.
    unsafe fn check(&mut self, expected: u32, receipt: &Receipt) -> Result<(), Refusal> {
        let value = match self.signature(Some(receipt)) {
            Some(value) => value,
            None => {
                let panel = self.ports.panel();
                let strip = self.ports.strip();
                let mut value = 0;
                for (y, n) in panel.bands() {
                    if !self.paint(strip, y, n) {
                        return Err(Refusal::Display);
                    }
                    value = digest(value, core::slice::from_raw_parts(strip, n * panel.stride));
                }
                value
            }
        };
        if value != expected {
            return Err(if self.partial || receipt.partial {
                Refusal::Memory
            } else {
                Refusal::Changed
            });
        }
        self.checked = Some(self.stack.count);
        Ok(())
    }

    /// Accept the recorded list only if it is the picture below the popups.
    /// The popups follow when rows are read, because a request can replace them.
    pub(super) unsafe fn reproduce(&mut self, receipt: &Receipt) -> Result<(), Refusal> {
        self.check(receipt.digest, receipt)?;
        self.deferred = true;
        Ok(())
    }

    /// The plan signature that a panel with a digest of pixels can use as a short check.
    pub(super) fn plan_signature(&self) -> u32 {
        if self.ports.pixels() {
            self.stack
                .list
                .signature(SEED ^ u32::from(self.stack.invert))
        } else {
            0
        }
    }

    /// Accept a list with the plan signature of the shown one, or compare its pixels.
    /// Only the full check allows a window for the popup above it.
    pub(super) unsafe fn recognize(
        &mut self,
        receipt: &Receipt,
        signature: u32,
    ) -> Result<(), Refusal> {
        if signature == 0 || signature != self.plan_signature() {
            return self.reproduce(receipt);
        }
        self.deferred = true;
        Ok(())
    }

    /// Record one popup in its own plan. A refusal keeps the plans below it.
    #[inline(never)]
    unsafe fn capture(&mut self, index: usize, entry: &Entry) -> Result<(), Refusal> {
        if self.checked.is_some_and(|count| usize::from(count) > index) {
            self.checked = None;
        }
        let stack = &mut self.stack;
        let budget = stack
            .plans
            .replace(index, stack.list.bytes() + usize::from(stack.underlay))?;
        let plan = self.ports.record(entry, budget, &mut self.partial)?;
        self.stack.plans.slots_mut()[index] = Some(plan);
        Ok(())
    }

    /// Record the popups of the receipt and check the picture with them.
    #[inline(never)]
    pub(super) unsafe fn restore(
        &mut self,
        receipt: &Receipt,
        publish: bool,
    ) -> Result<(), Refusal> {
        self.deferred = false;
        while let Some(Some(entry)) = receipt.popups.get(usize::from(self.stack.count)) {
            self.capture(self.stack.count.into(), entry)?;
            self.stack.count += 1;
        }
        if publish && self.stack.count != 0 {
            self.check(receipt.popup_digest, receipt)?;
        }
        Ok(())
    }

    /// Paint rows for a visitor. The first read records the stored popups.
    pub(super) unsafe fn read(
        &mut self,
        receipt: &Receipt,
        publish: bool,
        out: *mut u8,
        first: usize,
        rows: usize,
    ) -> Result<(), Refusal> {
        if self.deferred {
            self.restore(receipt, publish)?;
        }
        if self.paint(out, first, rows) {
            Ok(())
        } else {
            Err(Refusal::Display)
        }
    }

    /// Lend the first band and the feed to the panel.
    unsafe fn install(&mut self, receipt: Option<&Receipt>) -> Result<(), Refusal> {
        if !self.first_band() {
            return Err(Refusal::Display);
        }
        self.meter = Meter::default();
        let source = ptr::from_mut(self);
        (*source).ports.install(source)?;
        self.installed = true;
        let signature = self.signature(receipt);
        self.meter.operations = signature.is_some();
        self.meter.digest = signature.unwrap_or(0);
        Ok(())
    }

    /// Show the list and describe the completed picture. No result means that the
    /// panel did not take every row, so nothing may name this picture.
    #[inline(never)]
    pub(super) unsafe fn show(
        &mut self,
        commands: u16,
        windows: Option<u8>,
        refresh: impl FnOnce(),
    ) -> Result<Option<Receipt>, Refusal> {
        let receipt = self.begin(commands, windows, true)?;
        refresh();
        let (receipt, complete) = self.end(receipt);
        Ok(complete.then_some(receipt))
    }

    /// Lend the list to the panel. The caller refreshes, calls `end` and detaches.
    /// `popups` lets the popups above this list use a window too.
    pub(super) unsafe fn begin(
        &mut self,
        commands: u16,
        windows: Option<u8>,
        popups: bool,
    ) -> Result<Receipt, Refusal> {
        self.install(None)?;
        let mut receipt = Receipt {
            commands,
            ..Receipt::default()
        };
        if let Some(screen) = windows.filter(|_| self.ports.windowed()) {
            receipt.windows = popups;
            let seed = self.seed(0);
            self.ports.window(screen, &self.stack.list, seed);
        }
        Ok(receipt)
    }

    /// The receipt of the shown list, and whether the panel took every row.
    pub(super) fn end(&self, mut receipt: Receipt) -> (Receipt, bool) {
        receipt.digest = self.meter.digest;
        receipt.partial = self.partial;
        (receipt, self.completed())
    }

    fn seed(&self, underlay: u32) -> u32 {
        SEED ^ underlay ^ u32::from(self.wire_inverted != self.stack.invert)
    }

    fn completed(&self) -> bool {
        usize::from(self.meter.completed) == self.ports.panel().height
    }

    /// The plan reads a sample that has changed since the installation.
    pub(super) unsafe fn renew(&mut self) -> bool {
        if self.meter.operations {
            self.meter.digest = self.signature(None).unwrap_or(0);
        }
        self.first_band()
    }

    /// Glyphs or items are missing in the recorded list.
    pub(super) fn is_partial(&self) -> bool {
        self.partial
    }

    pub(super) fn bands(&self) -> u16 {
        self.meter.calls
    }

    /// Record one more popup, or the next state of the top one, for `submit`.
    #[inline(never)]
    pub(super) unsafe fn raise(
        &mut self,
        receipt: &Receipt,
        request: &Request<'_>,
        publish: bool,
    ) -> Result<Raised, Refusal> {
        let count = if self.deferred {
            receipt.count()
        } else {
            self.stack.count.into()
        };
        let (index, next) = receipt.propose(count, request, &mut self.ports)?;
        if self.deferred {
            if index == 0 {
                // Only the checked list stays below a replaced single popup.
                self.deferred = false;
            } else {
                self.restore(receipt, publish)?;
            }
        }
        self.capture(index, &next)?;
        self.stack.count = index as u8 + 1;
        Ok(Raised {
            next,
            replaced: index != count,
        })
    }

    /// Show the popup that `raise` recorded. True means that the receipt describes
    /// the new picture. A refusal never changes the receipt.
    #[inline(never)]
    pub(super) unsafe fn submit(
        &mut self,
        receipt: &mut Receipt,
        raised: &Raised,
        refresh: impl FnOnce(),
    ) -> Result<bool, Refusal> {
        let Raised { next, replaced } = *raised;
        let index = usize::from(self.stack.count) - 1;
        self.install(Some(receipt))?;
        if receipt.windows && self.ports.windowed() && index == 0 && self.checked == Some(0) {
            let seed = self.seed(receipt.digest);
            if let Some(plan) = &self.stack.plans.slots()[0] {
                self.ports.window(POPUP_WINDOW, plan, seed);
            }
        }
        if !replaced {
            self.ports.forget_window();
        }
        if let Entry::Options(widget, _) = next {
            self.ports.geometry(widget);
        }
        refresh();
        // A partial transfer or a label in RAM must not outlive this update.
        let lasting = match next {
            Entry::Message(text, _) => self.ports.flash(text),
            _ => true,
        };
        if !self.completed() || !lasting {
            return Ok(false);
        }
        receipt.partial |= self.partial;
        receipt.popups[index] = Some(next);
        receipt.popup_digest = self.meter.digest;
        Ok(true)
    }

    /// Fill the band that the panel asks for. False refuses the transfer.
    pub(super) unsafe fn feed(&mut self, dest: *mut u8, first: usize, rows: usize) -> bool {
        let panel = self.ports.panel();
        if dest != self.ports.strip()
            || !(1..=ROWS).contains(&rows)
            || first + rows > panel.height
            || if self.meter.calls == 0 {
                // This band was painted before the installation.
                panel.bands().next() != Some((first, rows))
            } else {
                !self.paint(dest, first, rows)
            }
        {
            return false;
        }
        let bytes = rows * panel.stride;
        let offset = if panel.forward {
            first
        } else {
            panel.height - first - rows
        };
        if offset == usize::from(self.meter.completed) {
            if !self.meter.operations {
                self.meter.digest =
                    digest(self.meter.digest, core::slice::from_raw_parts(dest, bytes));
            }
            self.meter.completed += rows as u16;
        }
        if self.wire_inverted {
            invert(dest, bytes);
        }
        self.meter.calls += 1;
        true
    }

    /// The ports and the picture of an update that is not on the panel.
    pub(super) fn into_parts(self) -> (P, Stack<P::Plan>) {
        (self.ports, self.stack)
    }

    /// End the loan of the panel.
    pub(super) unsafe fn detach(&mut self) {
        if core::mem::take(&mut self.installed) {
            self.ports.detach();
        }
    }
}

/// A picture without popups keeps the digest around its progress window in the
/// unused popup digest. Zero means that no window was described.
impl Receipt {
    pub(in crate::app) fn outside(&self) -> u32 {
        if self.count() == 0 {
            self.popup_digest
        } else {
            0
        }
    }
    pub(super) fn set_outside(&mut self, value: u32) {
        self.popup_digest = value;
    }
}
