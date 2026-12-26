extern crate self as reader;
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ui/src/battery.rs"]
mod battery;
mod chrome;
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ui/src/reader/status.rs"]
mod status;
use chrome::{Cut, Header, Hints, Layout, Metrics, Preview, Sample};
use std::cell::RefCell;

fn show(s: &Sample) {
    println!(
        "header {}% {} {}",
        s.percent,
        u8::from(s.charging),
        s.clock.as_deref().unwrap_or("-")
    );
}

fn headers() {
    for kind in 0..4 {
        println!("@style {kind}");
        let mut header = Header::default();
        let mut events = String::new();
        for (title, percent) in [(None, 21), (Some(""), 73), (Some("Retry"), 90)] {
            if let Some(sample) = header.capture(kind, title, None, None, || {
                events.push_str("BUT");
                Sample {
                    percent,
                    charging: percent == 73,
                    clock: Some("09:45".into()),
                }
            }) {
                show(&sample);
            }
            if title.is_none() {
                println!("untitled [{events}]");
            }
        }
        println!("read [{events}]");
    }
    println!("@frozen");
    let mut saved = Sample {
        percent: 35,
        charging: false,
        clock: Some("10:01".into()),
    };
    let frozen = Sample {
        percent: 86,
        charging: true,
        clock: Some("10:02".into()),
    };
    let mut frame = Header::default();
    let first = frame
        .capture(3, Some("Saved"), None, Some(&saved), || unreachable!())
        .unwrap();
    show(&first);
    show(
        &frame
            .capture(
                3,
                Some("Explicit"),
                Some(&frozen),
                Some(&saved),
                || unreachable!(),
            )
            .unwrap(),
    );
    saved.clock.take();
    show(&first);
    println!("read []");
}

fn titles() {
    println!("@title");
    let title = "한글Title";
    let mut cut = Cut::default();
    let mut key = Metrics {
        width: 80,
        font: 4,
        bold: true,
        generation: 7,
    };
    let mut fit = |key, line: &str| {
        let mut event = "";
        let painted = cut.fit(title, key, || {
            event = "M";
            line.to_owned()
        });
        println!("{painted} {} [{event}]", cut.bytes());
    };
    fit(key, "한글…");
    fit(key, "wrong");
    key.width = 44;
    fit(key, "한…");
    key.generation += 1;
    fit(key, "한글…");
    key.font += 1;
    fit(key, "한…");
    key.bold = false;
    fit(key, "한글T…");
    key.width = 45;
    fit(key, "other…");
    fit(key, title);
}

#[derive(Clone, Copy, PartialEq)]
enum Failure {
    None,
    Scan,
    Install,
    Caption,
}

fn caption(p: &Preview, events: &RefCell<String>) {
    let l = p.layout;
    let mut facts = status::Facts {
        screen_width: l.screen.0,
        screen_height: l.screen.1,
        status_height: l.status,
        ..Default::default()
    };
    let (x, y) = battery::preview(&mut facts, l.hints, l.caption_width);
    assert_eq!((i32::from(x), i32::from(y)), p.caption());
    assert_eq!(facts.screen_height, p.height());
    println!("caption STR_PREVIEW {x} {y}");
    events.borrow_mut().push('C');
}

fn preview(physical: bool, swapped: bool, mode: usize, fault: Failure, available: bool) {
    println!(
        "@preview {} {} {mode} {} {}",
        u8::from(physical),
        u8::from(swapped),
        fault as u8,
        u8::from(available)
    );
    let order = if physical {
        Hints::Physical
    } else {
        Hints::Logical {
            buttons: [0, 1, 2, 3],
            roles: [2, 3, 1, 0],
            swapped,
        }
    };
    let hints = order.capture(["Back", "OK", "Prev", "Next"]);
    println!("hints {}", hints.join("/"));
    let p = Preview {
        layout: Layout {
            screen: (528, 792),
            hints: 32,
            status: 26,
            caption_width: 65,
            padding: 40,
        },
        title: ["STR_EXAMPLE_BOOK", "STR_EXAMPLE_CHAPTER", ""][mode],
        battery: mode != 2,
        percent: mode == 0,
        clock: mode != 1,
        available,
    };
    let events = RefCell::new(String::new());
    let saved = p.commit(
        || {
            caption(&p, &events);
            if fault == Failure::Caption {
                return false;
            }
            events.borrow_mut().push_str("LS");
            fault != Failure::Scan
        },
        || {
            events.borrow_mut().push('I');
            fault != Failure::Install
        },
        || {
            events.borrow_mut().push_str("BU");
            (73, true)
        },
        || {
            events.borrow_mut().push('T');
            Some("1:02 PM".into())
        },
    );
    let ok = u8::from(saved.is_some());
    println!("installed {ok} {ok} [{}]", events.borrow());
    if let Some(frozen) = saved {
        let s = frozen.sample;
        let view = frozen.preview;
        events.borrow_mut().clear();
        caption(&view, &events);
        println!(
            "saved {} {} {} {} {} {} {} {}",
            view.title,
            view.height(),
            s.percent,
            u8::from(s.charging),
            frozen.layout_percent,
            s.clock.as_deref().unwrap_or("-"),
            u8::from(view.available),
            u8::from(view.digits())
        );
        println!("replay [{}]", events.borrow());
    }
}

fn main() {
    headers();
    titles();
    preview(false, false, 0, Failure::None, false);
    preview(false, true, 1, Failure::None, false);
    preview(true, true, 2, Failure::None, false);
    preview(true, true, 2, Failure::None, true);
    preview(false, true, 0, Failure::Caption, false);
    preview(false, true, 0, Failure::Scan, false);
    preview(false, true, 0, Failure::Install, false);
}
