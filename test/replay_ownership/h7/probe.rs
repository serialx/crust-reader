mod options;
use options::*;

struct Trace(Rect);

impl Target for Trace {
    fn hints(&mut self) {
        println!("hints");
    }

    fn draw(&mut self, Rect(x, y, w, h): Rect, op: Op) {
        let Rect(left, top, width, height) = self.0;
        let right = (x + w).min(left + width);
        let bottom = (y + h).min(top + height);
        let x = x.max(left);
        let y = y.max(top);
        if right <= x || bottom <= y {
            return;
        }
        let (kind, color, radius, width, label) = match op {
            Op::Fill(Ink::Gray, r) => ("dither", 2, r, 0, ""),
            Op::Fill(Ink::Black, r) => ("fill", 4, r, 0, ""),
            Op::Fill(Ink::White, r) => ("fill", 1, r, 0, ""),
            Op::Stroke(r, b) => ("stroke", 4, r, b, ""),
            Op::Text(s, ink, bold, n) => (
                if bold { "bold" } else { "text" },
                if matches!(ink, Ink::White) { 1 } else { 4 },
                0,
                n.into(),
                s,
            ),
        };
        println!(
            "{x} {y} {} {} {kind} {color} {radius} {width} {label}",
            right - x,
            bottom - y
        );
        if !label.is_ascii() {
            for glyph in label.chars() {
                let face = if glyph.is_ascii() {
                    "primary"
                } else {
                    "builtin"
                };
                println!("{face} {glyph}");
            }
        }
    }

    fn lines(
        &mut self,
        Rect(x, y, w, h): Rect,
        text: &str,
        bold: bool,
        limit: u8,
        paint: bool,
    ) -> i32 {
        // Fixture headers fit on one line. Message layout stays with the target.
        let width = 6 * text.len() as i32;
        assert!(limit > 0 && width <= w);
        if paint {
            self.draw(
                Rect(x + (w - width) / 2, y, width, h),
                Op::Text(text, Ink::Black, bold, 1),
            );
        }
        h
    }
}

fn capture(m: &Metrics, trace: &mut Trace) -> Saved {
    let mut labels: Vec<_> = (0..22).map(|i| format!("row{i}")).collect();
    labels[3] = "a★b".into();
    let mut widget = Live {
        header: [Some("Options"), Some("Book"), Some("Choose")],
        labels: &labels,
        first: 2,
        current: 6,
        follow: true,
        scroll: 0,
    };
    assert!(Dialog::Live(&mut widget).record(3, true, m, trace));
    assert_eq!(widget.first, 2);
    assert!(widget.follow);
    for denied in [1, 2] {
        let mut calls = 0;
        let result = Saved::capture(&widget, |size| {
            calls += 1;
            // Three headers plus rows 2..=17, with one terminator per string.
            assert_eq!(
                size,
                if calls == 1 {
                    19 * size_of::<usize>()
                } else {
                    8 + 5 + 7 + 8 * 5 + 8 * 6 + 1
                }
            );
            calls != denied
        });
        assert!(result.is_none(), "denied allocation {denied}");
        assert_eq!(calls, denied);
    }
    let saved = Saved::capture(&widget, |_| true).unwrap();
    let mut changed = labels.clone();
    changed[3] = "edited".into();
    widget.labels = &changed;
    assert!(Dialog::Live(&mut widget).record(6, true, m, trace));
    assert!(!widget.follow);
    saved
}

fn main() {
    let a = 0;
    let b = 0;
    let slots = [
        option_slot(0, None, &a),
        option_slot(1, Some(&a), &a),
        option_slot(1, Some(&a), &b),
        option_slot(2, Some(&a), &a),
        option_slot(2, Some(&a), &b),
        option_slot(2, None, &a),
    ];
    assert_eq!(slots, [Some(0), Some(0), Some(1), Some(1), None, None]);
    for slot in slots {
        println!("slot {}", slot.map_or(-1, |i| i as i32));
    }
    for pill in [0, 8] {
        for height in [200, 800] {
            let m = Metrics {
                safe: Rect(8, 6, 300, height),
                margin: 8,
                pad: 12,
                gap: 5,
                line: 16,
                selection_pad: 6,
                radius: 10,
                border: 2,
                pill,
            };
            let mut trace = Trace(Rect(0, 0, 320, 800));
            let saved = capture(&m, &mut trace);
            assert!(Dialog::Saved(&saved).record(3, true, &m, &mut trace));
            trace.0 = Rect(60, 40, 174, 110);
            assert!(Dialog::Saved(&saved).record(3, false, &m, &mut trace));
            trace.0 = Rect(0, 0, 320, 800);
            let mut single = Live {
                header: [None, None, Some("Choose")],
                labels: &["OK".into()],
                first: 0,
                current: 0,
                follow: true,
                scroll: 0,
            };
            assert!(Dialog::Live(&mut single).record(0, false, &m, &mut trace));
            let saved = Saved::capture(&single, |_| true).unwrap();
            assert!(Dialog::Saved(&saved).record(0, false, &m, &mut trace));
        }
    }
}
