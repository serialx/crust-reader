//! The display task owns the command arena and all labels referenced by
//! the last band receipt. No replay reads live sockets, input or server state.
use super::*;
use crate::{
    app::{self as application, scene, text_fit::fit_label},
    ui_network::{xp_ui_network_calibre_progress, Progress},
};
use core::ffi::{c_char, CStr};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::Paint,
    network::{
        calibre_view as cv,
        usb_view::{FOOTER, HEADER},
        web_view as wv,
    },
    scene::{Arena, Command, Refresh},
};

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
mod bands;

unsafe extern "C" {
    // SAFETY: the native leaf writes only screen and font IDs and retains no borrow.
    safe fn xp_transfer_layout(out: &mut cv::Layout) -> u8;
}

/// All callers start with a zeroed layout and hold the render lock.
fn transfer_layout(out: &mut cv::Layout) -> xp_ui::theme::Theme {
    let theme = xp_ui::theme::Theme::installed(xp_transfer_layout(out));
    out.top_padding = theme.top_padding();
    out.header_height = theme.header_height();
    out.tab_height = theme.tab_bar_height();
    out.spacing = theme.vertical_spacing();
    out.side_padding = theme.content_side_padding();
    out.progress_height = theme.progress_bar_height();
    theme
}

#[repr(C)]
struct Labels {
    title: *const c_char,
    exit: *const c_char,
    ssid: *const c_char,
    address: *const c_char,
    text: [*const c_char; 12],
    bar: Progress,
    calibre: bool,
}
pub(super) struct Frame {
    commands: [Command; 16],
    first: Text,
    second: Text,
    third: Text,
    network: Network,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    shown: MaybeUninit<bands::Record>,
}
pub(super) unsafe fn init(p: *mut Frame) {
    ptr::addr_of_mut!((*p).commands).write_bytes(0, 1);
    ptr::addr_of_mut!((*p).network).write(Network::default());
    ptr::addr_of_mut!((*p).first).write(Text::default());
    ptr::addr_of_mut!((*p).second).write(Text::default());
    ptr::addr_of_mut!((*p).third).write(Text::default());
}
pub(super) fn forget(_owner: &Transfer) {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    scene::shown_list::withdraw(unsafe { ptr::addr_of!((*_owner.frame.get()).shown) })
}
fn tr(id: u16) -> *const c_char {
    application::web_services::tr(id)
}
fn bytes(p: *const c_char) -> &'static [u8] {
    // Private helper for immutable translations only.
    unsafe { CStr::from_ptr(p).to_bytes() }
}
fn fit(r: &abi::Resources, font: i32, source: &[u8], width: i16, out: &mut Text) -> Option<()> {
    let mut n = 0;
    *out = Text::read(source.len() + 4, |buffer| {
        n = fit_label(source, buffer, width.into(), |s| unsafe {
            r.text_width(abi::Text::from_bytes(s), font, 0)
        });
    })
    .ok()?;
    out.resize_terminated(n)?;
    Some(())
}
#[inline(never)]
fn labels(
    owner: &Transfer,
    layout: &cv::Layout,
    model: &Model,
    names: &Names,
    frame: &mut Frame,
    labels: &mut Labels,
) -> Option<()> {
    let r = owner.app.resources;
    let ap = model.web.is_ap != 0;
    frame.network = model.network;
    labels.ssid = frame.network.ssid.as_ptr().cast();
    let ip = unsafe { CStr::from_ptr(frame.network.ip.as_ptr().cast()).to_bytes() };
    labels.calibre = owner.calibre;
    labels.exit = tr(STR_EXIT);
    labels.title = tr(if owner.calibre {
        STR_CALIBRE_WIRELESS
    } else if ap {
        STR_HOTSPOT_MODE
    } else {
        STR_FILE_TRANSFER
    });
    if owner.calibre {
        frame
            .first
            .assign_parts(&[bytes(tr(STR_IP_ADDRESS_PREFIX)), ip])
            .ok()?;
        labels.address = frame.first.wire().data.cast();
        for (i, key) in [
            STR_CALIBRE_STARTING,
            STR_CONNECTION_FAILED,
            STR_CALIBRE_SETUP,
            STR_CALIBRE_INSTRUCTION_1,
            STR_CALIBRE_INSTRUCTION_2,
            STR_CALIBRE_INSTRUCTION_3,
            STR_CALIBRE_INSTRUCTION_4,
            STR_CALIBRE_STATUS,
        ]
        .into_iter()
        .enumerate()
        {
            labels.text[2 + i] = tr(key);
        }
        for c in &frame.commands[..14] {
            let (prefix, name, target) = match c.resource {
                cv::PROGRESS => {
                    labels.bar = xp_ui_network_calibre_progress(
                        c.rect,
                        model.calibre.received,
                        model.calibre.total,
                    );
                    continue;
                }
                cv::RECEIVING => (STR_CALIBRE_RECEIVING, &names.upload, &mut frame.second),
                cv::COMPLETED => (STR_CALIBRE_RECEIVED, &names.completed, &mut frame.third),
                _ => continue,
            };
            let slot = &mut labels.text[(c.resource - cv::SUBHEADER) as usize];
            if c.resource == cv::RECEIVING && name.is_empty() {
                *slot = tr(prefix);
                continue;
            }
            let mut joined = Text::default();
            joined
                .assign_parts(&[
                    bytes(tr(prefix)),
                    if c.resource == cv::RECEIVING {
                        b": "
                    } else {
                        b""
                    },
                    name.bytes(),
                ])
                .ok()?;
            fit(
                r,
                layout.small_font,
                joined.bytes(),
                c.rect.w - c.rect.x * 2,
                target,
            )?;
            *slot = target.wire().data.cast();
        }
    } else {
        let ssid = unsafe { CStr::from_ptr(labels.ssid).to_bytes() };
        if ap {
            frame
                .first
                .assign_parts(&[b"WIFI:T:nopass;S:", ssid, b";;"])
                .ok()?;
        }
        let host = if ap {
            b"crosspoint.local".as_slice()
        } else {
            ip
        };
        frame.second.assign_parts(&[b"http://", host, b"/"]).ok()?;
        frame
            .third
            .assign_parts(&[
                bytes(tr(STR_OR_HTTP_PREFIX)),
                if ap { ip } else { b"crosspoint.local" },
                b"/",
            ])
            .ok()?;
        labels.text[1..10].copy_from_slice(&[
            tr(STR_STARTING_HOTSPOT),
            tr(STR_CONNECT_WIFI_HINT),
            frame.first.wire().data.cast(),
            labels.ssid,
            tr(STR_OPEN_URL_HINT),
            tr(STR_SCAN_QR_HINT),
            frame.second.wire().data.cast(),
            frame.second.wire().data.cast(),
            frame.third.wire().data.cast(),
        ]);
    }
    Some(())
}

