#![forbid(unsafe_code)]
use super::preview;
#[test]
fn preview_geometry_and_line_positions() {
    use preview::*;
    let key = Key {
        font_id: 3,
        margin: 5,
        paragraph_gap: 1,
        ..Key::default()
    };
    let g = geometry(
        crate::scene::Rect {
            x: 10,
            y: 60,
            w: 500,
            h: 180,
        },
        8,
        6,
        14,
        20,
        24,
        key,
    )
    .unwrap();
    assert_eq!(
        g.text,
        crate::scene::Rect {
            x: 23,
            y: 68,
            w: 474,
            h: 144
        }
    );
    assert_eq!(g.caption.y, 218);
    assert_eq!(g.gap, 12);
    assert_eq!(line(0, 3, 144, 20, 24, 12), Some(([0, 108], 3)));
    assert_eq!(line(1, 2, 144, 20, 24, 12), Some(([24, 132], 1)));
    assert_eq!(line(i32::MAX, 2, 144, 20, 24, 12), None);
}
