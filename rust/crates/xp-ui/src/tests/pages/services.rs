use super::*;
use crate::{
    catalog,
    dictionary::{definition, popup, selection, view as dictionary},
    keyboard, keyboard_view, koreader,
    network::{calibre, calibre_view, modes, usb, usb_view, web, web_view, wifi, wifi_view},
    reader::percent,
    scene::TruncatingArena,
    updates, xtc,
};
use core::{
    ffi::{c_char, c_void},
    ptr,
};

impl utility::Texts for Rows {
    fn present(&self, _: u32) -> Result<bool, Error> {
        Ok(true)
    }
    fn height(&self, _: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, Error> {
        Ok(20)
    }
}
impl xtc::Texts for Rows {
    fn text(&self, _: u32) -> &[u8] {
        b"Label"
    }
}

impl Pages {
    fn utility_layout(&self) -> utility::Layout {
        let t = self.theme;
        let m = self.metrics;
        utility::Facts {
            width: t.screen.w,
            height: t.screen.h,
            metrics: utility::Layout {
                touch: t.touch,
                top_padding: t.top_padding,
                header_height: t.header_height,
                spacing: t.spacing,
                hints_height: self.layout.hints_height,
                home_top_padding: m.home_top_padding(),
                battery_height: m.battery_height(),
                popup_padding: m.option_popup_inner_padding(),
                popup_gap: m.option_popup_item_spacing(),
                popup_side_margin: m.option_popup_dialog_side_margin(),
                selection_padding: m.option_popup_selection_v_padding(),
                popup_radius: m.popup_corner_radius() as u8,
                popup_border: m.popup_frame_thickness() as u8,
                row_radius: t.row_radius,
                selection: t.selection,
                control_radius: t.control_radius,
                capsule_radius: m.capsule_radius() as u8,
                sheet_radius: t.sheet_radius,
                body_bold: t.title_bold,
                light_present: 1,
                has_warmth: 1,
                ..Default::default()
            },
            ..Default::default()
        }
        .compose(20)
    }

    pub(super) fn dialogs(&self) {
        let l = self.utility_layout();
        // Message::enter borrows its own terminated text without an Arena.
        let text = c"Message".to_bytes_with_nul();
        for style in 0..=3 {
            let commands = crate::model::message_commands(
                l.screen,
                l.small_font,
                style,
                text.len() - 1,
                60,
                20,
            )
            .unwrap();
            crate::scene::Scene {
                commands: &commands,
                text,
                interactions: &[],
                generation: 0,
                refresh: Refresh::Fast,
            }
            .validate(|_, _| false)
            .unwrap();
        }
        for kind in 0..=utility::Screen::Qr as u8 {
            let state = utility::State {
                kind,
                maximum: 100,
                value: 50,
                small_step: 1,
                large_step: 10,
                ..Default::default()
            };
            let view = if kind == utility::Screen::Frontlight as u8 {
                utility::frontlight_view
            } else {
                utility::view
            };
            self.check(|a| view(a, &state, &l, &mut Rows, &Rows, Default::default()));
            if kind == utility::Screen::Interval as u8 {
                for pad in [None, Some(percent::Keypad::default())] {
                    let mut commands = [Command::default(); 128];
                    let mut hits = percent::Controls::default();
                    let mut a = TruncatingArena::with_hit_sink(&mut commands, &mut hits).unwrap();
                    utility::interval_view(&mut a, &state, &l, &mut Rows, &Rows, pad).unwrap();
                    a.finish(Refresh::Fast, 1).unwrap();
                }
            }
        }
        let m = self.metrics;
        let screen = l.screen;
        let touch = l.touch;
        let definition = definition::Layout {
            screen,
            touch_controls: touch,
            top_padding: l.top_padding,
            header_height: l.header_height,
            spacing: l.spacing,
            side_padding: self.layout.side_padding,
            hints_height: l.hints_height,
            ..Default::default()
        };
        self.check(|a| definition::view(&definition, a));
        let popup = popup::Layout {
            screen,
            margin_x: m.popup_margin_x(),
            margin_y: m.popup_margin_y(),
            frame: m.popup_frame_thickness(),
            radius: m.popup_corner_radius(),
            text_y: m.popup_text_baseline_offset_y(),
            top_ratio: m.popup_top_offset_ratio(),
            bold: m.popup_text_bold().into(),
            inverted: m.popup_text_inverted().into(),
            ..Default::default()
        };
        self.check(|a| popup::view(&popup, b"Message", &mut Rows, a));
        let words = [selection::Word {
            x: 40,
            y: 60,
            width: 60,
            height: 20,
            row: 0,
            pageOffset: 0,
            characterSpacing: 0,
            pageWordIndex: 0,
            reserved: 0,
            fontId: 0,
            startOffset: 0,
            endOffset: 4,
            text: c"Word".as_ptr(),
            style: 0,
            paragraphStart: 1,
            isRtl: 0,
            discretionaryHyphen: 0,
        }];
        let layout = selection::Layout {
            screen,
            safe: screen,
            touch,
            radius: l.control_radius,
            spacing: l.spacing,
            line_height: 20,
            label_width: 60,
            label_height: 20,
            ..Default::default()
        };
        for mode in 0..=2 {
            let s = selection::State::init(&words, mode, screen.w.into(), 0, 0);
            self.check(|a| dictionary::selection(&s, &words, &layout, &Default::default(), a));
        }
        for footer_style in 0..=2 {
            let book = xtc::Book {
                count: 2,
                present: true,
                generation: 1,
            };
            let layout = xtc::Layout {
                screen,
                safe: screen,
                list: self.layout.list,
                top_padding: l.top_padding,
                header_height: l.header_height,
                spacing: l.spacing,
                footer_style,
                touch,
                ..Default::default()
            };
            self.check(|a| xtc::view(a, ListState::new(0), layout, book, &mut Rows, &Rows));
        }
        self.keyboard();
    }

