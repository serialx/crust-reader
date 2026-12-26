#![allow(unsafe_code)]
use crate::app::abi;
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Command, Error, Refresh},
};

#[inline(always)]
pub(super) fn paint(
    services: &abi::Resources,
    commands: &[Command],
    resources: &Paint,
) -> Result<(), Error> {
    let scene = SceneView {
        commands: commands.as_ptr(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 1,
        command_count: commands.len() as u16,
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    unsafe {
        use crate::ui_plan::Plan;
        extern "C" {
            fn xp_native_dictionary_recording() -> *mut core::ffi::c_void;
        }
        let plan = xp_native_dictionary_recording().cast::<Plan>();
        if !plan.is_null() {
            return record(plan, &scene, resources);
        }
    }
    if unsafe { crate::app::scene::paint(services, &scene, resources) } == 0 {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
#[inline(never)]
unsafe fn record(
    plan: *mut crate::ui_plan::Plan,
    scene: &SceneView,
    resources: &Paint,
) -> Result<(), Error> {
    use crate::ui_plan::{xp_ui_plan_scene, Plan, Recorder};
    let target = crate::page_render::gray::snapshot().ok_or(Error::Invalid)?;
    let mut context = (resources, &target.glyphs);
    type Bindings<'a> = (&'a Paint, &'a xp_core::glyph::GlyphTarget);
    unsafe extern "C" fn valid(ctx: *mut core::ffi::c_void, handle: u32, generation: u32) -> bool {
        let (paint, _) = *ctx.cast::<Bindings>();
        paint
            .resource_valid
            .is_some_and(|valid| valid(paint.context, handle, generation) != 0)
    }
    unsafe extern "C" fn resource(
        ctx: *mut core::ffi::c_void,
        _: *mut Plan,
        cmd: &Command,
        clip: xp_ui::scene::Rect,
        _: *const u8,
        _: usize,
    ) -> bool {
        let (paint, target) = *ctx.cast::<Bindings>();
        if let Some(draw) = paint.resource {
            draw(paint.context, target, cmd, clip);
            true
        } else {
            false
        }
    }
    let recorder = Recorder {
        context: core::ptr::from_mut(&mut context).cast(),
        valid: Some(valid),
        resource: Some(resource),
        preview: core::ptr::null_mut(),
    };
    xp_ui_plan_scene(
        plan,
        scene,
        target.glyphs.orientation,
        target.glyphs.clip,
        &recorder,
        None,
    )
    .then_some(())
    .ok_or(Error::Invalid)
}

pub(super) fn empty() -> Paint {
    Paint {
        context: core::ptr::null_mut(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    }
}

pub(super) unsafe fn footer(
    resources: &abi::Resources,
    state: &xp_ui::dictionary::selection::State,
) {
    use xp_core::i18n::ids::{
        STR_BACK, STR_DIR_LEFT, STR_DIR_RIGHT, STR_DONE, STR_LOOKUP, STR_SELECT,
    };
    let action = if state.range_start < 0 {
        STR_SELECT
    } else if state.mode == 0 {
        STR_DONE
    } else {
        STR_LOOKUP
    };
    let labels = [STR_BACK, action, STR_DIR_LEFT, STR_DIR_RIGHT]
        .map(|id| resources.translate_terminated(id));
    resources.draw_footer(&labels);
}
