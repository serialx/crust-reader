#![allow(unsafe_code)]
//! Checked C wire descriptors. Allocation and framebuffer ownership stay outside.
use crate::{
    draw::{self, Sink},
    scene::{
        Command, Interaction, Kind, Rect, Refresh, Scene, MAX_COMMAND_BYTES, MAX_HITS,
        MAX_TEXT_BYTES,
    },
};
use core::{
    ffi::{c_char, c_void},
    slice,
};
use xp_core::{
    glyph::{Clip, GlyphTarget},
    strip::Strip,
};

#[repr(C)]
pub struct SceneView {
    pub commands: *const Command,
    pub text: *const u8,
    pub interactions: *const Interaction,
    pub generation: u32,
    pub command_count: u16,
    pub text_len: u16,
    pub interaction_count: u16,
    pub refresh: u8,
    pub reserved: u8,
}
#[repr(C)]
pub struct Metrics {
    pub context: *mut c_void,
    pub width: Option<unsafe extern "C" fn(*mut c_void, i32, *const u8, u16, u8) -> i32>,
    pub line_height: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
}
#[repr(C)]
pub struct Paint {
    pub context: *mut c_void,
    pub clear: Option<unsafe extern "C" fn(*mut c_void, *const GlyphTarget)>,
    pub text: Option<
        unsafe extern "C" fn(*mut c_void, *const GlyphTarget, *const Command, Rect, *const c_char),
    >,
    pub resource_valid: Option<unsafe extern "C" fn(*mut c_void, u32, u32) -> u8>,
    pub resource:
        Option<unsafe extern "C" fn(*mut c_void, *const GlyphTarget, *const Command, Rect)>,
}
unsafe fn loan<'a, T>(ptr: *const T, count: usize, max: usize) -> Option<&'a [T]> {
    if count > max || (count != 0 && ptr.is_null()) {
        return None;
    }
    Some(if count == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, count) }
    })
}
unsafe fn scene(view: &SceneView) -> Option<Scene<'_>> {
    Some(Scene {
        commands: unsafe {
            loan(
                view.commands,
                usize::from(view.command_count),
                MAX_COMMAND_BYTES / 32,
            )?
        },
        text: unsafe { loan(view.text, usize::from(view.text_len), MAX_TEXT_BYTES)? },
        interactions: unsafe {
            loan(
                view.interactions,
                usize::from(view.interaction_count),
                MAX_HITS,
            )?
        },
        generation: view.generation,
        refresh: match view.refresh {
            0 => Refresh::None,
            1 => Refresh::Fast,
            2 => Refresh::Half,
            3 => Refresh::Full,
            _ => return None,
        },
    })
}
/// Visit resolved painter operations in order. The owner keeps its bindings live
/// through validation and recording. Resource emission is synchronous.
pub unsafe fn record(
    view: &SceneView,
    viewport: Rect,
    sink: &mut impl Sink,
) -> Result<(), crate::scene::Error> {
    let data = scene(view).ok_or(crate::scene::Error::Invalid)?;
    draw::record(&data, viewport, sink)
}
struct Raster<'a> {
    target: &'a GlyphTarget,
    services: &'a Paint,
    resources: Option<&'a Paint>,
}
impl Sink for Raster<'_> {
    fn resource_valid(&mut self, handle: u32, generation: u32) -> bool {
        self.resources.is_some_and(|resources| {
            resources.resource.is_some()
                && resources.resource_valid.is_some_and(|valid| unsafe {
                    valid(resources.context, handle, generation) != 0
                })
        })
    }
    fn paint(&mut self, command: &Command, clip: Rect, text: &[u8]) {
        let t = self.target;
        let effective = Clip {
            left: t.clip.left.max(i32::from(clip.x)),
            top: t.clip.top.max(i32::from(clip.y)),
            right: t.clip.right.min(i32::from(clip.x) + i32::from(clip.w)),
            bottom: t.clip.bottom.min(i32::from(clip.y) + i32::from(clip.h)),
        };
        let kind = Kind::from_byte(command.kind);
        if kind != Some(Kind::Clear)
            && (effective.left >= effective.right || effective.top >= effective.bottom)
        {
            return;
        }
        // A nonempty intersection stays inside the i16 scene viewport.
        let clip = Rect {
            x: effective.left as i16,
            y: effective.top as i16,
            w: (effective.right - effective.left).max(0) as i16,
            h: (effective.bottom - effective.top).max(0) as i16,
        };
        match kind {
            Some(Kind::Clear) if self.services.clear.is_some() => {
                if let Some(clear) = self.services.clear {
                    unsafe { clear(self.services.context, self.target) };
                }
            }
            Some(Kind::Text) => {
                if let Some(paint) = self.services.text {
                    unsafe {
                        paint(
                            self.services.context,
                            self.target,
                            command,
                            clip,
                            text.as_ptr().cast(),
                        )
                    };
                }
            }
            Some(Kind::Bitmap | Kind::Page | Kind::TextHandle | Kind::HintText) => {
                if let Some(resources) = self.resources {
                    if let Some(paint) = resources.resource {
                        unsafe { paint(resources.context, self.target, command, clip) };
                    }
                }
            }
            _ => {
                let t = self.target;
                let target = GlyphTarget {
                    buffer: t.buffer,
                    buffer_len: t.buffer_len,
                    width: t.width,
                    height: t.height,
                    stride: t.stride,
                    origin_y: t.origin_y,
                    rows: t.rows,
                    clip: effective,
                    orientation: t.orientation,
                    plane: t.plane,
                    absolute: t.absolute,
                    strip: t.strip,
                    scanning: t.scanning,
                };
                // The sole mutable loan ends before the next service callback.
                let bytes = unsafe { slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize) };
                if let Some(mut strip) = Strip::new(target, bytes) {
                    draw::geometry(&mut strip, command);
                }
            }
        }
    }
}
/// # Safety
/// Descriptors and their buffers are aligned, live, and disjoint. Target storage
/// is exclusively writable. Services obey Paint's synchronous loan contract.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_render(
    view: *const SceneView,
    target: *const GlyphTarget,
    paint: *const Paint,
    resources: *const Paint,
) -> u8 {
    unsafe { render(view, target, paint, resources) }
}

