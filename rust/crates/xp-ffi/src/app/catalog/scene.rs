#![allow(unsafe_code)]
use super::*;
use core::{mem::MaybeUninit, ptr};
use row_presenter::{Commands, Failure, Lock, Prepared, Surface};
use xp_ui::{
    catalog::{ffi, view::Layout},
    model::ListState,
    scene::{Command, Error},
};

/// The renderer retires the previous source before reusing its command
/// arena. Install resolves handles and detaches all row text before return.
/// The family retains CH2's modal underlay and progress-window policy.
pub trait Renderer<R>: Surface<R> {
    fn install(&mut self, state: &State, commands: &[Command]) -> Result<R, Error>;
}

/// # Safety
/// The service context, metric functions and NUL-terminated row and label
/// loans are valid until install returns. Move the resource guard into the
/// prepare closure with them. Only the render token spans transfer.
pub unsafe fn render<R: Copy + Eq>(
    model: &mut impl Lock<State, Hits, R>,
    commands: &mut Commands,
    surface: &mut impl Renderer<R>,
    layout: Layout,
    resources: ffi::Services,
    guard: impl Sized,
) -> Result<(), Failure> {
    let hits = &mut Hits::default();
    row_presenter::present(
        model,
        surface,
        move |snapshot, surface| {
            let _resources = guard;
            if let Some(source) = surface.source() {
                surface.forget(source)
            }
            let state = snapshot.state;
            let initial = unsafe {
                ffi::init(
                    ptr::null_mut(),
                    state.kind,
                    state.server_index,
                    state.picker,
                )
            };
            commands.reserve(initial)?;
            let mut next = ListState::default();
            let mut scene = MaybeUninit::uninit();
            loop {
                let buffer = xp_ui::ffi::Buffer {
                    commands: commands.as_mut_ptr(),
                    command_capacity: commands.len() as u16,
                    hits: ptr::null_mut(),
                    hit_capacity: 0,
                };
                match unsafe {
                    ffi::view(
                        &snapshot.state,
                        &layout,
                        &resources,
                        &buffer,
                        &mut next,
                        scene.as_mut_ptr(),
                        hits,
                    )
                } {
                    1 => break,
                    2 => commands.grow(false)?,
                    _ => return Err(Error::Invalid),
                }
            }
            let count = unsafe { scene.assume_init() }.command_count as usize;
            Ok(Prepared {
                source: surface.install(&snapshot.state, &commands[..count])?,
                hits: &*hits,
                feedback: next,
            })
        },
        driver::publish,
        driver::reject,
    )
    .map(|_| ())
}
