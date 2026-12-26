#![forbid(unsafe_code)]
//! UI-oracle staging for catalog screens. Compiled only with the `ui-oracle`
//! feature, which `scripts/build_rust.py` adds when CROSSPOINT_UI_ORACLE is
//! defined; never in a shipped environment.
//!
//! This module only stages data. A staged screen is painted by the same
//! shell and screen code as in the shipping build. Each screen keeps its own
//! fixture data in its own file and exports its own launch function, which
//! `test/ui_screens/firmware/UiOracleEntry.cpp` calls with a case number.
//!
//! Use, matching the native `uiOracle*Enter` hooks:
//! 1. the screen's launch export calls [`launch`] with the case number;
//! 2. `Screen::enter` calls [`Shell::staged`] at the point where the native
//!    activity calls its oracle hook, and when it returns a case, applies the
//!    fixture with [`Shell::stage`] and returns without starting a browse.
//!
//! Paging masks, page numbers, footer state and list rows belong to the
//! screen's `Rows` and the catalog `State`; the `rows` closure of
//! [`Shell::stage`] sets them under the visit lock.
use super::{Screen, Shell};
use crate::app::{app, Owner};
use core::sync::atomic::{AtomicU8, Ordering};
use xp_ui::catalog::state::State;

/// The case staged by the last launch; 0 means none. Taken once by
/// [`Shell::staged`].
static CASE: AtomicU8 = AtomicU8::new(0);

/// Shell-owned fixture state: what the native fixtures set on
/// CatalogActivity (setState, statusMessage, errorMessage, downloadProgress,
/// downloadTotal).
pub(in crate::app) struct Stage<'a> {
    pub mode: u8,
    pub status: &'a [u8],
    pub error: &'a [u8],
    pub progress: u32,
    pub total: u32,
}

/// Replace the current activity with a staged shell, as the native fixtures
/// do with `activityManager.replaceActivity`. `case` must not be 0.
pub(in crate::app) fn launch<S: Screen>(screen: S, rows: S::Rows, case: u8) -> bool {
    let Some(app) = app() else {
        return false;
    };
    if case == 0 {
        return false;
    }
    let Some(owner): Option<Owner> = Shell::create(screen, rows) else {
        return false;
    };
    CASE.store(case, Ordering::Relaxed);
    app.input.borrow_mut().reset();
    app.navigation.replace(owner, app);
    true
}

impl<S: Screen> Shell<S> {
    /// The staged case, once. None in every visit after the first.
    pub(in crate::app) fn staged(&self) -> Option<u8> {
        // The C3 has no atomic swap; launch and enter both run on the loop task.
        let case = CASE.load(Ordering::Relaxed);
        CASE.store(0, Ordering::Relaxed);
        (case != 0).then_some(case)
    }

    /// Apply a fixture: the shell texts and mode, transfer progress, then the
    /// screen's rows and model fields, all under the visit lock; then a
    /// normal (not immediate) redraw request, as `requestUpdate()`.
    pub(in crate::app) fn stage(
        &self,
        stage: &Stage<'_>,
        rows: impl FnOnce(&mut S::Rows, &mut State),
    ) {
        {
            let _visit = self.visit();
            let texts = self.texts();
            let _ = texts.status.assign(stage.status);
            let _ = texts.error.assign(stage.error);
        }
        self.rows(|r, state| {
            state.set_mode(stage.mode);
            state.progress = stage.progress;
            state.total = stage.total;
            rows(r, state);
        });
        self.request(false);
    }
}
