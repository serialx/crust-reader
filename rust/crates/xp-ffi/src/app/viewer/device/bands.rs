use super::*;
use application::{
    epub::{replay_labels, ActionLabels, LabelledSource},
    popup::{over_bands, Place},
};
use composed::Composed;
use core::{cell::Cell, mem};

type Use = list::Use;
type ReplayFn = list::Replay;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Loan {
    pub(super) use_rows: Use,
    pub(super) context: Raw,
    pub(super) detached: Raw,
    repeat: bool,
}
impl Loan {
    pub(super) fn replaying(&self) -> bool {
        self.use_rows.is_some() || !self.detached.is_null()
    }
}
#[repr(C)]
struct Source {
    owner: Raw,
    replay: ReplayFn,
}
const CLEAR: ActionLabels = ActionLabels {
    messages: [ptr::null(); 2],
    progress: [255; 2],
};
// The renderer keeps this address until the next screen, also after the viewer is gone.
struct Blank(#[allow(dead_code)] Source);
unsafe impl Sync for Blank {}
static WHITE: Blank = Blank(Source {
    owner: ptr::null_mut(),
    replay: rows::white,
});
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {
    Uncommitted,
    Image,
    Cover,
    Confirmation,
    White,
    Diagnostic,
}

struct ReplayImage {
    path: abi::Text,
    base: Base,
}

#[repr(C)]
pub(super) struct Record {
    // Replay can synchronously remember labels. Never borrow the whole record mutably.
    labels: Cell<ActionLabels>,
    path: Cell<abi::Text>,
    base: Cell<Base>,
    generation: Cell<u32>,
    diagnostic: Cell<u16>,
    hints: Cell<u8>,
    pub(super) selection: Cell<u8>,
    pub(super) loading: Cell<bool>,
    pending: Cell<bool>,
    // Keeps the former heap block of the viewer, so fixed heap marks do not move.
    _reserved: [MaybeUninit<u32>; 3],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Popup {
    pub(super) message: *const u8,
    pub(super) progress: i16,
    pub(super) kind: u8,
}
pub(super) fn raw<T>(item: &mut T) -> Raw {
    ptr::from_mut(item).cast()
}
use super::diagnostic::confirmation;
impl Record {
    fn image(&self) -> ReplayImage {
        ReplayImage {
            path: self.path.get(),
            base: self.base.get(),
        }
    }
    fn set_image(&self, image: ReplayImage) {
        // The render lock excludes replay and neither store calls out.
        self.base.set(image.base);
        self.path.set(image.path);
    }
    pub(super) unsafe fn init(out: *mut Self) {
        out.write(Self {
            labels: Cell::new(CLEAR),
            path: Cell::new(abi::Text::from_bytes(b"")),
            base: Cell::new(Base::White),
            generation: Cell::new(0),
            diagnostic: Cell::new(0),
            hints: Cell::new(0),
            selection: Cell::new(255),
            loading: Cell::new(false),
            pending: Cell::new(false),
            _reserved: [MaybeUninit::uninit(); 3],
        });
    }
    #[export_name = "xp_viewer_replay"]
    unsafe extern "C" fn replay(
        p: Raw,
        use_rows: Use,
        context: Raw,
        detached: Raw,
        repeat: bool,
    ) -> bool {
        let loan = Loan {
            use_rows,
            context,
            detached,
            repeat,
        };
        let r = &*p.cast::<Self>();
        let image = r.image();
        if image.base == Base::Uncommitted {
            return false;
        }
        if matches!(image.base, Base::Confirmation | Base::White) {
            let mut underlay = Underlay::new(
                image.path.bytes().unwrap_or_default(),
                image.base,
                r.selection.get(),
            );
            if r.loading.get() {
                underlay.popups[0] = Popup {
                    message: tr(STR_LOADING_POPUP).data,
                    progress: i16::MIN,
                    kind: 1,
                };
            }
            return underlay.deliver(loan);
        }
        let source = LabelledSource {
            owner: p,
            root: Self::replay,
            page: Self::bare,
            labels: r.labels.get(),
            remember: Self::remember,
        };
        replay_labels(&source, use_rows, context, detached, repeat)
    }
    unsafe fn remember(p: Raw, labels: &ActionLabels) -> bool {
        (*p.cast::<Self>()).labels.set(*labels);
        true
    }
    unsafe extern "C" fn bare(
        p: Raw,
        use_rows: Use,
        context: Raw,
        detached: Raw,
        repeat: bool,
    ) -> bool {
        let r = &*p.cast::<Self>();
        let image = r.image();
        let loan = Loan {
            use_rows,
            context,
            detached,
            repeat,
        };
        if image.base == Base::Diagnostic {
            return diagnostic::paint(r.diagnostic.get(), r.hints.get(), loan);
        }
        let Ok(mut page) = load(image.path.bytes().unwrap_or_default(), false) else {
            return false;
        };
        if page.generation() != r.generation.get() || !page.hints(r.hints.get(), true) {
            return false;
        }
        rows::image(page.pixels, loan.use_rows, loan.context, loan.detached)
    }
}
pub(super) unsafe fn diagnostic(
    loan: Loan,
    scene: &xp_ui::ffi::SceneView,
    paint: &xp_ui::ffi::Paint,
) -> bool {
    let Some(mut frame) = Composed::scene(scene, paint) else {
        return false;
    };
    if loan.replaying() {
        return frame.lend(None, loan);
    }
    if !frame.show() {
        return false;
    }
    refresh(Refresh::Half);
    true
}

struct Page {
    pixels: pages::Owned,
    gray: bool,
    absolute: bool,
}
impl Page {
    fn own(pixels: pages::Owned, size: &Size) -> Self {
        Self {
            pixels,
            gray: size.gray,
            absolute: size.absolute,
        }
    }
    fn generation(&self) -> u32 {
        self.pixels.generation()
    }
    fn hints(&mut self, hints: u8, mono: bool) -> bool {
        pages::hints(&mut self.pixels, hints, mono)
    }
}
#[inline(never)]
fn load(path: &[u8], cover: bool) -> Result<Page> {
    if bmp(path) {
        return reopen(path);
    }
    let mut size = probe(path, cover)?;
    let mut page = Page::own(pages::empty(&size)?, &size);
    unsafe {
        images::viewer(
            path,
            &mut size,
            ViewerOutput::Packed(page.pixels.decoder(), pages::write),
        )
        .map_err(error)?;
    }
    Ok(page)
}
#[inline(never)]
fn reopen(path: &[u8]) -> Result<Page> {
    let mut file = Bitmap::new();
    let mut size = size();
    let status = unsafe { file.open(path, &mut size, true) };
    if status != 0 {
        return Err(error(status == 3));
    }
    Ok(Page::own(pages::bitmap(&mut file, &size, false)?, &size))
}

#[inline(never)]
fn transfer(page: Option<&Page>) -> bool {
    unsafe {
        let mut slot = MaybeUninit::uninit();
        let image = page.map_or(ptr::null_mut(), |p| p.pixels.raw());
        let Some(mut panel) = passes::install(&mut slot, image) else {
            return false;
        };
        if let Some(p) = page {
            if !p.gray {
                refresh(Refresh::Fast)
            } else if app().epub.query(Query::Inverted) != 0 {
                operation(Kind::GrayBase, Refresh::Half as u8, 0);
            } else {
                operation(
                    if p.absolute {
                        Kind::AbsoluteBase
                    } else {
                        Kind::GrayBase
                    },
                    Refresh::Half as u8,
                    0,
                );
                panel.select(1);
                operation(Kind::CopyLsb, 0, 0);
                panel.select(2);
                operation(Kind::CopyMsb, 0, 0);
                operation(Kind::GrayDisplay, 0, 0);
                panel.select(0);
                operation(Kind::Cleanup, 0, 1);
            }
        } else {
            refresh(Refresh::Half);
            list::xp_native_source_publish(ptr::from_ref(&WHITE).cast());
        }
        true
    }
}

pub(super) struct Underlay<'a> {
    path: &'a [u8],
    base: Base,
    flags: u8,
    popups: [Popup; 2],
    progress: Progress,
}
impl<'a> Underlay<'a> {
    fn new(path: &'a [u8], base: Base, flags: u8) -> Self {
        Self {
            path,
            base,
            flags,
            popups: Default::default(),
            progress: Default::default(),
        }
    }
    #[export_name = "xp_viewer_underlay_replay"]
    unsafe extern "C" fn replay(
        p: Raw,
        use_rows: Use,
        context: Raw,
        detached: Raw,
        repeat: bool,
    ) -> bool {
        (*p.cast::<Self>()).deliver(Loan {
            use_rows,
            context,
            detached,
            repeat,
        })
    }
    fn deliver(&mut self, loan: Loan) -> bool {
        let frame = match self.base {
            Base::Confirmation => confirmation(self.path, self.flags),
            Base::Image | Base::Cover => match load(self.path, self.base == Base::Cover) {
                Err(Error::Shortage) => return false,
                Err(Error::Io) => Composed::over(None),
                Ok(mut page) => {
                    if self.base == Base::Image {
                        if !page.hints(self.flags, true) {
                            return false;
                        }
                    }
                    Composed::over(Some(page.pixels))
                }
            },
            _ => Composed::over(None),
        };
        frame.is_some_and(|f| unsafe { f.lend(Some(&mut self.popups), loan) })
    }
    fn popup(&mut self, message: *const u8, bounds: &mut Rect, percent: i32) -> bool {
        let first = self.popups[0];
        if !message.is_null()
            && first.kind == 1
            && first.message == message
            && first.progress == i16::MIN
            && self.popups[1].kind != 0
        {
            self.popups[0] = mem::take(&mut self.popups[1]);
        }
        let mut status = mem::take(&mut self.progress);
        let source = Source {
            owner: raw(self),
            replay: Self::replay,
        };
        let mut place = [bounds.x, bounds.y, bounds.w, bounds.h].map(i32::from);
        let ok = status.submit(
            || unsafe {
                let source = Place::Lent(ptr::from_ref(&source).cast());
                over_bands(message, &mut place, percent, source) == Some(true)
            },
            release,
        );
        let [x, y, w, h] = place.map(|v| v as i16);
        *bounds = Rect { x, y, w, h };
        self.progress = status;
        ok
    }
}
fn popup(
    out: &mut Option<&mut Underlay<'_>>,
    bounds: &mut Rect,
    id: Option<u16>,
    progress: i32,
) -> bool {
    if let Some(out) = out {
        return out.popup(id.map_or(ptr::null(), |s| tr(s).data), bounds, progress);
    }
    unsafe {
        match id {
            Some(id) => *bounds = app().resources.popup_draw(tr(id)),
            None => app().resources.popup_progress(*bounds, progress),
        }
    }
    true
}
impl Screen {
    pub(super) fn record(&self) -> &Record {
        // SAFETY: Screen initializes the slot before exposure. All later loans, including
        // replay, are shared. The render lock serializes changes through the cells.
        unsafe { &*self.record.get() }
    }
    fn publish(&self, v: &Visit, base: Base) {
        let r = self.record();
        r.set_image(ReplayImage {
            path: v.path.wire(),
            base,
        });
        r.hints.set(v.hints);
        // SAFETY: the locked screen pins the record until leave forgets this source.
        unsafe { list::xp_native_replay_publish(self.record.get().cast(), Record::replay) };
    }
    #[inline(never)]
    fn draw(&self, v: &mut Visit, mut parsed: Option<(&mut Bitmap, &Size)>) -> Result<()> {
        let mut attempt = |file: Option<(&mut Bitmap, &Size)>| -> Result<()> {
            let mut page = if let Some((file, size)) = file {
                Page::own(pages::bitmap(file, size, true)?, size)
            } else {
                load(v.path.bytes(), false)?
            };
            if !page.hints(
                boot::image_hints(&v.model.image),
                app().epub.query(Query::Inverted) != 0,
            ) || !transfer(Some(&page))
            {
                return Err(Error::Shortage);
            }
            v.commit_image();
            let r = self.record();
            r.generation.set(page.generation());
            r.pending.set(false);
            r.selection.set(255);
            r.labels.set(CLEAR);
            self.publish(v, Base::Image);
            Ok(())
        };
        let result = attempt(parsed.as_mut().map(|(file, size)| (&mut **file, *size)));
        if result != Err(Error::Shortage) {
            return result;
        }
        release();
        if let Some((file, _)) = &mut parsed {
            if !file.rewind() {
                return Err(Error::Io);
            }
        }
        attempt(parsed)
    }
    fn fail(&self, v: &mut Visit, id: u16, flags: u8) {
        let ok = diagnostic::paint(id, flags, Loan::default());
        let r = self.record();
        r.diagnostic.set(id);
        r.pending.set(!ok);
        r.hints.set(flags);
        if ok {
            r.labels.set(CLEAR);
            v.hints = flags;
            self.publish(v, Base::Diagnostic);
            v.model.gate.publish(true);
        } else {
            v.model.gate.reject_until_input();
        }
    }
    pub(super) fn retry_error(&self, v: &mut Visit) -> bool {
        let r = self.record();
        if r.pending.get() {
            if !v.model.gate.retry_queued() {
                return false;
            }
            self.fail(v, r.diagnostic.get(), r.hints.get())
        } else {
            self.paint(v, None)
        }
        !v.model.gate.failed()
    }
    fn finish(&self, v: &mut Visit, file: Option<(&mut Bitmap, &Size)>) {
        let bitmap = file.is_some();
        match self.draw(v, file) {
            Ok(()) => {}
            Err(Error::Io) => self.fail(v, STR_FILE_OPEN_FAILED, if bitmap { 1 } else { 2 }),
            Err(Error::Shortage) => {
                v.model.retry.index = v.model.image.selected;
                v.model.retry.current = 1;
                self.record().labels.set(ActionLabels {
                    messages: [tr(STR_LOADING_POPUP).data, ptr::null()],
                    progress: [if bitmap { 50 } else { 20 }, 255],
                });
                if v.displayed < 0 {
                    application::popup::restore_navigation();
                }
            }
        }
    }
    #[inline(never)]
    pub(super) fn paint(&self, v: &mut Visit, mut out: Option<&mut Underlay<'_>>) {
        // Replay must stop borrowing the old image before a sibling can
        // release its path. A recovery publishes the old path again.
        let mut r = self.record().image();
        if r.base == Base::Image {
            r.base = Base::Uncommitted;
        }
        r.path = v.path.wire();
        self.record().set_image(r);
        v.model.retry.committed = 0;
        v.model.gate.publish(true);
        let mut bounds = Rect::default();
        let hold = |v: &mut Visit| {
            v.model.retry.index = v.model.image.selected;
            v.model.retry.current = 1;
        };
        if !popup(&mut out, &mut bounds, Some(STR_LOADING_POPUP), 0)
            || !popup(&mut out, &mut bounds, None, 20)
        {
            return hold(v);
        }
        if !bmp(v.path.bytes()) {
            return self.finish(v, None);
        }
        let mut file = Bitmap::new();
        let mut size = size();
        match unsafe { file.open(v.path.bytes(), &mut size, false) } {
            0 => {
                if !popup(&mut out, &mut bounds, None, 50) {
                    return hold(v);
                }
                self.finish(v, Some((&mut file, &size)));
            }
            1 => self.fail(v, STR_FILE_OPEN_FAILED, 0),
            _ => self.fail(v, STR_INVALID_BMP_FILE, 0),
        }
    }
    pub(super) fn select(&self, v: &mut Visit, restore: bool) {
        v.sibling(
            restore,
            overlay(),
            |v, previous| {
                let mut out = previous.map(|(name, hints)| Underlay::new(name, Base::Image, hints));
                self.log(b"Entering activity: BmpViewer");
                self.paint(v, out.as_mut());
                out.is_some_and(|o| o.progress.presented)
            },
            |v| {
                let _ = self.draw(v, None);
            },
        );
        if v.model.retry.committed != 0 && v.model.retry.current != 0 {
            self.publish(v, Base::Image)
        }
    }
    pub(super) fn leave(&self) {
        if !transfer(None) {
            release();
            transfer(None);
        }
        unsafe {
            list::xp_native_source_forget(self.record.get().cast());
        }
    }
    #[inline(never)]
    pub(super) fn save_bands(&self, v: &mut Visit, selection: u8) {
        let r = self.record();
        r.selection.set(selection);
        let base = if selection <= 1 {
            Base::Confirmation
        } else {
            Base::White
        };
        // The path cannot change during a save and repaint of the same visit.
        let path = unsafe { v.path.wire().bytes().unwrap_or_default() };
        let mut out = Underlay::new(path, base, selection);
        let mut bounds = Rect::default();
        if !out.popup(tr(STR_LOADING_POPUP).data, &mut bounds, 0) {
            v.model.retry.cover = 1;
            self.publish(v, base);
            return;
        }
        let Some(cover) = Cover::for_image(path, overlay()) else {
            return;
        };
        r.loading.set(true);
        let result = cover.write(path, true, &mut Writer);
        if result == Err(Error::Shortage) {
            v.model.retry.cover = 1;
            let restored = if selection <= 1 {
                confirmation(path, selection).is_some_and(|mut frame| {
                    let ok = unsafe { frame.show() };
                    if ok {
                        refresh(Refresh::Fast)
                    }
                    ok
                })
            } else {
                transfer(None)
            };
            r.loading.set(!restored);
            self.publish(v, base);
            return;
        }
        if result.is_ok() && cover == Cover::Convert {
            out.base = Base::Cover;
            out.popups[0] = Popup::default();
        }
        out.popup(
            tr(if result.is_ok() {
                STR_DONE
            } else {
                STR_FAILED_LOWER
            })
            .data,
            &mut bounds,
            0,
        );
        unsafe {
            (app().runtime.delay_ms)(1000);
        }
        self.log(b"Entering activity: BmpViewer");
        v.enter(&&Card::default(), overlay());
        self.paint(v, Some(&mut out));
    }
}