#[repr(C)]
struct Capture {
    labels: Labels,
    layout: cv::Layout,
    status_top: Option<i16>,
    previous: u32,
}
unsafe extern "C" fn valid(_: *mut c_void, h: u32, g: u32) -> u8 {
    (g == 1
        && (matches!(h, HEADER | FOOTER)
            || (cv::SUBHEADER..=cv::COMPLETED).contains(&h)
            || (wv::SUBHEADER..=wv::ALTERNATE_URL).contains(&h)))
    .into()
}

#[cfg(not(all(feature = "band-only", feature = "simple-band-compare")))]
unsafe fn draw_text(r: &abi::Resources, c: &Command, clip: xp_ui::scene::Rect, p: *const c_char) {
    if p.is_null() {
        return;
    }
    let text = abi::Text::from_terminated(CStr::from_ptr(p).to_bytes_with_nul());
    let mut cmd = *c;
    if cmd.max_lines == 0 && cmd.align == 1 {
        let width = r.text_width(text, cmd.font, cmd.style);
        cmd.rect.x = ((i32::from(cmd.rect.w) - width) / 2) as i16;
        cmd.align = 0;
    }
    r.draw_text(&cmd, clip, text)
}
#[cfg(not(feature = "band-only"))]
#[inline(never)]
unsafe fn subheader(r: &abi::Resources, labels: &Labels, c: &Command, clip: xp_ui::scene::Rect) {
    let mut layout = cv::Layout::default();
    let theme = transfer_layout(&mut layout);
    let pad = layout.side_padding;
    let lyra = theme.is_lyra();
    let rect = c.rect;
    let mut width = rect.w - 2 * pad;
    let mut text = Text::default();
    if !labels.address.is_null() {
        let font = layout.small_font;
        if fit(
            r,
            font,
            CStr::from_ptr(labels.address).to_bytes(),
            width,
            &mut text,
        )
        .is_none()
        {
            return;
        }
        let w = r.text_width(text.wire(), font, 0) as i16;
        let command = Command {
            font,
            rect: xp_ui::scene::Rect {
                x: rect.x + rect.w - pad - w,
                y: rect.y + 7,
                ..Default::default()
            },
            ..Default::default()
        };
        r.draw_text(&command, clip, text.wire());
        width -= w + if lyra { 8 } else { 10 };
    }
    if width > 0 {
        let font = if lyra { layout.font10 } else { layout.font12 };
        if fit(
            r,
            font,
            CStr::from_ptr(labels.ssid).to_bytes(),
            width,
            &mut text,
        )
        .is_none()
        {
            return;
        }
        let command = Command {
            font,
            rect: xp_ui::scene::Rect {
                x: rect.x + pad,
                y: rect.y + if lyra { 6 } else { 0 },
                ..Default::default()
            },
            ..Default::default()
        };
        r.draw_text(&command, clip, text.wire());
    }
    if lyra {
        scene::shape(&application::wifi::paint::underline(rect))
    }
}

