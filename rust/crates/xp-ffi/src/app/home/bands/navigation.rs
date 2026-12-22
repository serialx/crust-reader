extern crate alloc;

use super::*;
use crate::app::{
    abi,
    resources::{Recent, Text},
    stable_owner,
};
use alloc::boxed::Box;
use xp_ui::home::{activity::Geometry, HomeState};

// Only book paths cross the visit boundary. Look up titles, authors and covers when a popup needs them.
struct Navigation {
    state: HomeState,
    widths: view::Widths,
    paths: [Text; 3],
    services: &'static abi::Resources,
    runtime: &'static abi::Runtime,
}

extern "C" {
    fn xp_native_home_band_handoff(slot: *const c_void, widths: *const c_void, signature: u32);
}

pub(in crate::app::home) fn handoff(home: &Home, widths: &view::Widths) {
    unsafe {
        if let Some(slot) = current(home) {
            xp_native_home_band_handoff(
                slot.as_ptr().cast(),
                ptr::from_ref(widths).cast(),
                (*slot.as_ptr()).signature,
            );
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_app_home_navigation_take(
    owner: *const Home,
    widths: *const view::Widths,
) -> *mut Navigation {
    let home = unsafe { &*owner };
    let state = unsafe { (*home.render.get()).paint.snapshot };
    if state.grid || state.books > 3 {
        return ptr::null_mut();
    }
    let books = unsafe { &mut *home.identities.get() };
    let nav = unsafe {
        stable_owner::allocate(|nav: *mut Navigation| {
            nav.write(Navigation {
                state,
                widths: *widths,
                paths: core::array::from_fn(|i| {
                    books
                        .get_mut(i)
                        .map_or_else(Text::default, |b| core::mem::take(&mut b.path))
                }),
                services: home.services,
                runtime: home.runtime,
            });
        })
    };
    nav.map_or(ptr::null_mut(), Box::into_raw)
}

#[no_mangle]
unsafe extern "C" fn xp_app_home_navigation_drop(nav: *mut Navigation) {
    if !nav.is_null() {
        unsafe { drop(Box::from_raw(nav)) };
    }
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
    fn replay(&self, delivery: Delivery) -> Option<u8> {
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
        Some(unsafe { delivery.replay(&home, count) as u8 })
    }
}

#[no_mangle]
unsafe extern "C" fn xp_app_home_navigation_replay(
    nav: *const Navigation,
    slot: *const c_void,
    signature: u32,
    out: Raw,
) -> u8 {
    let delivery = Delivery {
        slot,
        signature,
        visit: None,
        context: ptr::null_mut(),
        out,
        repeat: false,
    };
    unsafe { &*nav }.replay(delivery).unwrap_or(0)
}
