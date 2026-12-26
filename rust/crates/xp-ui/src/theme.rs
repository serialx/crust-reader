//! A view of the installed native theme under the render lock. Installation can
//! fail, so consumers must sample the installed kind, never infer it from settings.
//! Individual accessors let the linker omit facts without Rust consumers.
#![forbid(unsafe_code)]

#[derive(Clone, Copy)]
pub struct Theme(u8);

// Columns follow homeThemeKind: Classic, Lyra, Three Covers, RoundedRaff.
macro_rules! facts {
    ($($name:ident : $ty:ty = [$classic:expr, $lyra:expr, $three:expr, $raff:expr];)*) => {
        $(pub const fn $name(self) -> $ty {
            match self.0 {
                1 => $lyra,
                2 => $three,
                3 => $raff,
                _ => $classic,
            }
        })*
    };
}

impl Theme {
    pub const fn installed(kind: u8) -> Self {
        Self(kind)
    }

    pub const fn is_lyra(self) -> bool {
        matches!(self.0, 1 | 2)
    }

    pub const fn button_hints_height(self, hidden: bool) -> i16 {
        if hidden {
            0
        } else {
            40
        }
    }

    facts! {
        battery_width: i16 = [15, 16, 16, 15];
        battery_height: i16 = [12, 12, 12, 12];
        top_padding: i16 = [5, 10, 10, 13];
        battery_bar_height: i16 = [20, 20, 20, 24];
        header_height: i16 = [84, 84, 84, 84];
        vertical_spacing: i16 = [10, 16, 16, 10];
        preview_padding: i16 = [12, 12, 12, 12];
        preview_height_percent: i16 = [30, 30, 30, 30];
        content_side_padding: i16 = [20, 20, 20, 20];
        list_row_height: i16 = [30, 40, 40, 42];
        list_with_subtitle_row_height: i16 = [50, 60, 60, 69];
        list_row_gap: i16 = [0, 0, 0, 6];
        list_row_radius: i16 = [0, 6, 6, 20];
        list_inset: i16 = [0, 20, 20, 20];
        list_side_padding: i16 = [20, 8, 8, 20];
        list_selection_style: i16 = [0, 1, 1, 0];
        list_scroll_width: i16 = [4, 4, 4, 4];
        list_scroll_side: i16 = [0, 0, 0, 0];
        list_title_bold: bool = [false, false, false, true];
        header_side_padding: i16 = [18, 18, 18, 18];
        header_underline_size: i16 = [0, 3, 3, 0];
        header_title_align: i16 = [1, 0, 0, 0];
        header_battery_side: i16 = [0, 0, 0, 0];
        header_shows_clock: bool = [true, true, true, true];
        header_clock_centered: bool = [false, false, false, true];
        menu_row_height: i16 = [45, 64, 64, 42];
        menu_spacing: i16 = [8, 8, 8, 6];
        tab_spacing: i16 = [10, 8, 8, 10];
        tab_bar_height: i16 = [50, 48, 48, 50];
        cover_grid_tab_bar_height: i16 = [72, 72, 72, 72];
        tab_pill_full_slot: bool = [false, false, false, true];
        scroll_bar_width: i16 = [4, 4, 4, 4];
        scroll_bar_right_offset: i16 = [5, 5, 5, 5];
        home_top_padding: i16 = [40, 56, 56, 80];
        home_cover_height: i16 = [400, 226, 226, 300];
        home_cover_tile_height: i16 = [400, 242, 300, 325];
        home_recent_books_count: i16 = [1, 1, 3, 1];
        home_continue_reading_in_menu: bool = [false, false, false, true];
        home_menu_top_offset: i16 = [10, 16, 16, 20];
        side_button_hints_width: i16 = [30, 30, 30, 30];
        progress_bar_height: i16 = [16, 16, 16, 16];
        progress_bar_margin_top: i16 = [1, 1, 1, 1];
        status_bar_horizontal_margin: i16 = [5, 5, 5, 5];
        status_bar_vertical_margin: i16 = [19, 19, 19, 19];
        keyboard_key_height: i16 = [56, 56, 56, 56];
        keyboard_key_spacing: i16 = [0, 0, 0, 10];
        keyboard_centered_text: bool = [false, false, false, false];
        keyboard_vertical_offset: i16 = [-13, -7, -7, 0];
        keyboard_text_field_width_percent: i16 = [85, 85, 85, 85];
        keyboard_width_percent: i16 = [94, 94, 94, 94];
        popup_top_offset_ratio: f32 = [0.075, 0.165, 0.165, 0.12];
        popup_margin_x: i16 = [15, 16, 16, 20];
        popup_margin_y: i16 = [15, 12, 12, 14];
        popup_frame_thickness: i16 = [2, 2, 2, 2];
        popup_corner_radius: i16 = [0, 6, 6, 18];
        popup_text_bold: bool = [true, false, false, true];
        popup_text_inverted: bool = [true, false, false, false];
        popup_text_baseline_offset_y: i16 = [-2, -2, -2, -2];
        popup_progress_bar_height: i16 = [4, 4, 4, 4];
        popup_progress_draw_outline: bool = [false, false, false, true];
        popup_progress_clamp_percent: bool = [false, false, false, true];
        popup_progress_fill_inverted: bool = [true, false, false, false];
        popup_progress_outline_inverted: bool = [true, false, false, false];
        option_popup_item_spacing: i16 = [6, 8, 8, 6];
        option_popup_inner_padding: i16 = [16, 20, 20, 24];
        option_popup_selection_v_padding: i16 = [4, 12, 12, 10];
        option_popup_dialog_side_margin: i16 = [20, 20, 20, 20];
        text_field_horizontal_padding: i16 = [6, 6, 6, 8];
        text_field_normal_thickness: i16 = [1, 1, 1, 2];
        text_field_cursor_thickness: i16 = [3, 3, 3, 3];
        text_field_line_end_offset: i16 = [0, 0, 0, -1];
        control_radius: i16 = [0, 6, 6, 18];
        sheet_radius: i16 = [0, 6, 6, 18];
        capsule_radius: i16 = [0, 6, 6, 255];
    }
}

/// The cover grid changes Home on PSRAM boards. Its chrome always uses Lyra.
/// Unknown stored values keep the current installation.
pub const fn installation(stored: u8, psram: bool) -> Option<(Theme, bool)> {
    match stored {
        0..=3 => Some((Theme(stored), false)),
        4 => Some((Theme(1), psram)),
        _ => None,
    }
}

impl Theme {
    pub const fn kind(self) -> u8 {
        self.0
    }

    /// Signed changes to the content rectangle for the front guide. The
    /// header uses the same changes relative to the physical screen.
    pub const fn guide(self, orientation: u8) -> [i16; 4] {
        let h = self.button_hints_height(false);
        match orientation {
            0 => [0, 0, 0, -h],
            1 => [h, 0, -h, 0],
            2 => [0, h, 0, -h],
            3 => [0, 0, -h, 0],
            _ => [0; 4],
        }
    }
}

impl Theme {
    /// The fixed part of the reader's reservation. The progress thickness
    /// itself is a live setting and the A4 may paint it inside the inset.
    pub const fn status_margin(self, text: bool, progress: bool) -> i16 {
        let lane = if text {
            self.status_bar_vertical_margin()
        } else {
            0
        };
        if progress {
            lane + self.progress_bar_margin_top()
        } else {
            lane
        }
    }
}