/// # Safety
/// Same synchronous loans as xp_ui_render. Resource bindings may be absent.
pub unsafe fn render(
    view: *const SceneView,
    target: *const GlyphTarget,
    paint: *const Paint,
    resources: *const Paint,
) -> u8 {
    unsafe { render_scene::<false>(view, target, paint, resources) }
}

/// # Safety
/// A successful xp_ui_render has validated the same immutable scene, viewport and bindings.
/// The target band and services obey the same synchronous storage contract as xp_ui_render.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_replay_band(
    view: *const SceneView,
    target: *const GlyphTarget,
    paint: *const Paint,
    resources: *const Paint,
) -> u8 {
    unsafe { render_scene::<true>(view, target, paint, resources) }
}

#[inline(always)]
unsafe fn render_scene<const REPLAY: bool>(
    view: *const SceneView,
    target: *const GlyphTarget,
    paint: *const Paint,
    resources: *const Paint,
) -> u8 {
    let (Some(view), Some(target), Some(services)) = (
        unsafe { view.as_ref() },
        unsafe { target.as_ref() },
        unsafe { paint.as_ref() },
    ) else {
        return 0;
    };
    if !target.valid()
        || target.buffer.is_null()
        || target.width > i32::from(i16::MAX)
        || target.height > i32::from(i16::MAX)
    {
        return 0;
    }
    let Some(ref scene) = (unsafe { scene(view) }) else {
        return 0;
    };
    if !REPLAY
        && services.text.is_none()
        && scene.commands.iter().any(|c| c.kind == Kind::Text as u8)
    {
        return 0;
    }
    let (w, h) = if target.orientation & 1 == 0 {
        (target.height, target.width)
    } else {
        (target.width, target.height)
    };
    let screen = Rect {
        x: 0,
        y: 0,
        w: w as i16,
        h: h as i16,
    };
    let mut raster = Raster {
        target,
        services,
        resources: unsafe { resources.as_ref() },
    };
    let result = if REPLAY {
        draw::paint_validated(scene, screen, &mut raster)
    } else {
        draw::render(scene, screen, &mut raster)
    };
    u8::from(result.is_ok())
}
/// # Safety
/// view lends live immutable arrays; out is writable, aligned, and disjoint.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_hit(
    view: *const SceneView,
    x: i16,
    y: i16,
    inputs: u16,
    out: *mut Interaction,
) -> u8 {
    let (Some(view), Some(out)) = (unsafe { view.as_ref() }, unsafe { out.as_mut() }) else {
        return 0;
    };
    let Some(scene) = (unsafe { scene(view) }) else {
        return 0;
    };
    if let Some(hit) = scene.hit(x, y, inputs) {
        *out = hit;
        1
    } else {
        0
    }
}
#[repr(C)]
pub struct Resources {
    pub context: *mut c_void,
    pub text: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u16) -> *const u8>,
    pub page_range: Option<unsafe extern "C" fn(*mut c_void, u16, *mut u32, *mut u32)>,
    pub count: u16,
    pub present: u8,
    pub reserved: u8,
    pub generation: u32,
}
#[repr(C)]
pub struct Buffer {
    pub commands: *mut Command,
    pub hits: *mut Interaction,
    pub command_capacity: u16,
    pub hit_capacity: u16,
}
impl crate::model::Metrics for &Metrics {
    fn width(&mut self, font: i32, text: &[u8], style: u8) -> i32 {
        self.width.map_or(0, |f| unsafe {
            f(self.context, font, text.as_ptr(), text.len() as u16, style)
        })
    }
    fn line_height(&mut self, font: i32) -> i32 {
        self.line_height
            .map_or(0, |f| unsafe { f(self.context, font) })
    }
}
impl crate::xtc::Texts for Resources {
    fn text(&self, handle: u32) -> &[u8] {
        let mut length = 0;
        let Some(f) = self.text else {
            return &[];
        };
        let ptr = unsafe { f(self.context, handle, &mut length) };
        unsafe { loan(ptr, usize::from(length), MAX_TEXT_BYTES) }.unwrap_or(&[])
    }
}
/// # Safety
/// Resources and callbacks lend live immutable book metadata for the call.
/// state is aligned, writable and disjoint from those resources.
#[cfg(any(test, feature = "legacy-reader-oracles"))]
#[no_mangle]
pub unsafe extern "C" fn xp_ui_list_init(
    state: *mut crate::model::ListState,
    resources: *const Resources,
    page: u32,
) -> u8 {
    let (Some(state), Some(resources)) = (unsafe { state.as_mut() }, unsafe { resources.as_ref() })
    else {
        return 0;
    };
    *state = crate::model::ListState::new(0);
    if let Some(range) = resources.page_range {
        for index in 0..resources.count {
            let (mut start, mut end) = (0, 0);
            unsafe { range(resources.context, index, &mut start, &mut end) };
            if page >= start && page <= end {
                state.selected = i32::from(index);
                break;
            }
        }
    }
    1
}
/// # Safety
/// state is writable and input is readable, aligned and disjoint for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_list_update(
    state: *mut crate::model::ListState,
    input: *const crate::model::Input,
    count: u16,
    present: u8,
) -> crate::model::Effect {
    match (unsafe { state.as_mut() }, unsafe { input.as_ref() }) {
        (Some(state), Some(input)) => state.update(*input, i32::from(count), present != 0),
        _ => crate::model::Effect::default(),
    }
}
/// # Safety
/// All descriptors are aligned and live. Buffer arrays are exclusive and
/// disjoint from state, next_state, output and resources; those descriptors
/// are also mutually disjoint. Callbacks cannot reenter UI. On error scratch
/// arrays may change; state and output descriptors do not change.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_xtc_view(
    state: *const crate::model::ListState,
    layout: *const crate::xtc::Layout,
    metrics: *const Metrics,
    resources: *const Resources,
    buffer: *const Buffer,
    next_state: *mut crate::model::ListState,
    output: *mut SceneView,
) -> u8 {
    let (
        Some(state),
        Some(layout),
        Some(mut metrics),
        Some(resources),
        Some(buffer),
        Some(next_state),
        Some(output),
    ) = (
        unsafe { state.as_ref() },
        unsafe { layout.as_ref() },
        unsafe { metrics.as_ref() },
        unsafe { resources.as_ref() },
        unsafe { buffer.as_ref() },
        unsafe { next_state.as_mut() },
        unsafe { output.as_mut() },
    )
    else {
        return 0;
    };
    if buffer.commands.is_null()
        || buffer.hits.is_null()
        || usize::from(buffer.command_capacity) > MAX_COMMAND_BYTES / 32
        || usize::from(buffer.hit_capacity) > MAX_HITS
        || metrics.width.is_none()
        || metrics.line_height.is_none()
        || resources.text.is_none()
    {
        return 0;
    }
    let commands =
        unsafe { slice::from_raw_parts_mut(buffer.commands, usize::from(buffer.command_capacity)) };
    let hits = unsafe { slice::from_raw_parts_mut(buffer.hits, usize::from(buffer.hit_capacity)) };
    let Ok(mut arena) = crate::scene::Arena::new(commands, &mut [], hits) else {
        return 0;
    };
    let book = crate::xtc::Book {
        count: resources.count,
        present: resources.present != 0,
        generation: resources.generation,
    };
    let Ok(next) = crate::xtc::view(&mut arena, *state, *layout, book, &mut metrics, resources)
    else {
        return 0;
    };
    let Ok(scene) = arena.finish(Refresh::Fast, resources.generation) else {
        return 0;
    };
    *output = SceneView {
        commands: buffer.commands,
        text: core::ptr::null(),
        interactions: buffer.hits,
        generation: resources.generation,
        command_count: scene.commands.len() as u16,
        text_len: 0,
        interaction_count: scene.interactions.len() as u16,
        refresh: scene.refresh as u8,
        reserved: 0,
    };
    *next_state = next;
    1
}