    fn keyboard(&self) {
        extern "C" fn row(_: *mut c_void, _: u8, _: u8, _: u8, _: u8, r: u8) -> keyboard::Row {
            keyboard::Row {
                count: if r < 3 { 3 } else { 0 },
                ..Default::default()
            }
        }
        extern "C" fn key(
            _: *mut c_void,
            _: u8,
            _: u8,
            _: u8,
            _: u8,
            _: u8,
            _: u8,
        ) -> keyboard::WireKey {
            keyboard::WireKey {
                label: c"A".as_ptr(),
                output: c"a".as_ptr(),
                alternate: c"".as_ptr(),
                value: 1000,
                kind: 0,
                units: 2,
            }
        }
        extern "C" fn measure(_: *mut c_void, _: i32, _: *const u8, n: u32, _: u8) -> i32 {
            n as i32 * 8
        }
        let t = self.theme;
        let m = self.metrics;
        let mut l = keyboard_view::Layout {
            screen: t.screen,
            content: t.safe,
            font: 0,
            small_font: 0,
            top_padding: t.top_padding,
            header_height: t.header_height,
            spacing: t.spacing,
            vertical_offset: m.keyboard_vertical_offset(),
            key_spacing: m.keyboard_key_spacing(),
            key_height: m.keyboard_key_height(),
            hints_height: self.layout.hints_height,
            side_width: m.side_button_hints_width(),
            text_percent: m.keyboard_text_field_width_percent(),
            field_normal: m.text_field_normal_thickness(),
            field_cursor: m.text_field_cursor_thickness(),
            field_end: m.text_field_line_end_offset(),
            centered: m.keyboard_centered_text().into(),
            touch: t.touch,
            x3: (t.screen.w == 528).into(),
            language: 0,
            strings: [0; 18],
        };
        l.configure(m.kind() == 3);
        let metrics = keyboard_view::Metrics {
            context: ptr::null_mut(),
            measure: Some(measure),
            line_height: Some(line),
        };
        let layouts = keyboard::Layouts {
            context: ptr::null_mut(),
            row: Some(row),
            key: Some(key),
        };
        let s = keyboard::init(1, 48, 0, 1, 0);
        self.check(|a| {
            keyboard_view::view(
                a,
                &s,
                (b"a", b"a"),
                &l,
                &metrics,
                &layouts,
                &mut [Default::default(); 64],
            )
        });
    }

