// SAFETY(unsafe_code): Only a foreign caller may lend a live, synchronous table and its strings.
#![allow(unsafe_code)]
//! Compatibility table for the host oracles. Firmware owners lend Rust resources directly.
use crate::settings::settings_ffi::DataRow;
mod loan;
use core::ffi::{c_char, c_void};
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Services {
    pub context: *mut c_void,
    pub row: Option<unsafe extern "C" fn(*mut c_void, u16, *mut DataRow) -> u8>,
    pub width: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8) -> i32>,
    pub height: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8, u8, i16) -> i32>,
    pub line: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub count: u16,
    pub reserved: u16,
}

#[derive(Clone, Copy)]
enum Labels<'a> {
    Wifi(Option<super::Label>),
    Updates(&'a super::Services),
}
#[derive(Clone, Copy)]
pub struct Loan<'a>(&'a Services, Labels<'a>);

impl Services {
    /// # Safety
    /// Both contexts, all callbacks and terminated strings stay live for the loan.
    /// Callbacks handle arbitrary keys, never retain the row destination or reenter
    /// the owner. Each present label is valid for measurement by this table.
    pub unsafe fn borrow(&self, wifi: Option<super::Label>) -> Loan<'_> {
        Loan(self, Labels::Wifi(wifi))
    }
}
