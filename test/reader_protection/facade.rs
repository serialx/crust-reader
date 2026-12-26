// SAFETY(unsafe_code): Only the app-test host supplies these synchronous callbacks and owns their handle.
use super::{app_abi::Text, c_void, ProtectionLoan, Sink};

impl ProtectionLoan {
    pub(super) unsafe fn read(&self, path: &[u8], sink: Sink, context: *mut c_void) -> bool {
        let stream = self.leaves.protection_stream;
        // SAFETY: the oracle only borrows the path and sink until return.
        unsafe { stream(self.handle.as_ptr(), Text::from_bytes(path), sink, context) != 0 }
    }
    pub(super) fn encrypted(&self, path: &[u8]) -> bool {
        let encrypted = self.leaves.protection_encrypted;
        // SAFETY: the oracle owns the handle until Drop and only borrows the path.
        unsafe { encrypted(self.handle.as_ptr(), Text::from_bytes(path)) != 0 }
    }
    pub(super) fn size(&self, path: &[u8]) -> u32 {
        // SAFETY: same host handle and path loan.
        unsafe { (self.leaves.protection_size)(self.handle.as_ptr(), Text::from_bytes(path)) }
    }
}

impl Drop for ProtectionLoan {
    fn drop(&mut self) {
        // SAFETY: a successful host open transfers exactly one handle to this owner.
        unsafe { (self.leaves.protection_close)(self.handle.as_ptr()) };
    }
}
