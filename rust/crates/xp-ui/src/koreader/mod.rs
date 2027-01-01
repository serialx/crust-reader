#![deny(unsafe_code)]
//! KOReader activity policy and bounded views; I/O and book resources are borrowed.
pub mod abi;
mod run;
mod state;
mod view;
#[cfg(not(any(target_os = "none", crust_shipping)))]
pub use run::Services;
pub use run::{auth, entry, saved, sync, upload, Effects, Entry, Next, Operation, Options};
pub use state::{Message, Phase, State};
pub use view::Layout;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use view::view as compose;
