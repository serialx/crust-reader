use xp_ui::catalog::{
    driver::Facts,
    ffi,
    hits::Hits,
    presentation::{self, Work},
    state::State,
};
use xp_ui::{
    model::{Effect, Input, Interest, ListState},
    runtime::SceneGate,
};
macro_rules! export {
 ($name:ident($($arg:ident:$ty:ty),*) -> $result:ty = $call:ident) => {
  /// # Safety
  /// Descriptor pointers follow the private catalog-family ABI borrowing contract.
  #[no_mangle]
  #[inline(never)]
  pub unsafe extern "C" fn $name($($arg:$ty),*) -> $result { unsafe { ffi::$call($($arg),*) } }
 };
}
export!(xp_ui_catalog_init(s:*mut State,k:u8,i:i32,p:u8)->u16=init);
export!(xp_ui_catalog_interest(s:*const State,t:u32,f:*mut Interest)->u8=interest);
export!(xp_ui_catalog_update(s:*mut State,g:*const SceneGate,h:*const Hits,i:*const Input,f:Facts)->Effect=update);
export!(xp_ui_catalog_publish(s:*mut State,g:*mut SceneGate,p:*const State,n:*const ListState,e:u8)->u8=publish);
/// # Safety
/// The selected catalog work descriptor follows presentation::present.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_catalog_view(step: u8, work: Work) -> u32 {
    unsafe { presentation::present(step, work) }
}
export!(xp_ui_catalog_select(s:*mut State,event:u8,value:i32)->Effect=select);
export!(xp_ui_catalog_mode(s:*mut State,m:u8)->()=mode);
export!(xp_ui_catalog_awake(s:*const State)->u8=awake);
export!(xp_ui_catalog_network(s:*mut State,event:u8,value:u32,extra:u32,now:u32)->u8=network);

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_catalog_window_take(
    s: *mut xp_ui::catalog::state::Window,
    eligible: u8,
) -> u8 {
    unsafe { s.as_mut() }.map_or(0, |s| u8::from(s.take(eligible != 0)))
}
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_catalog_page_template(s: *const u8, len: usize) -> u8 {
    if s.is_null() || len > isize::MAX as usize {
        return 0;
    }
    xp_ui::catalog::state::page_template(unsafe { core::slice::from_raw_parts(s, len) })
}
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_catalog_item(
    s: *mut xp_ui::catalog::state::State,
    row: i32,
    count: i32,
) -> i32 {
    unsafe { s.as_mut() }.map_or(-2, |s| s.item(row, count))
}
