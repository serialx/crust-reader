#![forbid(unsafe_code)]

use xp_ui::scene::{Command, Refresh, Scene};

/// A borrowed scene is never retained. Replay has its own displayed record.
///
/// ```compile_fail
/// use crust_app::scene::with_scene;
/// let saved = with_scene(&[], |scene| scene.commands);
/// ```
#[inline]
pub fn with_scene<T>(commands: &[Command], draw: impl for<'a> FnOnce(&'a Scene<'a>) -> T) -> T {
    with_refresh(commands, Refresh::None, draw)
}

/// Keep the draw result independent of the command and scene loans.
#[inline]
pub fn with_refresh<T>(
    commands: &[Command],
    refresh: Refresh,
    draw: impl for<'a> FnOnce(&'a Scene<'a>) -> T,
) -> T {
    draw(&Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh,
    })
}
