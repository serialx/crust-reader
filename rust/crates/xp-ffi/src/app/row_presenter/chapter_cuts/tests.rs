#![forbid(unsafe_code)]
use super::*;
use xp_ui::scene::Rect;

const TITLES: [&str; 8] = [
    "",
    "One",
    "office office office office office",
    "가나다라마바사아자차카타파하가나다라마바사아자차카타파하",
    "áéíóú áéíóú áéíóú áéíóú",
    "Already short…",
    "A long title that already ends with an ellipsis…",
    "………………………………",
];

/// Ten units for each character and one more for each byte, so that wide letters differ.
fn width(line: &[u8]) -> i32 {
    let characters = line.iter().filter(|&&b| b & 0xc0 != 0x80).count();
    (characters * 10 + line.len()) as i32
}

fn row(resource: u32) -> Command {
    Command {
        kind: Kind::TextHandle as u8,
        resource,
        font: 7,
        max_lines: 1,
        rect: Rect {
            w: 120,
            h: 48,
            ..Rect::default()
        },
        ..Command::default()
    }
}

fn cuts(stride: u8) -> Cuts {
    Cuts {
        first: 1,
        stride,
        ..Cuts::default()
    }
}

/// GfxRenderer::truncatedText and the length rule of paintChapter in ListBandPresentation.cpp.
fn native(title: &str, limit: i32) -> (String, u16) {
    if width(title.as_bytes()) <= limit {
        return (title.into(), 0);
    }
    let ends: Vec<usize> = (title.char_indices().map(|(at, _)| at))
        .chain([title.len()])
        .collect();
    let line = |n: usize| format!("{}…", &title[..ends[n]]);
    let (mut low, mut high) = (0, ends.len() - 1);
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if width(line(middle).as_bytes()) < limit {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let line = line(low);
    let kept = line.len() - 3;
    let saved = kept != 0 && kept < title.len() && line != title;
    (line, if saved { kept as u16 } else { 0 })
}

fn fit(cuts: &mut Cuts, c: &Command, title: &str, generation: u32) -> (Option<String>, usize) {
    let (mut line, mut calls) = (SmallZ::new(), 0);
    let done = cuts
        .fit(c, title.as_bytes(), generation, &mut line, |z| {
            calls += 1;
            width(z)
        })
        .unwrap();
    let text = String::from_utf8(line.as_bytes().to_vec()).unwrap();
    (done.then_some(text), calls)
}

#[test]
fn lines_and_lengths_match_the_native_leaf_on_both_strides() {
    for stride in [1, 4] {
        for (i, title) in TITLES.into_iter().enumerate() {
            for limit in [1, 13, 40, 120, 333, 900] {
                let mut c = row(1 + i as u32 * u32::from(stride));
                c.rect.w = limit;
                let mut cuts = cuts(stride);
                let (expected, saved) = native(title, limit.into());
                let (line, _) = fit(&mut cuts, &c, title, 9);
                assert_eq!(line.as_deref(), Some(&*expected), "{title} {limit}");
                assert_eq!(cuts.lengths[i], saved, "{title} {limit}");
                // A saved cut needs no measurement. A title that fits is measured again.
                let (again, calls) = fit(&mut cuts, &c, title, 9);
                assert_eq!(again, line);
                assert_eq!(calls == 0, saved != 0, "{title} {limit}");
            }
        }
    }
}

#[test]
fn a_change_of_font_facts_drops_every_length() {
    type Change = fn(&mut Command, &mut u32);
    let changes: [Change; 4] = [
        |_, generation| *generation += 1,
        |c, _| c.font += 1,
        |c, _| c.style ^= 1,
        |c, _| c.rect.w -= 20,
    ];
    for change in changes {
        let mut cuts = cuts(1);
        let (mut c, mut generation) = (row(3), 9);
        fit(&mut cuts, &c, TITLES[3], generation);
        cuts.lengths.fill(1);
        change(&mut c, &mut generation);
        let (expected, saved) = native(TITLES[3], c.rect.w.into());
        assert_eq!(fit(&mut cuts, &c, TITLES[3], generation).0, Some(expected));
        let mut lengths = [0; 24];
        lengths[2] = saved;
        assert_eq!(cuts.lengths, lengths);
        assert_eq!(
            (cuts.generation, cuts.font, cuts.style, cuts.width),
            (generation, c.font, c.style, c.rect.w)
        );
    }
}

#[test]
fn a_length_that_no_longer_cuts_the_title_is_measured() {
    let mut cuts = cuts(1);
    let c = row(1);
    fit(&mut cuts, &c, TITLES[2], 9);
    let short = "One";
    for length in [short.len() as u16, u16::MAX] {
        cuts.lengths[0] = length;
        let (line, calls) = fit(&mut cuts, &c, short, 9);
        assert_eq!((line.as_deref(), calls), (Some(short), 1));
        assert_eq!(cuts.lengths[0], 0);
    }
}

#[test]
fn other_rows_stay_with_the_ordinary_text_path() {
    let others: [fn(&mut Command); 9] = [
        |c| c.kind = Kind::Text as u8,
        |c| c.max_lines = 2,
        |c| c.max_lines = 0,
        |c| c.align = 1,
        |c| c.style = 2,
        |c| c.rect.w = 0,
        |c| c.resource = 0,
        |c| c.resource = 6,
        |c| c.resource = 1 + 4 * 24,
    ];
    for change in others {
        let mut cuts = cuts(4);
        cuts.lengths[0] = 5;
        let mut c = row(1);
        change(&mut c);
        assert_eq!(fit(&mut cuts, &c, TITLES[2], 9), (None, 0));
        assert_eq!((cuts.generation, cuts.lengths[0]), (0, 5));
    }
    // A zeroed owner has no rows yet.
    let mut cuts = Cuts::default();
    assert_eq!(fit(&mut cuts, &row(1), TITLES[2], 9), (None, 0));
}
