#![allow(unsafe_code)]
use super::*;
use crate::settings::opds::{Codec, File, Store, Vector};
use xp_core::i18n::ids::*;

#[cfg(test)]
pub fn reload<R: Copy + Eq, V: Vector, C: Codec, F: File>(
    model: &mut impl row_presenter::Lock<State, Hits, R>,
    store: &mut Store<V, C, F>,
    event: u8,
) {
    let (action, _) = model.with(|m| m.state.selection(event, 0));
    if matches!(
        action,
        SelectionAction::Reload | SelectionAction::ReloadAndReset
    ) {
        // Only the caller's resource guard spans the SD read and possible resave.
        store.reload();
        model.with(|m| {
            if action == SelectionAction::ReloadAndReset {
                m.state.select(0, true)
            }
            m.changed();
        });
    }
}

#[cfg(test)]
pub fn label(vector: &impl Vector, index: usize) -> Option<(&[u8], Option<&[u8]>)> {
    let [name, url, ..] = vector.server(index)?;
    Some(if name.is_empty() {
        (url, None)
    } else {
        (name, Some(url))
    })
}

pub fn folder(input: &[u8], target: &mut [u8; 64]) {
    let space = |b: &u8| matches!(b, b' ' | b'\t');
    let begin = input.iter().position(|b| !space(b)).unwrap_or(input.len());
    let end = input
        .iter()
        .rposition(|b| !space(b))
        .map_or(begin, |i| i + 1);
    let input = &input[begin..end];
    let end = input.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let input = &input[..end];
    target.fill(0);
    let prefix = usize::from(!input.is_empty() && !input.starts_with(b"/"));
    if prefix != 0 {
        target[0] = b'/'
    }
    let n = input
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(input.len())
        .min(63 - prefix);
    target[prefix..prefix + n].copy_from_slice(&input[..n]);
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    Stay,
    Redraw,
    SaveError,
    MemoryError,
    Finish,
}

pub(super) const LABELS: [u16; 6] = [
    STR_SERVER_NAME,
    STR_OPDS_SERVER_URL,
    STR_USERNAME,
    STR_PASSWORD,
    STR_CUSTOM_HEADER_1,
    STR_CUSTOM_HEADER_2,
];

#[derive(Default)]
pub struct Editor {
    fields: [Text; 8],
    pending: core::cell::Cell<Option<usize>>,
}

impl Editor {
    #[cfg(test)]
    pub fn enter(state: &mut State, vector: &impl Vector) -> Option<Self> {
        let mut editor = Self::default();
        editor.load(state, vector)?;
        Some(editor)
    }
    pub fn load(&mut self, state: &mut State, vector: &impl Vector) -> Option<()> {
        state.save_error = 0;
        let index = state.server_index as usize;
        if crate::settings::xp_store_index_action(vector.count(), index, false) {
            for (f, dst) in self.fields.iter_mut().enumerate() {
                dst.assign(vector.field(index, f)).ok()?
            }
            state.new_server = 0;
        } else {
            state.new_server = 1;
            state.server_index = -1;
        }
        Some(())
    }

    pub fn prefill(&self, index: usize, masked: bool) -> Option<Text> {
        let field = match index {
            0..=3 => index,
            4 => 4,
            5 => 6,
            _ => return None,
        };
        let text = self.fields[field].bytes();
        let mut out = Text::default();
        match index {
            1 if !masked && text.is_empty() => out.assign(b"https://"),
            3 if masked && !text.is_empty() => out.assign(b"******"),
            4 | 5 if !text.is_empty() && !self.fields[field + 1].is_empty() => {
                let value = if masked {
                    &b"******"[..]
                } else {
                    self.fields[field + 1].bytes()
                };
                out.assign_parts(&[text, b": ", value])
            }
            _ => out.assign(text),
        }
        .ok()?;
        Some(out)
    }

    pub fn push(&self, app: &super::super::App, index: usize) -> bool {
        if self.pending.get().is_some() {
            return false;
        }
        let Some(initial) = self.prefill(index, false) else {
            return false;
        };
        let launch = keyboard::Launch {
            title: unsafe { app.resources.translate_terminated(LABELS[index]) }.text(),
            initial: initial.wire(),
            maximum: match index {
                1 => 127,
                4 | 5 => 160,
                _ => 63,
            },
            input_type: if index == 1 { 2 } else { 0 },
        };
        if !keyboard::launch(&launch) {
            return false;
        }
        self.pending.set(Some(index));
        true
    }

    pub fn failed_push(&self) {
        self.pending.set(None)
    }

    pub fn returned<V: Vector, C: Codec, F: File>(
        &mut self,
        state: &mut State,
        store: &mut Store<V, C, F>,
        result: Option<&[u8]>,
    ) -> Effect {
        let (Some(index), Some(text)) = (self.pending.take(), result) else {
            return Effect::Stay;
        };
        self.edit(state, store, index, text)
    }

    pub fn edit<V: Vector, C: Codec, F: File>(
        &mut self,
        state: &mut State,
        store: &mut Store<V, C, F>,
        index: usize,
        text: &[u8],
    ) -> Effect {
        let updated = match index {
            0..=3 => {
                let value = if index == 1 && matches!(text, b"http://" | b"https://") {
                    b""
                } else {
                    text
                };
                self.fields[index].assign(value).is_ok()
            }
            4 | 5 => {
                let i = 4 + (index - 4) * 2;
                let (name, value) = crate::http_transfer::url::header_parts(text);
                let (Ok(name), Ok(value)) = (Text::copy(name), Text::copy(value)) else {
                    return Effect::MemoryError;
                };
                self.fields[i] = name;
                self.fields[i + 1] = value;
                true
            }
            _ => return Effect::Stay,
        };
        if !updated {
            return Effect::MemoryError;
        }
        let existing = (state.new_server == 0).then_some(state.server_index as usize);
        let saved = store.put_fields(existing, |i| self.fields[i].bytes());
        state.save_error = u8::from(!saved);
        if !saved {
            return Effect::SaveError;
        }
        if existing.is_none() {
            state.new_server = 0;
            state.server_index = store.vector.count() as i32 - 1;
        }
        Effect::Redraw
    }

    pub fn delete<V: Vector, C: Codec, F: File>(
        &self,
        state: &mut State,
        store: &mut Store<V, C, F>,
    ) -> Effect {
        if state.new_server != 0 {
            return Effect::Stay;
        }
        if store.remove(state.server_index as usize) {
            Effect::Finish
        } else {
            state.save_error = 1;
            Effect::SaveError
        }
    }
}
