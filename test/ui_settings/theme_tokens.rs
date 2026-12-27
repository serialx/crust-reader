// SAFETY(unsafe_code): Only the included production module declares the native function.
#[path = "../../rust/crates/xp-ffi/src/app/theme_tokens.rs"]
mod theme_tokens;

use theme_tokens::{refresh, Tokens};

fn main() {
    let expected = Tokens {
        space_xs: 3,
        space_sm: 5,
        space_md: 8,
        space_lg: 13,
        min_touch_size: 22,
        row_height: 59,
        gap: 4,
        inset: 15,
        padding: 18,
        radius: 9,
        selection: 1,
        bold: false,
        control_radius: 17,
    };
    for body in [21, 37] {
        let recorded = [(); 14].map(|_| refresh(body));
        for (change, actual) in recorded.iter().enumerate() {
            let mut next = expected;
            match change {
                0 => (),
                1 => next.space_xs += 300,
                2 => next.space_sm += 300,
                3 => next.space_md += 300,
                4 => next.space_lg += 300,
                5 => next.min_touch_size += 300,
                6 => next.row_height += 300,
                7 => next.gap += 300,
                8 => next.inset += 300,
                9 => next.padding += 300,
                10 => next.radius = 201,
                11 => next.selection = 2,
                12 => next.bold = true,
                13 => next.control_radius = 211,
                _ => unreachable!(),
            }
            assert_eq!(*actual, next, "body {body} publication {change}");
        }
    }
}