    pub(super) fn services(&self) {
        let t = self.theme;
        let screen = t.screen;
        let l = self.layout;
        let m = self.metrics;
        self.check(|a| modes::view(a, ListState::new(0), l, &mut Rows, 3));
        let mut wifi = wifi_view::Layout {
            base: l,
            theme: m.kind(),
            ..Default::default()
        };
        wifi.apply_theme();
        for phase in 0..=wifi::Phase::Forget as u8 {
            let s = wifi::State {
                phase,
                count: 2,
                real_count: 1,
                ..Default::default()
            };
            self.check(|a| wifi_view::view(a, &s, &wifi, &mut Rows));
        }
        let usb = usb_view::Layout {
            screen,
            safe: screen,
            top_padding: t.top_padding,
            header_height: t.header_height,
            hints_height: l.hints_height,
            side_padding: l.side_padding,
            space_md: t.space_md,
            ..Default::default()
        };
        let texts = usb_view::TextServices {
            context: ptr::null_mut(),
            height: Some(height),
        };
        for phase in 0..=usb::Phase::IoError as u8 {
            self.check(|a| {
                usb_view::view(
                    a,
                    &usb::State {
                        phase,
                        ..Default::default()
                    },
                    &usb,
                    &texts,
                )
            });
        }
        let web = web_view::Layout {
            screen,
            top_padding: t.top_padding,
            header_height: t.header_height,
            tab_height: t.tab_height,
            spacing: t.spacing,
            side_padding: l.side_padding,
            line_height: 20,
            ..Default::default()
        };
        for phase in [web::Phase::ApStarting, web::Phase::Running] {
            self.check(|a| {
                web_view::view(
                    a,
                    &web::State {
                        phase: phase as u8,
                        ..Default::default()
                    },
                    &web,
                )
            });
        }
        let calibre = calibre_view::Layout {
            screen,
            top_padding: t.top_padding,
            header_height: t.header_height,
            tab_height: t.tab_height,
            spacing: t.spacing,
            side_padding: l.side_padding,
            progress_height: m.progress_bar_height(),
            line10: 20,
            text_height12: 20,
            ..Default::default()
        };
        for phase in 0..=calibre::Phase::Error as u8 {
            self.check(|a| {
                calibre_view::view(
                    a,
                    &calibre::State {
                        phase,
                        ..Default::default()
                    },
                    &calibre,
                    0,
                )
            });
        }
        let sync = koreader::Layout {
            list: l.list,
            safe: screen,
            header: Rect {
                y: t.top_padding,
                h: t.header_height,
                ..screen
            },
            header_bottom: t.top_padding + t.header_height,
            hints_height: l.hints_height,
            spacing: t.spacing,
            space_xs: 2,
            space_sm: t.space_sm,
            space_md: t.space_md,
            space_lg: t.space_lg,
            body_height: 20,
            small_height: 20,
            fixed_height: 20,
            touch: t.touch,
            has_device: 1,
            ..Default::default()
        };
        for kind in 0..=2 {
            for phase in 0..=koreader::Phase::Authenticated as u8 {
                self.check(|a| {
                    koreader::compose(
                        a,
                        koreader::State {
                            kind,
                            phase,
                            ..Default::default()
                        },
                        sync,
                    )
                });
            }
        }
        self.catalog_and_updates();
    }

    fn catalog_and_updates(&self) {
        let l = self.layout;
        let u = self.utility_layout();
        let m = self.metrics;
        let layout = catalog::view::Layout {
            list: l.list,
            safe: l.safe,
            top_padding: l.top_padding,
            header_height: l.header_height,
            hints_height: l.hints_height,
            spacing: l.spacing,
            tab_height: l.tab_height,
            side_padding: l.side_padding,
            space_md: u.space_md,
            button_height: 44,
            touch: l.touch,
            search: 1,
            control_radius: u.control_radius,
            popup_padding: u.popup_padding,
            popup_gap: u.popup_gap,
            popup_side_margin: u.popup_side_margin,
            selection_padding: u.selection_padding,
            popup_radius: u.popup_radius,
            popup_border: u.popup_border,
            ..Default::default()
        };
        let resources = catalog::ffi::Services {
            context: ptr::null_mut(),
            row: None,
            text: Some(text),
            width: Some(width),
            height: Some(row_height),
            line: Some(line),
            count: 0,
            reserved: 0,
        };
        for kind in 0..=catalog::state::HUB {
            for mode in 0..=catalog::state::AUTH {
                self.check(|a| {
                    catalog::view::view(
                        a,
                        catalog::state::State {
                            kind,
                            mode,
                            ..Default::default()
                        },
                        layout,
                        resources,
                    )
                });
            }
        }
        let update = updates::Layout {
            list: l,
            progress_height: m.progress_bar_height(),
            popup_padding: u.popup_padding,
            popup_gap: u.popup_gap,
            popup_side_margin: u.popup_side_margin,
            selection_padding: u.selection_padding,
            popup_radius: u.popup_radius,
            popup_border: u.popup_border,
            ..Default::default()
        };
        for kind in 0..=updates::state::CACHE {
            let mut s = updates::state::State::new(kind, 0);
            while s.valid() {
                s.popup_active = s.popup().into();
                self.check(|a| {
                    updates::view::view(
                        a,
                        &s,
                        &update,
                        updates::view::Sources {
                            labels: &Rows,
                            rows: &mut Rows,
                            count: 0,
                        },
                        &mut Default::default(),
                    )
                });
                s.phase += 1;
            }
        }
    }
}

extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
    20
}
extern "C" fn height(_: *mut c_void, _: u32, _: i32, _: i16, _: u8, _: u8) -> i16 {
    20
}
extern "C" fn row_height(_: *mut c_void, _: *const c_char, _: i32, _: u8, _: u8, _: i16) -> i32 {
    20
}
extern "C" fn width(_: *mut c_void, _: *const c_char, _: i32, _: u8) -> i32 {
    60
}
extern "C" fn text(_: *mut c_void, _: u32) -> *const c_char {
    c"Label".as_ptr()
}

impl updates::view::Labels for Rows {
    fn present(&self, _: u32) -> Result<bool, Error> {
        Ok(true)
    }
    fn width(&self, _: u32, _: i32, _: u8) -> Result<i32, Error> {
        Ok(60)
    }
    fn height(&self, _: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, Error> {
        Ok(20)
    }
}
