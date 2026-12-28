//! The Settings root and the File Transfer menu as Rust lists.
//!
//! The command arena holds `Menu` immediately after the painted commands. The render lock
//! keeps the commands, labels and optional title cut alive until `withdraw`
//! before rebuild or exit. The spare region is exclusive.
use super::*;
use crate::{
    app::{
        epub::children::list::HeaderSample, icons, network_modes::ModeRows,
        presentation_source::Source, App,
    },
    ui_plan::{Plan, Recorder},
};
use core::{cell::Cell, ffi::c_char};
use scene::list::{
    layered::{self, Again, Installed, Style, Underlay, Window},
    layers::Refusal,
    leaves::{self, Header, Leaf},
    memo::Memo,
    record, sleep_copy,
};
use xp_core::i18n::ids::{STR_BACK, STR_DIR_DOWN, STR_DIR_UP, STR_FILE_TRANSFER, STR_SELECT};
use xp_ui::{
    network::usb_view as network_view,
    reader_chrome::runtime::RowSlot,
    scene::Kind,
    settings::view::{FOOTER, HEADER},
};

/// UI_10_FONT_ID and UI_12_FONT_ID in BuiltinFontIds.h.
const DESCRIPTION_FONT: i32 = 1322569422;
const TITLE_FONT: i32 = 1831230762;

/// What the rows of a menu read. The Settings root has no `network`.
#[derive(Clone, Copy)]
#[repr(C)]
pub(in crate::app) struct Operands {
    pub(in crate::app) network: Option<ModeRows>,
    pub(in crate::app) labels: [*const c_char; 6],
}

#[repr(C)]
struct Menu {
    source: Source,
    memo: Memo,
    operands: Operands,
    commands: *const Command,
    used: usize,
}
const SLOTS: usize = size_of::<Menu>().div_ceil(size_of::<Command>());

pub(in crate::app) fn root_spare<R>(logical: usize) -> usize {
    crust_platform::display_storage::root_spare::<Command, Menu, R>(logical)
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(SLOTS == 3 && align_of::<Menu>() <= align_of::<Command>());
    assert!(core::mem::offset_of!(Menu, source) == 0);
};

/// A menu on the panel. The drop ends its update after the refresh.
pub(in crate::app) struct Painted {
    shown: Option<(Installed, *mut Menu)>,
    name: &'static str,
}
impl Drop for Painted {
    fn drop(&mut self) {
        let Some((installed, menu)) = self.shown.take() else {
            return;
        };
        // A menu without room for its record is shown, but no screen can repeat it.
        let mut unused = Memo::default();
        let memo = if menu.is_null() {
            &mut unused
        } else {
            unsafe { ptr::addr_of_mut!((*menu).memo) }
        };
        unsafe { Memo::finish(memo, installed, menu.cast_const().cast(), self.name) };
    }
}

/// Record a menu and lend it to the panel. The buffered painter gets a refused menu.
/// `spare` starts at the end of the painted commands.
#[inline(never)]
pub(in crate::app) unsafe fn present(
    app: &'static App,
    scene: &Scene<'_>,
    operands: Operands,
    spare: (*mut Command, usize),
    buffered: &Paint,
) -> Option<Painted> {
    let (screen, name) = if operands.network.is_none() {
        (SimpleScreen::SettingsRoot, "Settings root")
    } else {
        (SimpleScreen::NetworkModes, "Network modes")
    };
    if scene.refresh != Refresh::None {
        if let Some(shown) = show(app, scene, operands, spare) {
            return Some(Painted {
                shown: Some(shown),
                name,
            });
        }
    }
    let view = scene::wire(scene);
    (scene::simple_screen(app.resources, screen, ptr::null(), &view, buffered) != 0)
        .then_some(Painted { shown: None, name })
}

#[inline(never)]
unsafe fn show(
    app: &'static App,
    scene: &Scene<'_>,
    operands: Operands,
    (spare, count): (*mut Command, usize),
) -> Option<(Installed, *mut Menu)> {
    let (commands, used) = (scene.commands.as_ptr(), scene.commands.len());
    let mut menu = ptr::null_mut::<Menu>();
    if count >= SLOTS && commands.wrapping_add(used) == spare {
        menu = spare.cast();
        if !menu.is_aligned() {
            return None;
        }
        menu.write(Menu {
            source: Source {
                owner: menu.cast(),
                replay: xp_menu_replay,
            },
            memo: Memo::default(),
            operands,
            commands,
            used,
        });
    }
    let title = app.resources.translate(STR_SETTINGS_TITLE).data;
    let fonts = scene::list::target().fonts;
    let mut cut = ptr::null_mut::<Command>();
    if operands.network.is_none()
        && count > SLOTS
        && crate::font_sd::control(fonts).face(TITLE_FONT).is_some()
    {
        cut = spare.add(count - 1);
        // A language change selects a different immutable translation address.
        if (*cut).resource != crust_platform::display_storage::translation_key(title.addr()) {
            cut.write(Command::default());
        }
    }
    let _space = operands.spaces();
    let labels = Labels::new(app, operands, cut, None);
    let recorder = labels.recorder();
    let installed = layered::prepare(
        app,
        scene,
        &recorder,
        Style::PLAIN,
        Window::None,
        ptr::null_mut(),
    )
    .ok()?;
    if let Some(cut) = cut.as_mut() {
        if installed.partial() {
            *cut = Command::default();
        }
        cut.resource = crust_platform::display_storage::translation_key(title.addr());
        cut.generation = record::generation(fonts);
    }
    if !menu.is_null() {
        (*menu).memo.sample = labels.sample.get();
    }
    Some((installed, menu))
}

