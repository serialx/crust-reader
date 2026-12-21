use super::*;
use crate::app::{epub::option_popup::text_settings, scene};
use xp_ui::{
    ffi::{Buffer, Paint, SceneView},
    reader_chrome::{
        list::{Row, FOOTER, HEADER},
        runtime::ThemeMode,
    },
    reader_chrome_ffi::Rows,
    runtime::Publication,
    text_settings::view::{PREVIEW, TAB_BASE},
};

pub(super) unsafe fn label(
    language: u8,
    kind: u8,
    index: u8,
    value: u8,
    scratch: *mut u8,
) -> abi::Text {
    let p = policy::ffi::label(
        language,
        kind,
        index,
        value,
        scratch.cast(),
        if scratch.is_null() { 0 } else { 16 },
    );
    if p.is_null() {
        return abi::Text::from_terminated(b"\0");
    }
    abi::Text::from_bytes(CStr::from_ptr(p).to_bytes())
}

impl Owner {
    unsafe fn text(&self, h: u32) -> Option<abi::Text> {
        let f = &*self.frame.get();
        let s = &f.rendering;
        let name = |kind, index| label(s.language, kind, index, 0, ptr::null_mut());
        if h == FOOTER {
            return Some(label(
                s.language,
                5,
                s.tab,
                s.tabs[s.tab as usize].selected as u8,
                ptr::null_mut(),
            ));
        }
        if (TAB_BASE..TAB_BASE + 4).contains(&h) {
            return Some(name(0, (h - TAB_BASE) as u8));
        }
        if h == 0 || h >= HEADER {
            return None;
        }
        let i = ((h - 1) / 4) as usize;
        let value = (h - 1) % 4 == 2;
        Some(match s.tab {
            0 | 1 if value => app().resources.translate(ids::STR_SELECTED),
            0 => (&*self.families.get()).get(i)?.wire(),
            1 => abi::Text::from_bytes(
                CStr::from_ptr((&*self.sizes.get()).get(i)?.label.as_ptr().cast()).to_bytes(),
            ),
            2 if value => *f.labels.get(i)?,
            2 => name(1, i as u8),
            3 if i < 4 => name(2, i as u8),
            #[cfg(feature = "vector-fonts")]
            3 if i == 4 => {
                if value {
                    publisher(f.publisher)
                } else {
                    app().resources.translate(ids::STR_PUBLISHER_FONTS)
                }
            }
            _ => return None,
        })
    }

    unsafe fn rows(&self) -> Rows {
        unsafe extern "C" fn row(p: *mut c_void, i: u16, out: *mut Row) -> u8 {
            let f = &*(*p.cast::<Owner>()).frame.get();
            let s = &f.rendering;
            let h = u32::from(i) * 4 + 1;
            let mut r = Row {
                label: h,
                ..Default::default()
            };
            let i = i as usize;
            let toggle = match s.tab {
                0 if i != s.family as usize => None,
                1 if i != s.size as usize => None,
                2 if i == 3 => Some(i),
                3 if i < 4 => Some(i + 7),
                _ => {
                    r.value = h + 2;
                    None
                }
            };
            if let Some(index) = toggle {
                r.toggle = 1;
                r.checked = u8::from(f.values.fields[index] != 0);
            }
            out.write(r);
            1
        }
        unsafe extern "C" fn width(p: *mut c_void, h: u32, font: i32, bold: u8) -> i32 {
            (*p.cast::<Owner>())
                .text(h)
                .map_or(-1, |t| app().resources.text_width(t, font, bold))
        }
        unsafe extern "C" fn height(
            p: *mut c_void,
            h: u32,
            font: i32,
            bold: u8,
            lines: u8,
            w: i16,
        ) -> i32 {
            (*p.cast::<Owner>()).text(h).map_or(-1, |t| {
                app()
                    .resources
                    .wrapped_height(t, font, w, bold, lines)
                    .into()
            })
        }
        unsafe extern "C" fn line(_: *mut c_void, font: i32) -> i32 {
            app().resources.line_height(font)
        }
        unsafe extern "C" fn window(_: *mut c_void, _: u16, _: u16) -> u8 {
            1
        }
        let s = &(*self.frame.get()).rendering;
        Rows {
            context: ptr::from_ref(self).cast_mut().cast(),
            row: Some(row),
            text_width: Some(width),
            text_height: Some(height),
            line_height: Some(line),
            window: Some(window),
            count: s.count() as u16,
            window_capacity: 64,
            generation: u32::from(s.tab) + 1,
        }
    }