#[repr(C)]
pub struct LayerView {
    pub scene: *const SceneView,
    pub paint: *const Paint,
}
/// # Safety
/// Same loans as xp_ui_render. Each of up to four scenes and its own services
/// remain live and immutable across all validation and painting.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_render_layers(
    layers: *const LayerView,
    count: u8,
    target: *const GlyphTarget,
) -> u8 {
    let Some(target) = (unsafe { target.as_ref() }) else {
        return 0;
    };
    if !target.valid()
        || target.buffer.is_null()
        || target.width > i32::from(i16::MAX)
        || target.height > i32::from(i16::MAX)
    {
        return 0;
    }
    let Some(layers) = (unsafe { loan(layers, usize::from(count), 4) }) else {
        return 0;
    };
    let (w, h) = if target.orientation & 1 == 0 {
        (target.height, target.width)
    } else {
        (target.width, target.height)
    };
    let screen = Rect {
        x: 0,
        y: 0,
        w: w as i16,
        h: h as i16,
    };
    for layer in layers {
        let (Some(view), Some(services)) = (unsafe { layer.scene.as_ref() }, unsafe {
            layer.paint.as_ref()
        }) else {
            return 0;
        };
        let Some(scene) = (unsafe { scene(view) }) else {
            return 0;
        };
        if services.text.is_none() && scene.commands.iter().any(|c| c.kind == Kind::Text as u8) {
            return 0;
        }
        if draw::validate(
            &scene,
            screen,
            &mut Raster {
                target,
                services,
                resources: Some(services),
            },
        )
        .is_err()
        {
            return 0;
        }
    }
    for layer in layers {
        if unsafe { render(layer.scene, target, layer.paint, layer.paint) } == 0 {
            return 0;
        }
    }
    1
}

/// # Safety
/// The descriptors are live, aligned, immutable snapshots for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_input_due(
    interest: *const crate::model::Interest,
    input: *const crate::model::Input,
) -> u8 {
    match (unsafe { interest.as_ref() }, unsafe { input.as_ref() }) {
        (Some(interest), Some(input)) => u8::from(interest.due(input)),
        _ => 0,
    }
}
/// # Safety
/// State is a live, aligned immutable snapshot for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_list_interest(
    state: *const crate::model::ListState,
    now_ms: u32,
) -> crate::model::Interest {
    unsafe { state.as_ref() }.map_or_else(crate::model::Interest::default, |s| s.interest(now_ms))
}

/// # Safety
/// State is exclusive; next is a disjoint immutable layout snapshot.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_list_publish(
    state: *mut crate::model::ListState,
    next: *const crate::model::ListState,
    consumed_scroll: i32,
) {
    if let (Some(state), Some(next)) = (unsafe { state.as_mut() }, unsafe { next.as_ref() }) {
        state.publish(next, consumed_scroll);
    }
}