/// Paint a leaf that is not a header, a footer or a QR code.
#[cfg(not(feature = "band-only"))]
unsafe fn label(r: &abi::Resources, l: &Labels, cmd: &Command, clip: xp_ui::scene::Rect) {
    match cmd.resource {
        cv::SUBHEADER | wv::SUBHEADER => subheader(r, l, cmd, clip),
        cv::PROGRESS if l.bar.label[0] == 0 => {}
        cv::PROGRESS => {
            let (bar, label) = (&l.bar, l.bar.label.as_ptr().cast());
            progress(r, bar.outline, bar.fill, bar.label_y, label, clip)
        }
        h => draw_text(r, cmd, clip, l.text[(h % 100) as usize]),
    }
}
#[cfg(not(all(feature = "band-only", feature = "simple-band-compare")))]
unsafe fn progress(
    r: &abi::Resources,
    outline: xp_ui::scene::Rect,
    fill: xp_ui::scene::Rect,
    label_y: i16,
    label: *const c_char,
    clip: xp_ui::scene::Rect,
) {
    use xp_ui::scene::Kind;
    scene::shape(&Command {
        kind: Kind::Stroke as u8,
        rect: outline,
        width: 1,
        ..Default::default()
    });
    if fill.w > 0 {
        scene::shape(&Command {
            kind: Kind::Fill as u8,
            rect: fill,
            ..Default::default()
        })
    }
    let mut layout = cv::Layout::default();
    transfer_layout(&mut layout);
    let command = Command {
        font: layout.font10,
        rect: xp_ui::scene::Rect {
            w: layout.screen.w,
            y: label_y,
            ..Default::default()
        },
        align: 1,
        ..Default::default()
    };
    draw_text(r, &command, clip, label)
}

#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw(
    raw: *mut c_void,
    target: *const xp_core::glyph::GlyphTarget,
    c: *const Command,
    clip: xp_ui::scene::Rect,
) {
    let l = &(*raw.cast::<Capture>()).labels;
    let Some(app) = app() else { return };
    let r = app.resources;
    let cmd = &*c;
    match cmd.resource {
        HEADER => application::header::reader(
            cmd.rect,
            abi::Text::from_terminated(CStr::from_ptr(l.title).to_bytes_with_nul()),
            false,
        ),
        FOOTER => {
            let empty = abi::TerminatedText::from_cstr(c"");
            r.draw_footer(&[r.translate_terminated(STR_EXIT), empty, empty, empty])
        }
        wv::WIFI_QR | wv::URL_QR => application::catalog::shell::paint::qr(
            r,
            target,
            cmd.rect,
            l.text[(cmd.resource - wv::SUBHEADER) as usize],
        ),
        _ => label(r, l, cmd, clip),
    }
}

