#![forbid(unsafe_code)]
//! Section menu events. The native list owns its row and popup storage. A
//! child return is distinct from choosing a row (including on cancellation).
use super::{protocol::*, state};
use crate::model::{Effect, EffectKind};

pub const NORMALIZE_STATUS: u8 = 12;
pub const PICK_STATUS: u8 = 13;
pub const CHILD_RETURN: u8 = 14;
pub const WIFI_RETURN: u8 = 15;
pub const PICK_DICTIONARY: u8 = 16;
pub const REBUILD_LIBRARY: u8 = 17;

fn effect(kind: u8, value: u8) -> Effect {
    Effect {
        kind,
        value: value.into(),
        ..Effect::default()
    }
}

pub fn edit(event: u8, index: i32, value: u8) -> Effect {
    let Ok(item) = u8::try_from(index) else {
        return Effect::default();
    };
    match event {
        CLOCK | STATUS_BAR => state::menu_edit(event, index, value),
        NORMALIZE_STATUS => effect(RESET, state::status_value(item, value)),
        PICK_STATUS if item < 3 => effect(SAVE_VALUE, item),
        LANGUAGE => effect(SAVE_VALUE, xp_core::i18n::select_language(value, item)),
        TIMEZONE if item < value => effect(SAVE_VALUE, item),
        CHILD_RETURN
            if matches!(
                item,
                ACTION_LANGUAGE | ACTION_CLOCK_SETTINGS | ACTION_CUSTOMISE_STATUS_BAR
            ) =>
        {
            Effect {
                kind: COMMIT,
                invalidate: u8::from(item == ACTION_LANGUAGE),
                ..Effect::default()
            }
        }
        WIFI_RETURN if value != 0 => effect(EffectKind::Cancel as u8, 0),
        WIFI_RETURN => effect(RESET, 0),
        PICK_DICTIONARY => effect(SAVE_VALUE, item),
        _ => Effect::default(),
    }
}

// No network attempt after a disconnect. Only a completed RTC write permits
// marking the clock synced, saving settings and reading back the local time.
pub fn sync(connected: bool, attempt: impl FnOnce() -> bool, commit: impl FnOnce()) -> Effect {
    if !connected {
        return effect(RESET, 2);
    }
    if !attempt() {
        return effect(RESET, 3);
    }
    commit();
    effect(COMMIT, 1)
}
