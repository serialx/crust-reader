// SAFETY(unsafe_code): The App signal lock excludes concurrent and nested model loans.
//! Files and Library publish hits through the same lock as the snapshot key.
use crate::app::{
    app,
    row_presenter::{Lock, Model},
};
use core::cell::UnsafeCell;
use xp_ui::home::hits;

pub(in crate::app) struct Locked<'a, S>(
    pub(in crate::app) &'a UnsafeCell<Model<S, hits::Layout, u32>>,
);

impl<S> Lock<S, hits::Layout, u32> for Locked<'_, S> {
    fn with<T>(&mut self, apply: impl FnOnce(&mut Model<S, hits::Layout, u32>) -> T) -> T {
        let app = app().unwrap_or_else(|| crate::abort());
        app.signals.with(|_| {
            // SAFETY: ModelCell locks both tasks and rejects reentry before this loan.
            apply(unsafe { &mut *self.0.get() })
        })
    }
}
