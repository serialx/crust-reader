use super::*;
use crate::app::{
    abi,
    resources::{Recent, Text},
    scene::{
        kept::{self, Head, Operations},
        list::memo::{self, Kept},
    },
    stable_owner,
};
use xp_ui::home::{activity::Geometry, HomeState};

// Only book paths cross the visit boundary. Look up titles, authors and covers when a popup needs them.
struct Navigation {
    state: HomeState,
    widths: view::Widths,
    paths: [Text; 3],
    services: &'static abi::Resources,
    runtime: &'static abi::Runtime,
}

static OPERATIONS: Operations = Operations {
    rows: xp_home_kept_rows,
    destroy: xp_home_kept_destroy,
};

/// Keep the shown Home for the popups of the next screen. A refusal keeps no screen and leaves
/// the paths to this visit. Its frame must not count for the other exits.
#[inline(never)]
pub(in crate::app::home) fn handoff(home: &Home, widths: &view::Widths) {
    unsafe {
        if let Some(slot) = current(home) {
            memo::keep(&(*slot.as_ptr()).memo, &OPERATIONS, || {
                Navigation::take(home, widths)
            })
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_home_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    memo::lend::<Navigation>(head, visit, context, out, |kept, rows| {
        kept.operands.replay(&kept.memo, rows).unwrap_or(false)
    })
}

#[no_mangle]
unsafe extern "C" fn xp_home_kept_destroy(head: *mut Head) {
    kept::destroy::<Kept<Navigation>>(head)
}

/// A grid or a longer list has no copy of its covers. It stays the kept screen without rows.
fn usable(state: &HomeState) -> bool {
    !state.grid && state.books <= 3
}

struct Find<'a> {
    path: &'a Text,
    found: Option<Recent>,
}

unsafe extern "C" fn find(ctx: *mut c_void, raw: *const abi::Book) -> u8 {
    let lookup = unsafe { &mut *ctx.cast::<Find<'_>>() };
    let book = unsafe { &*raw };
    if unsafe { book.path.bytes() } != Some(lookup.path.bytes()) {
        return 1;
    }
    lookup.found = unsafe { Recent::copy(book) };
    0
}

impl Navigation {
    unsafe fn take(home: &Home, widths: &view::Widths) -> Self {
        let state = (*home.render.get()).paint.snapshot;
        let books = &mut *home.identities.get();
        let mut paths = <[Text; 3]>::default();
        if usable(&state) {
            for (path, book) in paths.iter_mut().zip(books) {
                *path = core::mem::take(&mut book.path);
            }
        }
        Self {
            state,
            widths: *widths,
            paths,
            services: home.services,
            runtime: home.runtime,
        }
    }

    fn replay(&self, memo: &Memo, rows: Raw) -> Option<bool> {
        if !usable(&self.state) {
            return None;
        }
        let home = unsafe {
            stable_owner::allocate(|out| {
                Home::initialize(out, self.services, self.runtime, || {}, 0, false)
            })
        }?;
        let identities = unsafe { &mut *home.identities.get() };
        let frame = unsafe { &mut *home.render.get() };
        let count = usize::from(self.state.books);
        identities.try_reserve_exact(count).ok()?;
        frame.paint.covers.try_reserve_exact(count).ok()?;
        for path in &self.paths[..count] {
            if unsafe { (self.services.recent_missing)(path.wire()) } != 0 {
                return None;
            }
            let mut item = Find { path, found: None };
            unsafe {
                crate::app::home_books::visit_recents(
                    self.services,
                    find,
                    ptr::from_mut(&mut item).cast(),
                )
            };
            let book = item.found?;
            identities.push(book.identity);
            frame.paint.covers.push(book.cover);
        }
        frame.paint.snapshot = self.state;
        let mut widths = self.widths;
        let (count, redraw) = home.prepare_scene(
            frame,
            identities,
            &mut widths,
            &mut Geometry::Unpublished,
            None,
        )?;
        if !redraw {
            return None;
        }
        home.release_masks();
        let mut receipt = memo.receipt;
        if count != receipt.commands {
            return None;
        }
        let published = Published {
            receipt: &mut receipt,
            source: ptr::null(),
            signature: memo.signature,
            popups: false,
        };
        let mut sample = memo.sample;
        Some(unsafe { replay(&home, published, &mut sample, None, ptr::null_mut(), rows) })
    }
}
