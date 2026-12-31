#[cfg(not(crust_shipping))]
use xp_ui::{
    koreader::{abi, Services, State},
    model::{Effect, Input, Interest},
};
#[cfg(not(crust_shipping))]
macro_rules! export {
    ($name:ident($($arg:ident:$ty:ty $(=> $loan:ident)?),*) -> $result:ty = $call:ident) => {
        /// # Safety
        /// Descriptors follow the private KOReader-family ABI borrowing contract.
        #[no_mangle]
        #[inline(never)]
        pub unsafe extern "C" fn $name($($arg:$ty),*) -> $result {
            unsafe { abi::$call($($arg $(.$loan())?),*) }
        }
    };
}
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_init(s:*mut State => as_mut,k:u8,a:u8,p:u8)->()=init);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_publish(s:*mut State => as_mut,p:u8,i:u8)->()=publish);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_mark_return(s:*mut State => as_mut,t:u32)->()=mark_return);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_busy(s:*const State => as_ref)->u8=busy);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_interest(s:*const State => as_ref,t:u32)->Interest=interest);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_update(s:*mut State,i:*const Input)->Effect=update);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_auth(k:u8,s:*const Services)->()=auth);
#[cfg(not(crust_shipping))]
export!(xp_ui_koreader_url_empty(p:*const u8,n:u32)->u8=url_empty);
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub extern "C" fn xp_ui_koreader_edit(row: u8, value: u8, credentials: u8) -> Effect {
    abi::edit(row, value, credentials)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub extern "C" fn xp_ui_koreader_label(row: u8) -> u16 {
    abi::label(row)
}