    #[inline(never)]
    unsafe fn build(&self) -> Option<SceneView> {
        let services = app().resources;
        let f = self.frame.get();
        if !(*f).commands.recover(services) {
            return None;
        }
        let s = &mut (*f).rendering;
        self.model.with(|m| *s = m.state);
        let fields = self.fields();
        (*f).values = fields.sample();
        #[cfg(feature = "vector-fonts")]
        {
            (*f).publisher = *fields.publisher;
        }
        for i in 0..7 {
            (*f).labels[i] = label(
                s.language,
                3,
                i as u8,
                (*f).values.fields[i],
                (*f).numbers[i].as_mut_ptr(),
            );
        }
        app()
            .child_drawing?
            .sample_theme(services, &mut (*f).layout.theme, ThemeMode::List)
            .ok()?;
        self.storage(Operation::Layout, (&raw mut (*f).layout).cast());
        let family = (&*self.families.get()).get(s.family as usize)?.bytes();
        let size = &(&*self.sizes.get()).get(s.size as usize)?.label;
        let size = CStr::from_ptr(size.as_ptr().cast()).to_bytes();
        let caption = &mut (*f).caption;
        let mut n = 0;
        for part in [
            services.translate(ids::STR_PREVIEW).bytes()?,
            b" \"",
            family,
            b", ",
            size,
            b"\"",
        ] {
            let len = part.len().min(127 - n);
            caption[n..n + len].copy_from_slice(&part[..len]);
            n += len;
        }
        caption[n] = 0;
        let rows = self.rows();
        loop {
            let commands = (*f).commands.as_mut_slice();
            let buffer = Buffer {
                commands: commands.as_mut_ptr(),
                hits: ptr::null_mut(),
                command_capacity: commands.len() as u16,
                hit_capacity: 0,
            };
            let mut out = MaybeUninit::uninit();
            match crate::ui_text_settings::xp_ui_text_view(
                &(*f).rendering,
                &(*f).layout,
                &rows,
                &buffer,
                &raw mut (*f).next,
                out.as_mut_ptr(),
                self.scratch.get().cast(),
            ) {
                1 => return Some(out.assume_init()),
                2 if (*f).commands.grow(services) => (),
                _ => return None,
            }
        }
    }

