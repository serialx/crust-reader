#![forbid(unsafe_code)]

//! Compare every named accessor against the C++ capture, including grid's
//! Lyra chrome with and without PSRAM and the late hidden-hints adjustment.
use xp_ui::theme::Theme;

const FACTS: &str = include_str!("../../../../test/ui_settings/theme-facts.golden");

fn check(facts: &str) {
    for col in 1..=7 {
        let mut lines = facts.lines();
        let mut field = |name: &str| {
            let mut row = lines.next().unwrap().split_ascii_whitespace();
            assert_eq!(row.next(), Some(name));
            row.nth(col - 1).unwrap()
        };
        let stored: u8 = field("stored").parse().unwrap();
        let psram = field("psram") == "1";
        let hidden = field("hidden") == "1";
        assert_eq!(field("grid") == "1", stored == 4 && psram);
        let kind: u8 = field("kind").parse().unwrap();
        assert_eq!(kind, if stored == 4 { 1 } else { stored });
        let t = Theme::installed(kind);
        assert_eq!(field("icons") == "1", t.is_lyra());
        assert_eq!(field("fill") == "1", t.is_lyra());
        macro_rules! metric {
            ($name:literal, $value:expr) => {
                assert_eq!(
                    field($name).parse::<i16>().unwrap(),
                    $value as i16,
                    "{} column {}",
                    $name,
                    col
                )
            };
        }
        metric!("batteryWidth", t.battery_width());
        metric!("batteryHeight", t.battery_height());
        metric!("topPadding", t.top_padding());
        metric!("batteryBarHeight", t.battery_bar_height());
        metric!("headerHeight", t.header_height());
        metric!("verticalSpacing", t.vertical_spacing());
        metric!("previewPadding", t.preview_padding());
        metric!("previewHeightPercent", t.preview_height_percent());
        metric!("contentSidePadding", t.content_side_padding());
        metric!("listRowHeight", t.list_row_height());
        metric!(
            "listWithSubtitleRowHeight",
            t.list_with_subtitle_row_height()
        );
        metric!("listRowGap", t.list_row_gap());
        metric!("listRowRadius", t.list_row_radius());
        metric!("listInset", t.list_inset());
        metric!("listSidePadding", t.list_side_padding());
        metric!("listSelectionStyle", t.list_selection_style());
        metric!("listScrollWidth", t.list_scroll_width());
        metric!("listScrollSide", t.list_scroll_side());
        metric!("listTitleBold", t.list_title_bold());
        metric!("headerSidePadding", t.header_side_padding());
        metric!("headerUnderlineSize", t.header_underline_size());
        metric!("headerTitleAlign", t.header_title_align());
        metric!("headerBatterySide", t.header_battery_side());
        metric!("headerShowsClock", t.header_shows_clock());
        metric!("headerClockCentered", t.header_clock_centered());
        metric!("menuRowHeight", t.menu_row_height());
        metric!("menuSpacing", t.menu_spacing());
        metric!("tabSpacing", t.tab_spacing());
        metric!("tabBarHeight", t.tab_bar_height());
        metric!("coverGridTabBarHeight", t.cover_grid_tab_bar_height());
        metric!("tabPillFullSlot", t.tab_pill_full_slot());
        metric!("scrollBarWidth", t.scroll_bar_width());
        metric!("scrollBarRightOffset", t.scroll_bar_right_offset());
        metric!("homeTopPadding", t.home_top_padding());
        metric!("homeCoverHeight", t.home_cover_height());
        metric!("homeCoverTileHeight", t.home_cover_tile_height());
        metric!("homeRecentBooksCount", t.home_recent_books_count());
        metric!(
            "homeContinueReadingInMenu",
            t.home_continue_reading_in_menu()
        );
        metric!("homeMenuTopOffset", t.home_menu_top_offset());
        metric!("buttonHintsHeight", t.button_hints_height(hidden));
        metric!("sideButtonHintsWidth", t.side_button_hints_width());
        metric!("progressBarHeight", t.progress_bar_height());
        metric!("progressBarMarginTop", t.progress_bar_margin_top());
        metric!(
            "statusBarHorizontalMargin",
            t.status_bar_horizontal_margin()
        );
        metric!("statusBarVerticalMargin", t.status_bar_vertical_margin());
        metric!("keyboardKeyHeight", t.keyboard_key_height());
        metric!("keyboardKeySpacing", t.keyboard_key_spacing());
        metric!("keyboardCenteredText", t.keyboard_centered_text());
        metric!("keyboardVerticalOffset", t.keyboard_vertical_offset());
        metric!(
            "keyboardTextFieldWidthPercent",
            t.keyboard_text_field_width_percent()
        );
        metric!("keyboardWidthPercent", t.keyboard_width_percent());
        // The oracle writes C %a. All current ratios are 1.xxxxxx * 2^e.
        let (mantissa, exponent) = field("popupTopOffsetRatio")
            .strip_prefix("0x1.")
            .unwrap()
            .split_once('p')
            .unwrap();
        let ratio = (1.0
            + u32::from_str_radix(mantissa, 16).unwrap() as f32
                / 16f32.powi(mantissa.len() as i32))
            * 2f32.powi(exponent.parse().unwrap());
        assert_eq!(ratio.to_bits(), t.popup_top_offset_ratio().to_bits());
        metric!("popupMarginX", t.popup_margin_x());
        metric!("popupMarginY", t.popup_margin_y());
        metric!("popupFrameThickness", t.popup_frame_thickness());
        metric!("popupCornerRadius", t.popup_corner_radius());
        metric!("popupTextBold", t.popup_text_bold());
        metric!("popupTextInverted", t.popup_text_inverted());
        metric!("popupTextBaselineOffsetY", t.popup_text_baseline_offset_y());
        metric!("popupProgressBarHeight", t.popup_progress_bar_height());
        metric!("popupProgressDrawOutline", t.popup_progress_draw_outline());
        metric!(
            "popupProgressClampPercent",
            t.popup_progress_clamp_percent()
        );
        metric!(
            "popupProgressFillInverted",
            t.popup_progress_fill_inverted()
        );
        metric!(
            "popupProgressOutlineInverted",
            t.popup_progress_outline_inverted()
        );
        metric!("optionPopupItemSpacing", t.option_popup_item_spacing());
        metric!("optionPopupInnerPadding", t.option_popup_inner_padding());
        metric!(
            "optionPopupSelectionVPadding",
            t.option_popup_selection_v_padding()
        );
        metric!(
            "optionPopupDialogSideMargin",
            t.option_popup_dialog_side_margin()
        );
        metric!(
            "textFieldHorizontalPadding",
            t.text_field_horizontal_padding()
        );
        metric!("textFieldNormalThickness", t.text_field_normal_thickness());
        metric!("textFieldCursorThickness", t.text_field_cursor_thickness());
        metric!("textFieldLineEndOffset", t.text_field_line_end_offset());
        metric!("controlRadius", t.control_radius());
        metric!("sheetRadius", t.sheet_radius());
        metric!("capsuleRadius", t.capsule_radius());
        assert_eq!(lines.next(), None);
    }
}

#[test]
fn native_facts() {
    check(FACTS);
}

#[test]
#[should_panic(expected = "topPadding column 1")]
fn detects_a_changed_metric() {
    check(&FACTS.replace("topPadding 5 ", "topPadding 6 "));
}
