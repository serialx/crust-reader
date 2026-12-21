use super::*;
use application::{
    popup::xp_native_popup_band,
    scene::{self, SimpleScreen},
};
use core::mem;

type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
type ReplayFn = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Loan {
    use_rows: Use,
    context: Raw,
    detached: Raw,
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
#[repr(C)]
#[derive(Clone, Copy)]
struct Labels {
    messages: [*const u8; 2],
    progress: [u8; 2],
}
const CLEAR: Labels = Labels {
    messages: [ptr::null(); 2],
    progress: [255; 2],
};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {
    Uncommitted,
    Image,
    Cover,
    Confirmation,
    White,
    Diagnostic,
}

#[repr(C)]
pub(super) struct Record {
    // This prefix is viewer::Source. Only the renderer's Remember callback
    // writes labels, including during synchronous nested replay.
    source: Source,
    bare: ReplayFn,
    labels: UnsafeCell<Labels>,
    path: abi::Text,
    base: Base,
    generation: u32,
    diagnostic: u16,
    hints: u8,
    pub(super) selection: u8,
    pub(super) loading: bool,
    pending: bool,
}
#[repr(C)]
struct ActionLoan {
    record: Raw,
    loan: Loan,
}
#[repr(C)]
struct Replay {
    loan: Loan,
    page: Raw,
    confirmation: Raw,
    popups: *mut Popup,
}
#[repr(C)]
struct Image {
    page: Raw,
    rows: unsafe extern "C" fn(&xp_core::image::frame::Target, i32, i32, i32, i32, *const u8, u8),
    hints: u8,
    mono: bool,
    mask: bool,
}
#[repr(C)]
struct Install {
    frame: Raw,
    page: Raw,
}
#[repr(C)]
struct Diagnostic {
    loan: Loan,
    scene: *const xp_ui::ffi::SceneView,
    paint: *const xp_ui::ffi::Paint,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Popup {
    message: *const u8,
    progress: i16,
    kind: u8,
}
extern "C" {
    fn xp_native_reader_source(owner: Raw, operation: u8) -> bool;
    fn xp_native_dialog_begin(
        layout: *mut xp_ui::utility::Layout,
        object: Raw,
        selection: u8,
    ) -> *const c_void;
}
#[repr(usize)]
enum Prepare {
    Capture,
    Install,
    Bw,
    Lsb,
    Msb,
    Detach,
    Bare,
    Underlay,
    Diagnostic,
    Show,
    Drop,
}
unsafe fn prepare(op: Prepare, args: Raw) -> bool {
    !scene::xp_native_simple_band_prepare(
        SimpleScreen::Viewer,
        ptr::null(),
        op as usize,
        ptr::null(),
        ptr::null(),
        args,
    )
    .is_null()
}
fn raw<T>(item: &mut T) -> Raw {
    ptr::from_mut(item).cast()
}
fn confirmation(path: &[u8], selection: u8) -> Raw {
    unsafe {
        xp_native_dialog_begin(
            ptr::null_mut(),
            split(path).1.as_ptr().cast_mut().cast(),
            selection,
        )
        .cast_mut()
    }
}
impl Record {
    pub(super) unsafe fn init(out: *mut Self) {
        out.write(Self {
            source: Source {
                owner: ptr::null_mut(),
                replay: Self::replay,
            },
            bare: Self::bare,
            labels: UnsafeCell::new(CLEAR),
            path: abi::Text::from_bytes(b""),
            base: Base::White,
            generation: 0,
            diagnostic: 0,
            hints: 0,
            selection: 255,
            loading: false,
            pending: false,
        });
    }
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
        if r.base == Base::Uncommitted {
            return false;
        }
        if matches!(r.base, Base::Confirmation | Base::White) {
            let mut underlay =
                Underlay::new(r.path.bytes().unwrap_or_default(), r.base, r.selection);
            if r.loading {
                underlay.popups[0] = Popup {
                    message: tr(STR_LOADING_POPUP).data,
                    progress: i16::MIN,
                    kind: 1,
                };
            }
            return underlay.deliver(loan);
        }
        xp_native_reader_source(raw(&mut ActionLoan { record: p, loan }), 7)
    }
    unsafe extern "C" fn bare(
        p: Raw,
        use_rows: Use,
        context: Raw,
        detached: Raw,
        repeat: bool,
    ) -> bool {
        let r = &*p.cast::<Self>();
        let loan = Loan {
            use_rows,
            context,
            detached,
            repeat,
        };
        if r.base == Base::Diagnostic {
            return diagnostic::paint(r.diagnostic, r.hints, loan);
        }
        let Ok(mut page) = load(r.path.bytes().unwrap_or_default(), false) else {
            return false;
        };
        if page.generation() != r.generation || !page.hints(r.hints, true) {
            return false;
        }
        prepare(
            Prepare::Bare,
            raw(&mut Replay {
                loan,
                page: page.take(),
                confirmation: ptr::null_mut(),
                popups: ptr::null_mut(),
            }),
        )
    }
}
pub(super) unsafe fn diagnostic(
    loan: Loan,
    scene: &xp_ui::ffi::SceneView,
    paint: &xp_ui::ffi::Paint,
) -> bool {
    let mut d = Diagnostic { loan, scene, paint };
    if !prepare(Prepare::Diagnostic, raw(&mut d)) {
        return false;
    }
    if !loan.replaying() {
        refresh(Refresh::Half);
        prepare(Prepare::Drop, d.loan.context);
    }
    true
}

struct Page {
    pixels: Raw,
    gray: bool,
    absolute: bool,
}
impl Drop for Page {
    fn drop(&mut self) {
        if !self.pixels.is_null() {
            unsafe { (io().release.unwrap())(self.pixels) }
        }
    }
}
impl Page {
    fn allocate(bitmap: Raw, size: &Size, enable: bool) -> Result<Self> {
        let mut shortage = false;
        let pixels = unsafe { (io().pack.unwrap())(bitmap, size, enable, &mut shortage) };
        if pixels.is_null() {
            return Err(error(shortage));
        }
        Ok(Self {
            pixels,
            gray: size.gray,
            absolute: size.absolute,
        })
    }
    fn generation(&self) -> u32 {
        unsafe { (io().generation.unwrap())(self.pixels) }
    }
    fn take(&mut self) -> Raw {
        mem::replace(&mut self.pixels, ptr::null_mut())
    }
    fn hints(&mut self, hints: u8, mono: bool) -> bool {
        unsafe {
            prepare(
                Prepare::Capture,
                raw(&mut Image {
                    page: self.pixels,
                    rows: crate::image::xp_viewer_packed_rows,
                    hints,
                    mono,
                    mask: true,
                }),
            )
        }
    }
}
#[inline(never)]
fn load(path: &[u8], cover: bool) -> Result<Page> {
    if bmp(path) {
        return reopen(path);
    }
    let mut size = probe(path, cover)?;
    let page = Page::allocate(ptr::null_mut(), &size, false)?;
    unsafe {
        images::viewer(
            path,
            &mut size,
            ViewerOutput::Packed(page.pixels, io().write.unwrap()),
        )
        .map_err(error)?;
    }
    Ok(page)
}
#[inline(never)]
fn reopen(path: &[u8]) -> Result<Page> {
    let mut file = Bitmap([MaybeUninit::uninit(); 104]);
    let mut size = size();
    let status = unsafe { file.open(path, &mut size, true) };
    if status != 0 {
        return Err(error(status == 3));
    }
    Page::allocate(file.raw(), &size, false)
}

#[inline(never)]
fn transfer(page: Option<&Page>) -> bool {
    unsafe {
        let mut slot = MaybeUninit::<[usize; 40]>::uninit();
        let frame = slot.as_mut_ptr().cast();
        if !prepare(
            Prepare::Install,
            raw(&mut Install {
                frame,
                page: page.map_or(ptr::null_mut(), |p| p.pixels),
            }),
        ) {
            return false;
        }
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
                prepare(Prepare::Lsb, frame);
                operation(Kind::CopyLsb, 0, 0);
                prepare(Prepare::Msb, frame);
                operation(Kind::CopyMsb, 0, 0);
                operation(Kind::GrayDisplay, 0, 0);
                prepare(Prepare::Bw, frame);
                operation(Kind::Cleanup, 0, 1);
            }
        } else {
            refresh(Refresh::Half);
            xp_native_reader_source(ptr::null_mut(), 9);
        }
        prepare(Prepare::Detach, frame)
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
        let mut req = Replay {
            loan,
            page: ptr::null_mut(),
            confirmation: ptr::null_mut(),
            popups: self.popups.as_mut_ptr(),
        };
        match self.base {
            Base::Confirmation => {
                req.confirmation = confirmation(self.path, self.flags);
                if req.confirmation.is_null() {
                    return false;
                }
            }
            Base::Image | Base::Cover => match load(self.path, self.base == Base::Cover) {
                Err(Error::Shortage) => return false,
                Err(Error::Io) => {}
                Ok(mut page) => {
                    if self.base == Base::Image {
                        if !page.hints(self.flags, true) {
                            return false;
                        }
                    } else {
                        unsafe {
                            prepare(
                                Prepare::Capture,
                                raw(&mut Image {
                                    page: page.pixels,
                                    rows: crate::image::xp_viewer_packed_rows,
                                    hints: 0,
                                    mono: true,
                                    mask: false,
                                }),
                            );
                        }
                    }
                    req.page = page.take();
                }
            },
            _ => {}
        }
        unsafe { prepare(Prepare::Underlay, raw(&mut req)) }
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
        let ok = status.submit(
            || unsafe {
                xp_native_popup_band(
                    message,
                    bounds,
                    percent,
                    #[cfg(not(feature = "band-only"))]
                    false,
                    ptr::from_ref(&source).cast(),
                )
            },
            release,
        );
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
    fn publish(&self, v: &Visit, base: Base) {
        unsafe {
            let r = self.record.get();
            (*r).source.owner = r.cast();
            (*r).base = base;
            (*r).path = v.path.wire();
            (*r).hints = v.hints;
            xp_native_reader_source(r.cast(), 6);
        }
    }
    #[inline(never)]
    fn draw(&self, v: &mut Visit, mut parsed: Option<(&mut Bitmap, &Size)>) -> Result<()> {
        let mut attempt = |file: Option<(&mut Bitmap, &Size)>| -> Result<()> {
            let mut page = if let Some((file, size)) = file {
                Page::allocate(file.raw(), size, true)?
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
            unsafe {
                let r = &mut *self.record.get();
                r.generation = page.generation();
                r.pending = false;
                r.selection = 255;
                r.labels.get().write(CLEAR);
            }
            self.publish(v, Base::Image);
            Ok(())
        };
        let result = attempt(parsed.as_mut().map(|(file, size)| (&mut **file, *size)));
        if result != Err(Error::Shortage) {
            return result;
        }
        release();
        if let Some((file, _)) = &mut parsed {
            if !unsafe { (io().rewind)(file.raw()) } {
                return Err(Error::Io);
            }
        }
        attempt(parsed)
    }
    fn fail(&self, v: &mut Visit, id: u16, flags: u8) {
        let ok = diagnostic::paint(id, flags, Loan::default());
        unsafe {
            let r = &mut *self.record.get();
            r.diagnostic = id;
            r.pending = !ok;
            r.hints = flags;
            if ok {
                r.labels.get().write(CLEAR);
            }
        }
        if ok {
            v.hints = flags;
            self.publish(v, Base::Diagnostic);
            v.model.gate.publish(true);
        } else {
            v.model.gate.reject_until_input();
        }
    }
    pub(super) fn retry_error(&self, v: &mut Visit) -> bool {
        let r = unsafe { &*self.record.get() };
        if r.pending {
            if !v.model.gate.retry_queued() {
                return false;
            }
            self.fail(v, r.diagnostic, r.hints)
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
                unsafe {
                    (*self.record.get()).labels.get().write(Labels {
                        messages: [tr(STR_LOADING_POPUP).data, ptr::null()],
                        progress: [if bitmap { 50 } else { 20 }, 255],
                    });
                }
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
        unsafe {
            let r = &mut *self.record.get();
            if r.base == Base::Image {
                r.base = Base::Uncommitted;
            }
            r.path = v.path.wire();
        }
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
        let mut file = Bitmap([MaybeUninit::uninit(); 104]);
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
            xp_native_reader_source(self.record.get().cast(), 8);
        }
    }
    #[inline(never)]
    pub(super) fn save_bands(&self, v: &mut Visit, selection: u8) {
        let r = self.record.get();
        unsafe {
            (*r).selection = selection;
        }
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
        unsafe {
            (*r).loading = true;
        }
        let result = cover.write(path, true, &mut Writer);
        if result == Err(Error::Shortage) {
            v.model.retry.cover = 1;
            let restored = if selection <= 1 {
                let frame = confirmation(path, selection);
                if frame.is_null() {
                    false
                } else {
                    unsafe {
                        let ok = prepare(Prepare::Show, frame);
                        if ok {
                            refresh(Refresh::Fast)
                        }
                        prepare(Prepare::Drop, frame);
                        ok
                    }
                }
            } else {
                transfer(None)
            };
            unsafe {
                (*r).loading = !restored;
            }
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
