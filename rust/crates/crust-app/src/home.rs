#![forbid(unsafe_code)]

use core::fmt::Write;
use xp_ui::home::HomeState;

pub fn entry_limit(grid: bool, columns: u8) -> usize {
    if grid {
        7
    } else {
        usize::from(columns).min(7)
    }
}

pub fn entry_state(grid: bool, opds: bool, plugins: bool) -> HomeState {
    HomeState::new(0, grid, opds, plugins, false)
}

pub fn progress_text(progress: i32) -> [u8; 12] {
    let mut text = [0; 12];
    if progress >= 0 {
        struct Writer<'a>(&'a mut [u8], usize);
        impl Write for Writer<'_> {
            fn write_str(&mut self, value: &str) -> core::fmt::Result {
                let end = self.1.checked_add(value.len()).ok_or(core::fmt::Error)?;
                if end >= self.0.len() {
                    return Err(core::fmt::Error);
                }
                self.0[self.1..end].copy_from_slice(value.as_bytes());
                self.1 = end;
                Ok(())
            }
        }
        let _ = write!(Writer(&mut text, 0), "{progress}%");
    }
    text
}

#[test]
fn entry_and_bounded_progress() {
    assert_eq!(entry_limit(true, 0), 7);
    assert_eq!(entry_limit(false, 9), 7);
    assert_eq!(entry_limit(false, 3), 3);
    let state = entry_state(true, false, true);
    assert!(state.grid && !state.opds && state.plugins);
    assert_eq!(progress_text(-1), [0; 12]);
    assert_eq!(&progress_text(100)[..5], b"100%\0");
    assert_eq!(&progress_text(i32::MAX), b"2147483647%\0");
    assert_eq!(crate::scene::with_scene(&[], |scene| scene.generation), 1);
}
