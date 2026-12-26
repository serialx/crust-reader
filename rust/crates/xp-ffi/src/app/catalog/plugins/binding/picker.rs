#![forbid(unsafe_code)]
//! The confirmation outlives the row loan. Capture the checked directory
//! and the adjacent folder name before pushing it, never a mutable row index.
use super::*;
use xp_ui::catalog::state::PLUGIN_PICKER;

pub(super) struct Removal {
    directory: Bytes,
    next: Bytes,
}

impl<C: Hal> Binding<'_, C> {
    pub(super) fn removal(&self, visit: &Plugins, state: &State, row: i32) -> Option<Removal> {
        if state.mode != PLUGIN_PICKER || state.popup != 0 {
            return None;
        }
        let index = usize::try_from(row)
            .ok()?
            .checked_sub(usize::from(visit.prompt))?;
        let entry = self.entries.get(index)?;
        if !safe_plugin(&entry.name, &entry.dir) {
            return None;
        }
        let neighbor = self
            .entries
            .get(index + 1)
            .or_else(|| self.entries.get(index.checked_sub(1)?));
        Some(Removal {
            directory: self.vars.join(&[&entry.dir])?,
            next: self
                .vars
                .join(&[neighbor.map_or(&[][..], |e| e.name.as_slice())])?,
        })
    }

    pub(super) fn finish_removal(
        &mut self,
        visit: &mut Plugins,
        state: &mut State,
        removal: Removal,
        cancelled: bool,
    ) {
        if cancelled {
            return;
        }
        let dir = &removal.directory;
        if !self.io.exists(dir) || self.io.rmdir(dir, true) {
            if let Some(marker) = self.marker_dir(dir).filter(|p| self.io.exists(p)) {
                self.io.rmdir(&marker, true);
            }
            self.return_name = removal.next;
        }
        // Even a failed recursive removal may have changed the directory.
        visit.picker(state, self);
    }
}