    pub(super) fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        scene::forget_command_source((self.scratch.get().cast(), 1));
    }

    #[inline(never)]
    pub(in crate::app) unsafe fn render(&self) -> bool {
        // App publishes the target before entry takes the render lock.
        let popup = self.popup.get();
        if popup.is_null() {
            return false;
        }
        if (app().epub.popup_active)(popup) != 0 {
            text_settings::popup(app().resources, popup, self.scratch.get().cast());
            return true;
        }
        self.forget();
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let fonts = app().resources.font_owner.get().cast();
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let metrics = crate::ui_plan::files::xp_font_files_begin(fonts);
        let painted = self.build().is_some_and(|scene| self.present(&scene));
        if !painted {
            self.model.with(|m| {
                m.ready = false;
                if cfg!(feature = "band-only") {
                    m.gate.reject_until_input()
                } else {
                    m.gate.reject()
                }
            });
        }
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if metrics {
            crate::ui_plan::files::xp_font_files_cancel(fonts);
        }
        painted
    }

    unsafe fn present(&self, view: &SceneView) -> bool {
        let paint = Paint {
            context: ptr::from_ref(self).cast_mut().cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            #[cfg(feature = "band-only")]
            resource: None,
            #[cfg(not(feature = "band-only"))]
            resource: Some(draw),
        };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        {
            use text_settings::preview;
            #[repr(C)]
            struct Bands {
                ops: preview::Ops,
                storage: *mut c_void,
                receipt: *mut c_void,
                caption: *const u8,
                label: unsafe extern "C" fn(*mut c_void, u32) -> *const u8,
                publish: unsafe extern "C" fn(*mut c_void),
                font: i32,
                padding: i16,
                gap: i16,
            }
            const _: () = assert!(size_of::<Bands>() == 9 * 4);
            let f = &*self.frame.get();
            let args = Bands {
                ops: preview::Ops {
                    layout: preview::layout,
                    record: preview::record,
                },
                storage: self.native.get().cast(),
                receipt: self.scratch.get().cast(),
                caption: f.caption.as_ptr(),
                label: band_label,
                publish,
                font: app().epub.settings(app().resources.font_owner, true).font,
                padding: f.layout.preview_padding,
                gap: f.layout.theme.spacing,
            };
            if !scene::xp_native_simple_band_prepare(
                scene::SimpleScreen::TextSettings,
                ptr::from_ref(&args).cast(),
                size_of::<Bands>(),
                view,
                &paint,
                args.storage,
            )
            .is_null()
            {
                return true;
            }
        }
        #[cfg(not(feature = "band-only"))]
        if scene::paint(app().resources, view, &paint) != 0 {
            publish(paint.context);
            return true;
        }
        false
    }
}

unsafe extern "C" fn publish(raw: *mut c_void) {
    let owner = &*raw.cast::<Owner>();
    let f = &*owner.frame.get();
    let current = owner.model.with(|m| {
        m.ready = m.gate.publish(m.state.tab == f.rendering.tab) == Publication::Current;
        if m.ready {
            m.state.publish(
                &f.next,
                f.rendering.tabs[f.rendering.tab as usize].pending_scroll,
            );
            m.hits = (*owner.scratch.get()).assume_init_read();
        }
        m.ready
    });
    if !current {
        app::request_update();
    }
    (app().resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
}
unsafe extern "C" fn valid(raw: *mut c_void, h: u32, g: u32) -> u8 {
    let owner = &*raw.cast::<Owner>();
    u8::from(
        g == u32::from((*owner.frame.get()).rendering.tab) + 1
            && (matches!(h, HEADER | FOOTER | PREVIEW) || owner.text(h).is_some()),
    )
}
unsafe extern "C" fn band_label(raw: *mut c_void, h: u32) -> *const u8 {
    (*raw.cast::<Owner>())
        .text(h)
        .map_or(ptr::null(), |t| t.data)
}
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw(
    raw: *mut c_void,
    _: *const xp_core::glyph::GlyphTarget,
    command: *const xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
) {
    #[repr(C)]
    struct Buffered {
        command: *const xp_ui::scene::Command,
        clip: xp_ui::scene::Rect,
        label: *const u8,
        padding: i16,
        gap: i16,
    }
    if (*command).resource == HEADER {
        let title = app().resources.translate(ids::STR_TEXT_SETTINGS);
        return app::header::reader((*command).rect, title, true);
    }
    let owner = &*raw.cast::<Owner>();
    let f = &*owner.frame.get();
    let label = if (*command).resource == PREVIEW {
        f.caption.as_ptr()
    } else {
        band_label(raw, (*command).resource)
    };
    let mut args = Buffered {
        command,
        clip,
        label,
        padding: f.layout.preview_padding,
        gap: f.layout.theme.spacing,
    };
    owner.storage(Operation::Paint, ptr::from_mut(&mut args).cast());
}
