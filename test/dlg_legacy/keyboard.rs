#![forbid(unsafe_code)]
use xp_ui::keyboard_view::Layout;
fn main() {
    let fault = std::env::args().len() > 1;
    for i in 0..64 {
        let mut l = Layout {
            screen: Default::default(),
            content: Default::default(),
            font: 0,
            small_font: 0,
            top_padding: 0,
            header_height: 0,
            spacing: 0,
            vertical_offset: 0,
            key_spacing: 0,
            key_height: 0,
            hints_height: 0,
            side_width: 0,
            text_percent: 0,
            field_normal: i,
            field_cursor: i + 1,
            field_end: -i,
            centered: 0,
            touch: 0,
            x3: 0,
            language: 0,
            strings: [0; 18],
        };
        l.configure((i % 2 == 1) ^ fault);
        print!("{} {} {}", l.field_normal, l.field_cursor, l.field_end);
        for id in l.strings {
            print!(" {id}");
        }
        println!();
    }
}