impl Operands {
    /// The descriptions of the network menu measure the spaces between their words.
    unsafe fn spaces(&self) -> Option<record::Files> {
        (self.network.is_some()).then(|| record::space(DESCRIPTION_FONT))
    }
}

/// The operands of one recording.
struct Labels {
    app: &'static App,
    operands: Operands,
    cut: *mut Command,
    sample: Cell<Option<HeaderSample>>,
}
impl Labels {
    fn new(
        app: &'static App,
        operands: Operands,
        cut: *mut Command,
        sample: Option<HeaderSample>,
    ) -> Self {
        Self {
            app,
            operands,
            cut,
            sample: Cell::new(sample),
        }
    }

    fn recorder(&self) -> Recorder {
        Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_menu_valid),
            resource: Some(xp_menu_leaf),
            preview: ptr::null_mut(),
        }
    }

    #[inline(never)]
    unsafe fn leaf(&self, command: &Command) -> Option<Leaf> {
        let text = |id| self.app.resources.translate(id);
        let network = self.operands.network.is_some();
        let (header, footer) = if network {
            (network_view::HEADER, network_view::FOOTER)
        } else {
            (HEADER, FOOTER)
        };
        let handle = command.resource;
        if handle == header {
            if network {
                return Some(Leaf::Header(Header::titled(text(STR_FILE_TRANSFER).data)));
            }
            return Some(Leaf::Header(Header {
                trailing: super::super::version().as_ptr().cast(),
                cut: self.cut,
                ..Header::titled(text(STR_SETTINGS_TITLE).data)
            }));
        }
        if handle == footer {
            return Some(Leaf::Footer {
                labels: [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN].map(text),
                mapped: false,
            });
        }
        if let Some(rows) = self.operands.network {
            let labels = rows.labels(self.app);
            if command.kind == Kind::Bitmap as u8 {
                return labels.icon(handle).map(|bits| Leaf::Icon {
                    bits,
                    size: 32,
                    scene_clip: false,
                });
            }
            return labels.text(handle).ok().map(Leaf::Text);
        }
        let (row, slot) = RowSlot::decode(handle)?;
        let label = *self.operands.labels.get(usize::from(row))?;
        match slot {
            RowSlot::Label => Leaf::label(label.cast()),
            RowSlot::Icon => Some(Leaf::Icon {
                bits: icons::settings_bits(row.into()),
                size: 32,
                scene_clip: true,
            }),
            _ => None,
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_menu_valid(_: Raw, handle: u32, generation: u32) -> bool {
    generation == 1 && handle != 0
}
#[no_mangle]
unsafe extern "C" fn xp_menu_leaf(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: xp_ui::scene::Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let labels = &*raw.cast::<Labels>();
    let Some(leaf) = labels.leaf(command) else {
        return false;
    };
    let mut sample = labels.sample.get();
    let drawn = leaves::draw(plan, command, clip, &leaf, &mut sample);
    labels.sample.set(sample);
    drawn
}

fn painted(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}

/// What the displayed menu in `slot` remembers.
pub(in crate::app) unsafe fn memo<'a>(slot: Raw) -> &'a Memo {
    &(*slot.cast::<Menu>()).memo
}

/// Freeze a rebuilt network menu into `out` if it still has the picture of `memo`.
#[inline(never)]
pub(in crate::app) unsafe fn freeze_network(
    app: &'static App,
    memo: &Memo,
    network: ModeRows,
    commands: &[Command],
    out: Raw,
) -> Result<(), Refusal> {
    let operands = Operands {
        network: Some(network),
        labels: [ptr::null(); 6],
    };
    again(app, operands, memo, commands)?.give(&memo.receipt, true, out)
}

// Overlays can visit a menu that is no longer the top source. Only the repeat
// copier requires current identity. A denied copy falls back to one frozen plan.
#[no_mangle]
unsafe extern "C" fn xp_menu_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let menu = slot.cast::<Menu>();
    let commands = (*menu).commands;
    let used = (*menu).used;
    if commands.is_null()
        || !(1..=128).contains(&used)
        || commands.wrapping_add(used) != slot.cast()
    {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let commands = core::slice::from_raw_parts(commands, used);
    if repeat
        && !out.is_null()
        && xp_native_simple_current(slot)
        && copy(app, &*menu, commands, out)
    {
        return true;
    }
    let Ok(again) = again(app, (*menu).operands, &(*menu).memo, commands) else {
        return false;
    };
    again
        .lend((*menu).memo.published(menu.cast()), visit, context, out)
        .is_ok()
}

#[inline(never)]
unsafe fn copy(app: &'static App, menu: &Menu, commands: &[Command], out: Raw) -> bool {
    let labels = Labels::new(app, menu.operands, ptr::null_mut(), None);
    sleep_copy::described(
        app,
        commands,
        &menu.memo.receipt,
        menu.memo.sample,
        Underlay::Standard,
        sleep_copy::First::Now,
        out,
        &mut |command| labels.leaf(command),
    )
}

#[inline(never)]
unsafe fn again(
    app: &'static App,
    operands: Operands,
    memo: &Memo,
    commands: &[Command],
) -> Result<Again, Refusal> {
    let _space = operands.spaces();
    let labels = Labels::new(app, operands, ptr::null_mut(), memo.sample);
    layered::reproduce(
        app,
        &painted(commands),
        &labels.recorder(),
        Style::PLAIN,
        &memo.receipt,
        memo.signature,
    )
}
