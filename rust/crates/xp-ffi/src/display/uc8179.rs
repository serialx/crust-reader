use super::*;
use xp_display::ultrachip::x4::{Config, Kind, X4};

#[cfg(not(feature = "band-only"))]
use super::ultrachip::data;
use super::ultrachip::Allocator;
#[repr(C)]
struct State {
    header: Header,
    platform: *const Platform,
    panel: X4,
}
const _: () = assert!(size_of::<State>() <= 20 + 5 * size_of::<*const c_void>());
const _: () = assert!(align_of::<State>() <= align_of::<*const c_void>());
#[cfg(feature = "display-uc8179")]
#[inline(always)]
pub(super) unsafe fn dispatch(action: Action<'_>) -> u32 {
    dispatch_x4(action, UC8179)
}
#[inline(always)]
pub(super) unsafe fn dispatch_x4(action: Action<'_>, controller: u32) -> u32 {
    match action {
        Action::Size => size_of::<State>() as u32,
        Action::Align => align_of::<State>() as u32,
        Action::Init {
            storage,
            config,
            options,
        } => {
            if config.width != 800
                || config.height != 480
                || config.flags != 0
                || config.variant > 255
                || options.controller_config_version != 1
                || config.controller_config.is_null()
                || config.controller_config_size as usize != size_of::<Config>()
                || !(config.controller_config as usize).is_multiple_of(align_of::<Config>())
            {
                return INVALID;
            }
            let cfg = &*config.controller_config.cast::<Config>();
            if cfg.controller_height < 480
                || cfg.controller_height > 600
                || cfg.gate_offset > cfg.controller_height - 480
                || cfg.psram > 1
                || cfg.classic > 1
                || cfg.row_reverse > 1
                || cfg.mirror > 1
            {
                return INVALID;
            }
            storage.cast::<State>().write(State {
                header: Header::new(controller),
                platform: options.platform,
                panel: X4::new(
                    800,
                    480,
                    if controller == UC8179 {
                        Kind::Uc8179
                    } else {
                        Kind::Uc8279
                    },
                    config.variant as u8,
                    cfg,
                ),
            });
            OK
        }
        Action::Drop(storage) => {
            let s = &mut *storage.cast::<State>();
            s.panel.release(&mut Allocator(s.platform));
            core::ptr::drop_in_place(storage.cast::<State>());
            OK
        }
        Action::Capabilities { storage, mode } => {
            (*storage.cast::<State>()).panel.capabilities(mode)
        }
        Action::Execute {
            storage,
            bus,
            request: r,
            result,
        } => {
            let s = &mut *storage.cast::<State>();
            let p = &mut s.panel;
            let mut memory = Allocator(s.platform);
            #[cfg(feature = "band-only")]
            let mut d: Option<&[u8]> = None;
            #[cfg(not(feature = "band-only"))]
            let mut d = match data(
                r,
                if r.operation == OP_GRAY_STRIP {
                    usize::from(r.height) * 100
                } else {
                    48000
                },
            ) {
                Ok(d) => d,
                Err(e) => return e,
            };
            let value = match execute(
                p,
                bus,
                r,
                d.as_mut(),
                &mut memory,
                cfg!(feature = "band-only") || r.flags & FLAG_RESIDENT_SOURCE != 0,
            ) {
                Ok(value) => value,
                Err(e) => return e,
            };
            if !result.is_null() {
                *result = value;
            }
            OK
        }
        #[cfg(not(feature = "band-only"))]
        Action::Extra {
            storage,
            operation: 1,
            version: 1,
            payload,
            size,
        } => {
            use xp_display::ultrachip::x4::text::TextComposer;
            if size as usize != size_of::<*const TextComposer>()
                || payload.is_null()
                || !payload.cast::<*const TextComposer>().is_aligned()
            {
                return INVALID;
            }
            let table = *payload.cast::<*const TextComposer>();
            if table.is_null() || !table.is_aligned() {
                return INVALID;
            }
            (*storage.cast::<State>()).panel.bind_text(&*table);
            OK
        }
        Action::Extra { .. } => UNSUPPORTED,
    }
}

