//! Stand-ins for the parts of xp-ui and xp-core that the kept modules name.
#[cfg(xp_ui)]
mod ui {
    pub mod ffi {
        #[repr(C)]
        pub struct SceneView {
            pub commands: *const super::scene::Command,
            pub generation: u32,
            pub command_count: u16,
            pub reserved: u8,
        }
    }
    pub mod model {
        #[derive(Clone, Copy)]
        pub struct ListState {
            pub selected: i32,
            pub top: i32,
            pub pending_scroll: i32,
            pub follow: u8,
        }
    }
    pub mod scene {
        #[derive(Clone, Copy, Default)]
        pub struct Command {
            pub resource: u32,
        }
    }
    pub mod network {
        pub mod modes {
            use crate::{model::ListState, scene::Command};
            #[derive(Default)]
            pub struct Hits;
            pub struct Layout(pub u32);
            pub trait Resources {
                fn title(&self) -> u32;
            }
            /// A header, the visible rows with their selection, and a footer.
            pub fn build(
                commands: &mut [Command],
                _: &mut Hits,
                state: ListState,
                layout: Layout,
                resources: &mut dyn Resources,
                count: u16,
            ) -> Result<(ListState, usize), ()> {
                let used = usize::from(count) + 2;
                if commands.len() != 24 {
                    return Err(());
                }
                commands[0].resource = resources.title();
                for i in 0..count {
                    let index = i32::from(i) + state.top;
                    commands[usize::from(i) + 1].resource =
                        layout.0 + index as u32 * 2 + u32::from(index == state.selected);
                }
                // A list that scrolls or follows is another picture.
                commands[used - 1].resource = state.pending_scroll as u32 * 7 + u32::from(state.follow);
                // What an earlier pass left behind the frame.
                commands[used].resource = 77;
                Ok((state, used))
            }
        }
    }
}
#[cfg(xp_ui)]
pub use ui::*;

#[cfg(xp_core)]
pub mod i18n {
    pub mod ids {
        pub const STR_DELETE_ITEM_CONFIRM: u16 = 5;
    }
}
