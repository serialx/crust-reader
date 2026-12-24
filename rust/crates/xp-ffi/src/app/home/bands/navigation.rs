use super::*;
use crate::app::{
    abi,
    epub::kept_list,
    resources::{Recent, Text},
    scene::kept::{self, Head, Operations},
    stable_owner,
};
use xp_ui::home::{activity::Geometry, HomeState};

// Only book paths cross the visit boundary. Look up titles, authors and covers when a popup needs them.
struct Navigation {
    signature: u32,
    state: HomeState,
    widths: view::Widths,
    paths: [Text; 3],
    services: &'static abi::Resources,
    runtime: &'static abi::Runtime,
}

type Screen = kept_list::Screen<Navigation>;
static OPERATIONS: Operations = Operations {
    rows: xp_home_kept_rows,
    destroy: xp_home_kept_destroy,
};

/// Keep the shown Home for the popups of the next screen. A refusal keeps no screen and leaves
/// the paths to this visit. Its frame must not count for the other exits.
#[inline(never)]
pub(in crate::app::home) fn handoff(home: &Home, widths: &view::Widths) {
    unsafe {
        let Some(slot) = current(home) else {
            return;
        };
        let signature = (*slot.as_ptr()).signature;
        let screen = kept_list::copy(&OPERATIONS, slot.as_ptr().cast(), || {
            Navigation::take(home, widths, signature)
        });
        kept::keep(screen.ok())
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
    kept_list::rows(
        head,
        visit,
        context,
        out,
        |home: &mut Navigation, receipt, rows| {
            home.replay(Delivery {
                slot: ptr::from_ref(receipt).cast(),
                signature: home.signature,
                visit: None,
                context: ptr::null_mut(),
                out: rows,
                repeat: false,
            })
            .unwrap_or(false)
        },
    )
}

#[no_mangle]
unsafe extern "C" fn xp_home_kept_destroy(head: *mut Head) {
    kept::destroy::<Screen>(head)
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
    unsafe fn take(home: &Home, widths: &view::Widths, signature: u32) -> Self {
        let state = (*home.render.get()).paint.snapshot;
        let books = &mut *home.identities.get();
        let mut paths = <[Text; 3]>::default();
        if usable(&state) {
            for (path, book) in paths.iter_mut().zip(books) {
                *path = core::mem::take(&mut book.path);
            }
        }
        Self {
            signature,
            state,
            widths: *widths,
            paths,
            services: home.services,
            runtime: home.runtime,
        }
    }

    fn replay(&self, delivery: Delivery) -> Option<bool> {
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
        Some(unsafe { delivery.replay(&home, count) })
    }
}