fn execute(
    p: &mut X4,
    bus: &mut impl xp_display::Bus,
    r: &DisplayRequest,
    d: Option<&mut impl xp_display::ultrachip::x4::Image>,
    memory: &mut Allocator,
    resident: bool,
) -> Result<u32, u32> {
    let off = r.flags & FLAG_TURN_OFF != 0;
    let factory = r.flags & FLAG_FACTORY != 0;
    let mut value = RESULT_COMMITTED;
    match r.operation {
        OP_BEGIN => p.begin(bus, memory, resident),
        OP_SLEEP => p.sleep(bus),
        OP_READER_REFRESH => p.reader(r.arg != 0),
        OP_REFRESH_VCOM => p.measure(bus, memory)?,
        OP_SET_VCOM => p.set_vcom(u8::try_from(r.arg).map_err(|_| INVALID)?),
        OP_QUERY => {
            if p.text_pending() {
                value |= RESULT_GRAY_IN_FLIGHT;
            }
        }
        OP_GRAY_BASE_START => {
            let Some(d) = d else { return Err(INVALID) };
            if r.mode > 2 {
                return Err(INVALID);
            }
            p.gray_base_start(bus, d, r.mode, off)?;
            value |= RESULT_ASYNC;
        }
        OP_GRAY_STRIP => {
            if r.mode > 1 {
                return Err(INVALID);
            }
            p.strip(bus, r.mode as u8, d.map(|d| d.bytes()), r.y, r.height)?;
        }
        OP_DISPLAY_FINISH if p.text_pending() => p.finish_text(bus),
        OP_DISPLAY | OP_DISPLAY_WINDOW | OP_DISPLAY_START => {
            let Some(d) = d else {
                return Err(INVALID);
            };
            if r.mode > 2 {
                return Err(INVALID);
            }
            if r.operation == OP_DISPLAY_START {
                p.start(bus, d, r.mode, off)?;
                value |= RESULT_ASYNC;
            } else if r.operation == OP_DISPLAY_WINDOW {
                p.display_window(bus, d, [r.x, r.y, r.width, r.height], off)?;
            } else {
                p.display(bus, d, r.mode, off)?;
            }
        }
        OP_DISPLAY_FINISH => {
            let Some(d) = d else {
                return Err(INVALID);
            };
            p.finish(bus, d)?;
        }
        OP_GRAY_BEGIN => {
            if r.mode > 2 || r.arg > 2 {
                return Err(INVALID);
            }
            p.gray_begin(bus, d, r.mode, r.arg, off)?;
        }
        OP_GRAY_BASE => {
            if r.mode > 2 {
                return Err(INVALID);
            }
            p.gray_base(bus, d, r.mode, off)?;
        }
        OP_GRAY_LSB => p.lsb(bus, d)?,
        OP_GRAY_MSB => p.msb(bus, d)?,
        OP_GRAY_DISPLAY => p.gray(bus, off, factory, d)?,
        OP_GRAY_CALIBRATE => p.gray(bus, false, true, d)?,
        OP_GRAY_CLEANUP => p.cleanup(bus, d)?,
        OP_RESYNC => p.resync(),
        OP_SKIP_INITIAL_RESYNC => p.skip_initial(),
        OP_SEED_PREVIOUS | OP_GRAY_PRECONDITION | OP_GRAY_PREPARE | OP_GRAY_REVERT
        | OP_BACKGROUND | OP_BEGIN_WORK | OP_ABORT_POST | OP_MAINTENANCE | OP_IDLE
        | OP_COMPLETE_NEXT | OP_FULL_COMPLETES | OP_ACCENT | OP_FAST_CUTOFF | OP_HOLD_FULL
        | OP_CUSTOM_LUT => {}
        _ => return Err(UNSUPPORTED),
    }
    Ok(value)
}

#[cfg(feature = "ssd1677-resident")]
pub(super) unsafe fn execute_source(
    storage: *mut c_void,
    bus: &mut &DisplayBus,
    r: &DisplayRequest,
    source: &mut DisplaySource,
    plane: Option<crate::display_source::PaintPlane>,
) -> Result<u32, u32> {
    if source.width != 800 || source.rows != 80 || r.flags & FLAG_RESIDENT_SOURCE == 0 {
        return Err(INVALID);
    }
    let paint = source.paint.ok_or(INVALID)?;
    let ctx = source.ctx;
    let mut bands = xp_display::ultrachip::x4::bands::Bands {
        prepared: plane.is_none()
            && source.struct_size as usize
                == size_of::<crate::display_source::DisplayPlaneSource>(),
        scratch: core::slice::from_raw_parts_mut(source.scratch, 8000),
        paint: |requested: Option<u8>, dest: &mut [u8], y, rows| {
            let status = match (requested, plane) {
                (Some(p), Some(render)) => render(ctx, dest.as_mut_ptr(), y, rows, p),
                (None, _) | (Some(0), None) => paint(ctx, dest.as_mut_ptr(), y, rows),
                (Some(_), None) => return Err(INVALID),
            };
            if status == OK {
                Ok(())
            } else {
                Err(status)
            }
        },
    };
    let s = &mut *storage.cast::<State>();
    execute(
        &mut s.panel,
        bus,
        r,
        Some(&mut bands),
        &mut Allocator(s.platform),
        true,
    )
}
