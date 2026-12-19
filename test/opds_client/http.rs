// Keep production modules, including the private text and callback types,
// in one Rust crate. The candidate calls the transfer directly.
include!("../../rust/crates/xp-ffi/src/http_transfer/mod.rs");
pub use abi::Bytes;
