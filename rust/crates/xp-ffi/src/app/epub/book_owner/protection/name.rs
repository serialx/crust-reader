#![forbid(unsafe_code)]

// The SDK's ContentProtection offset is different from the ordinary ZIP offset.
// Directory names and manifest URIs are counted bytes, including any zero byte.
#[inline(never)]
pub(super) fn hash(name: &[u8]) -> u64 {
    let mut value = 1_469_598_103_934_665_603_u64;
    for &byte in name {
        value = (value ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
    }
    value
}