#[inline(never)]
unsafe fn prepare(owner: &Transfer) -> Option<Refresh> {
    let mut cap: Capture = mem::zeroed();
    let r = owner.app.resources;
    let (used, refresh) = owner.names(|names| {
        let m = owner.model.with(|m| *m);
        if !owner.calibre
            && m.web.phase != web::Phase::Running as u8
            && m.web.phase != web::Phase::ApStarting as u8
        {
            return Some((0, Refresh::None));
        }
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if owner.calibre {
            // Only a complete paint publishes this visit's record. A popup may still
            // refer to it underneath, so compare the displayed source itself.
            let slot = (*owner.frame.get()).shown.as_ptr();
            if application::presentation_source::xp_native_sleep_displayed().cast() == slot {
                cap.previous = (*slot).shown.slot.receipt.outside();
            }
        }
        forget(owner);
        let frame = &mut *owner.frame.get();

        let layout = &mut cap.layout;
        transfer_layout(layout);
        layout.line10 = r.line_height(layout.font10) as i16;
        let count = if owner.calibre { 14 } else { 16 };
        frame.commands.fill(Command::default());
        let mut arena = Arena::new(&mut frame.commands[..count], &mut [], &mut []).ok()?;
        let refresh = if owner.calibre {
            let state = &m.calibre;
            if state.phase == calibre::Phase::Running as u8 {
                let font =
                    crate::font_registry::Owner::data(r.font_owner.get().cast(), layout.font12, 0);
                layout.text_height12 = font.as_ref().map_or(0, |f| f.ascender as i16);
            } else if matches!(state.phase, 1 | 3) {
                let error = state.phase == 3;
                layout.banner_width = r.text_width(
                    r.translate(if error {
                        STR_CONNECTION_FAILED
                    } else {
                        STR_CALIBRE_STARTING
                    }),
                    layout.font12,
                    error.into(),
                ) as i16;
            }
            let now = if state.phase == 2 && state.completed_at != 0 {
                xp_web_ticks()
            } else {
                0
            };
            cap.status_top = cv::view(&mut arena, state, layout, now).ok()?;
            Refresh::Fast
        } else {
            let l = wv::Layout {
                screen: layout.screen,
                font: layout.font10,
                small_font: layout.small_font,
                top_padding: layout.top_padding,
                header_height: layout.header_height,
                tab_height: layout.tab_height,
                spacing: layout.spacing,
                side_padding: layout.side_padding,
                line_height: layout.line10,
                wifi_connected: (m.web.phase == web::Phase::Running as u8
                    && m.web.is_ap == 0
                    && xp_web_station_connected())
                .into(),
                reserved: [0; 3],
            };
            wv::view(&mut arena, &m.web, &l).ok()?
        };
        let scene = arena.finish(refresh, 1).ok()?;
        let used = scene.commands.len();
        labels(owner, layout, &m, names, frame, &mut cap.labels)?;
        Some((used, refresh))
    })?;
    if refresh == Refresh::None {
        return Some(refresh);
    }
    // Labels now refer only to frame-owned storage or immutable translations.
    // Release the transfer mutex before calling the presenter and panel.
    let commands = &(*owner.frame.get()).commands;
    let scene = xp_ui::scene::Scene {
        commands: &commands[..used],
        text: &[],
        interactions: &[],
        generation: 1,
        refresh,
    };
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    {
        let slot = ptr::addr_of_mut!((*owner.frame.get()).shown);
        let shown = bands::show(owner.app, slot, &cap, scene.commands, refresh);
        if shown.is_some() || cfg!(feature = "band-only") {
            return shown.map(|()| refresh);
        }
    }
    let bindings = Paint {
        context: ptr::from_mut(&mut cap).cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid),
        #[cfg(not(feature = "band-only"))]
        resource: Some(draw),
        #[cfg(feature = "band-only")]
        resource: None,
    };
    // No refresh kind: the bands above were the only list on the panel.
    let painted = scene::present(
        r,
        scene::SimpleScreen::Transfer,
        ptr::null(),
        &scene,
        &bindings,
        Refresh::None,
    )?;
    if refresh == Refresh::Fast {
        (r.refresh)(refresh as u8)
    }
    drop(painted);
    Some(refresh)
}
pub(super) fn render(owner: &Transfer) -> bool {
    unsafe { prepare(owner).is_some() }
}
