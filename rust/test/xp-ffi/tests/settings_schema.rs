//! Schema and all web projections against the original board vectors.
#![forbid(unsafe_code)]
use crust_app::settings::{
    settings_labels,
    store::values::Image,
    store::{
        files::{Files, Label},
        labels::Message,
        schema::{fact, Board, Control, Kind, Row, TABLE},
        values::{at, Get, Read, Write as _, NOWHERE},
    },
};
use std::fmt::Write;
use xp_core::i18n::ids;
const IDS: &[u16] = &settings_labels!(ids);

const GOLDEN: &str = include_str!("../../../../test/settings_table/golden.txt");
const STRINGS: &str = include_str!("../../../../lib/I18n/translations/english.yaml");
const HEADER: &str = include_str!("../../../crates/xp-ffi/include/xp_settings_table.h");

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

struct Card(bool);
const LONG_FAMILY: &[u8] = &[b'f'; 40];
const LONG_FOLDER: &[u8] = &[b'd'; 127];
const FAMILIES: [&[u8]; 3] = [b"Alpha", b"Beta Font", LONG_FAMILY];
const FOLDERS: [&[u8]; 3] = [b"de", b"english", LONG_FOLDER];
impl Files for Card {
    fn families(&self) -> usize {
        3 * usize::from(self.0)
    }
    fn family(&self, i: usize) -> &[u8] {
        FAMILIES[i]
    }
    fn sizes(&self) -> &[u32; 8] {
        if self.0 {
            &[1 << 10 | 1 << 12 | 1 << 15, 0, 0, 0, 0, 0, 0, 0]
        } else {
            &[1 << 12 | 1 << 14 | 1 << 16 | 1 << 18, 0, 0, 0, 0, 0, 0, 0]
        }
    }
    fn dictionaries(&self) -> usize {
        3 * usize::from(self.0)
    }
    fn dictionary(&self, i: usize) -> &[u8] {
        FOLDERS[i]
    }
}

struct Test {
    names: Vec<&'static str>,
    memory: Image,
    out: String,
}
impl Test {
    fn new() -> Self {
        let names: Vec<_> = STRINGS
            .lines()
            .filter(|l| l.starts_with("STR_"))
            .map(|l| l.split(':').next().unwrap())
            .collect();
        for (id, name) in [
            (xp_core::i18n::ids::STR_SLEEP_SCREEN, "STR_SLEEP_SCREEN"),
            (xp_core::i18n::ids::STR_CLOCK_SYNCED, "STR_CLOCK_SYNCED"),
            (xp_core::i18n::ids::STR_NOTO_SANS, "STR_NOTO_SANS"),
        ] {
            assert_eq!(names[usize::from(id)], name);
        }
        Self {
            names,
            memory: Image::empty(),
            out: String::new(),
        }
    }
    fn name(&self, id: Message) -> &'static str {
        self.names[usize::from(IDS[id as usize])]
    }

    fn store(&mut self, board: Board) {
        for row in TABLE.iter().filter(|r| r.stored(board)) {
            let (kind, min, max) = match row.kind {
                Kind::Toggle => ("toggle", 0, 2),
                Kind::Range(min, max, _) => ("value", min, max),
                Kind::Text(capacity) => ("text", 0, capacity),
                _ => ("enum", 0, row.count(board)),
            };
            let key = row.key.name();
            writeln!(
                self.out,
                "store {key} {} {kind} {min} {max}",
                row.at.start()
            )
            .unwrap();
        }
    }

    fn screen(&mut self, board: Board) {
        let caps = board.caps();
        writeln!(self.out, "caps {caps}").unwrap();
        for row in TABLE.iter().filter(|r| r.on_screens(board)) {
            let (kind, (min, max, step)) = match row.kind {
                Kind::Toggle => (0, (0, 0, 0)),
                Kind::Range(min, max, step) => (3, (min, max, step)),
                Kind::Text(_) => (4, (0, 0, 0)),
                _ => (1, (0, 0, 0)),
            };
            let at = match row.kind {
                Kind::Text(_) | Kind::Size | Kind::Dictionary => -1,
                _ => row.at.start() as i32,
            };
            let d = row.descriptor();
            write!(
                self.out,
                "screen {} {} {} {} {} {} {kind} {at} {min} {max} {step}",
                self.name(row.name),
                d.category,
                d.field,
                u8::from(d.text),
                d.control as u8,
                u8::from(d.theme),
            )
            .unwrap();
            for choice in 0..row.count(board) {
                let label = self.name(row.label(board, choice.into()).unwrap());
                write!(self.out, " {label}={}", row.store(board, choice)).unwrap();
            }
            assert_eq!(row.label(board, row.count(board).into()), None);
            self.out.push('\n');
        }
    }

    fn prefill(&mut self) {
        self.memory = Image::empty();
        self.memory.set(at::fontFamily, 7);
        self.memory.set(at::fontPointSize, 14);
        for (at, text) in [
            (at::sdFontFamilyName, "An older family name"),
            (at::dictionaryName, "an older dictionary"),
            (at::opdsDownloadFolder, "/older/folder"),
        ] {
            self.memory.put_text(at, text.as_bytes());
        }
    }
    fn change(&mut self, row: &Row, board: Board, card: &Card, value: u8, text: &[u8]) {
        self.prefill();
        let record = &mut self.memory;
        row.write(board, card, record, value, text);
        write!(self.out, " {:016x}", hash(self.memory.bytes())).unwrap();
    }

    fn web(&mut self, board: Board, card: &Card, deep: bool) {
        for row in TABLE.iter().filter(|r| r.shown(board)) {
            let sync = row.at == NOWHERE;
            let hidden = !row.on_web(board);
            let (kind, range) = match row.kind {
                Kind::Toggle => (0, (0, 0, 0)),
                Kind::Range(min, max, step) => (2, (min, max, step)),
                Kind::Text(_) | Kind::SyncText(_) => (3, (0, 0, 0)),
                _ => (1, (0, 0, 0)),
            };
            write!(
                self.out,
                "web {} {} {} {kind} {} {} {} {} {} {} {}",
                row.key.name(),
                self.name(row.name),
                self.name(row.group),
                u8::from(hidden),
                u8::from(matches!(row.kind, Kind::SyncText(true))),
                u8::from(row.off_on()),
                if let Kind::Text(n) = row.kind { n } else { 0 },
                range.0,
                range.1,
                range.2
            )
            .unwrap();
            let choices = row.choices(board, card);
            for i in 0..choices {
                match row.choice(board, card, i).unwrap() {
                    Label::Id(_) if matches!(row.kind, Kind::Dictionary) => {
                        self.out.push_str(" \"None\"")
                    }
                    Label::Id(_) if matches!(row.kind, Kind::Family) && card.0 => {
                        self.out.push_str(" \"Noto\"")
                    }
                    Label::Id(id) => {
                        let label = self.name(id);
                        write!(self.out, " {label}").unwrap();
                        if matches!(row.kind, Kind::Coded(_)) {
                            write!(self.out, "={}", row.store(board, i as u8)).unwrap();
                        }
                    }
                    Label::Text(text) => {
                        write!(self.out, " \"{}\"", str::from_utf8(text).unwrap()).unwrap()
                    }
                    Label::Points(n) => write!(self.out, " \"{n} pt\"").unwrap(),
                }
            }
            if matches!(row.kind, Kind::Family | Kind::Size | Kind::Dictionary) {
                assert_eq!(row.choice(board, card, choices), None);
            }
            self.out.push('\n');
            if sync {
                continue;
            }
            let record = &mut self.memory;
            if matches!(row.kind, Kind::Coded(_)) {
                self.out.push_str("shown");
                for raw in 0..14 {
                    record.set(row.at, raw);
                    write!(self.out, " {}", row.read(board, card, record)).unwrap();
                }
                self.out.push('\n');
            }
            if !deep || hidden {
                continue;
            }
            let special = matches!(row.kind, Kind::Family | Kind::Size | Kind::Dictionary);
            if special {
                self.out.push_str("shown");
                let mut shown = Vec::new();
                match row.kind {
                    Kind::Family => {
                        for family in ["", "Alpha", "Beta Font", "beta font", "missing"] {
                            for stored in [0, 1, 255] {
                                record.put_text(at::sdFontFamilyName, family.as_bytes());
                                record.set(row.at, stored);
                                shown.push(row.read(board, card, record));
                            }
                        }
                    }
                    Kind::Size => {
                        for stored in [0, 8, 11, 12, 13, 14, 17, 22, 255] {
                            record.set(row.at, stored);
                            shown.push(row.read(board, card, record));
                        }
                    }
                    _ => {
                        for stored in ["", "de", "english", "gone"] {
                            record.put_text(row.at, stored.as_bytes());
                            shown.push(row.read(board, card, record));
                        }
                    }
                }
                for value in shown {
                    write!(self.out, " {value}").unwrap();
                }
                self.out.push('\n');
            }
            self.out.push_str("set");
            match row.kind {
                Kind::Text(_) => {
                    for text in [
                        "",
                        "/new",
                        "/exactly/sixty-three/bytes/long/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    ] {
                        self.change(row, board, card, 0, text.as_bytes());
                    }
                }
                Kind::Range(min, max, _) => {
                    self.change(row, board, card, min, b"");
                    self.change(row, board, card, max, b"");
                }
                Kind::Toggle => {
                    self.change(row, board, card, 0, b"");
                    self.change(row, board, card, 1, b"");
                }
                _ => {
                    for i in 0..choices {
                        self.change(row, board, card, i as u8, b"");
                    }
                }
            }
            self.out.push('\n');
        }
    }
    fn list(&mut self, bits: u32, slide: u8, files: bool, deep: bool) {
        let probes = core::array::from_fn(|i| bits & (1 << i) != 0);
        let board = Board::sample(probes, slide, files);
        self.store(board);
        self.screen(board);
        self.web(board, &Card(files), deep);
    }
}

/// Compares one section of the golden file: a head line and the text, if any.
fn compare(test: &mut Test, section: &[&str]) {
    let words: Vec<_> = section[0].split(' ').collect();
    let [mark, label, bits, files, expected] = words[..] else {
        panic!("bad head: {}", section[0])
    };
    let bits = u32::from_str_radix(bits, 16).unwrap();
    let files = files == "files=1";
    test.out.clear();
    if mark == "=" {
        test.list(bits, 0, files, true);
        // The full text, where the file has it, names the row that differs.
        let mut lines = test.out.lines();
        for line in &section[1..] {
            assert_eq!(
                lines.next().unwrap_or("(no row)"),
                *line,
                "{label} {bits:05x}"
            );
        }
    } else {
        let fixed = bits & !(0b11111 << fact::LIGHT);
        for inner in 0..64u32 {
            let slide = (inner >> 2 & 3).saturating_sub(1) as u8;
            let probes = (inner & 1) << fact::LIGHT
                | (inner >> 1 & 1) << fact::WARM_LIGHT
                | u32::from(inner >> 2 & 3 != 0) << fact::SLIDE_SWITCH
                | (inner >> 4 & 1) << fact::TILT
                | (inner >> 5) << fact::CLOCK;
            test.list(fixed | probes, slide, files, false);
            writeln!(test.out, "switch {slide} bits {:05x}", fixed | probes).unwrap();
        }
    }
    let actual = format!("{:016x}", hash(test.out.as_bytes()));
    assert_eq!(actual, expected, "list differs: {}", section[0]);
}

#[test]
fn a_flipped_probe_changes_the_native_board_word() {
    for line in GOLDEN.lines().filter(|line| line.starts_with("= ")) {
        let raw = line.split_whitespace().nth(2).unwrap();
        let bits = u32::from_str_radix(raw, 16).unwrap();
        let probes = core::array::from_fn(|i| bits & (1 << i) != 0);
        let matches = |input| {
            let board = Board::sample(input, 0, false);
            (0..fact::NATIVE).all(|i| board.has(i) == (bits & (1 << i) != 0))
        };
        assert!(matches(probes));
        for i in 0..probes.len() {
            let mut fault = probes;
            fault[i] = !fault[i];
            assert!(!matches(fault));
        }
    }
}

#[test]
fn the_table_matches_the_native_lists() {
    let lines: Vec<_> = GOLDEN.lines().collect();
    let mut sections: Vec<_> = lines
        .chunk_by(|_, next| !next.starts_with(['=', '+']))
        .collect();
    let boards = sections.iter().filter(|s| s[0].starts_with('=')).count();
    assert_eq!((boards, sections.len()), (22, 22 + 960));
    // Real boards first: their text names the row.
    sections.sort_by_key(|s| s[0].starts_with('+'));
    let (real, grid) = sections.split_at(boards);
    let mut test = Test::new();
    real.iter().for_each(|s| compare(&mut test, s));
    std::thread::scope(|scope| {
        for part in grid.chunks(grid.len().div_ceil(3)) {
            scope.spawn(move || {
                let mut test = Test::new();
                part.iter().for_each(|s| compare(&mut test, s));
            });
        }
    });
}

#[test]
fn the_header_names_the_same_facts() {
    let names: Vec<_> = HEADER
        .lines()
        .filter_map(|l| l.trim().strip_prefix("XP_SETTINGS_")?.strip_suffix(','))
        .collect();
    let facts = [
        ("TOUCH", fact::TOUCH),
        ("HOME_KEY", fact::HOME_KEY),
        ("DOUBLE_CLICK", fact::DOUBLE_CLICK),
        ("FADING_FIX", fact::FADING_FIX),
        ("COVER_GRID", fact::COVER_GRID),
        ("EEGO_A4", fact::EEGO_A4),
        ("LIGHT_BUILD", fact::LIGHT_BUILD),
        ("WARM_BUILD", fact::WARM_BUILD),
        ("HAPTIC_BUILD", fact::HAPTIC_BUILD),
        ("VECTOR_BUILD", fact::VECTOR_BUILD),
        ("SLIDE_BUILD", fact::SLIDE_BUILD),
        ("FRONT_KEYS", fact::FRONT_KEYS),
        ("DOUBLE_IS_LIGHT", fact::DOUBLE_IS_LIGHT),
        ("LIGHT", fact::LIGHT),
        ("WARM_LIGHT", fact::WARM_LIGHT),
        ("SLIDE_SWITCH", fact::SLIDE_SWITCH),
        ("TILT", fact::TILT),
        ("CLOCK", fact::CLOCK),
    ];
    assert_eq!(names.len(), usize::from(fact::NATIVE));
    for (i, (name, value)) in facts.into_iter().enumerate() {
        assert_eq!((names[i], usize::from(value)), (name, i));
    }
}

// The pairs of rebuildSettings() at bcdfb338.
#[test]
fn every_action_and_section_keeps_its_label() {
    use crust_app::{
        settings::ids::*,
        settings_widgets::menu::{ACTION_LABELS, TITLES},
    };
    use xp_core::i18n::ids::*;
    let actions = [
        (ACTION_NONE, STR_NONE_OPT),
        (ACTION_REMAP_FRONT_BUTTONS, STR_REMAP_FRONT_BUTTONS),
        (ACTION_CUSTOMISE_STATUS_BAR, STR_CUSTOMISE_STATUS_BAR),
        (ACTION_CLOCK_SETTINGS, STR_CLOCK),
        (ACTION_KOREADER_SYNC, STR_KOREADER_SYNC),
        (ACTION_OPDS_BROWSER, STR_OPDS_SERVERS),
        (ACTION_NETWORK, STR_WIFI_NETWORKS),
        (ACTION_BLUETOOTH, STR_BT_PAGE_TURNER),
        (ACTION_CLEAR_CACHE, STR_CLEAR_READING_CACHE),
        (ACTION_CHECK_FOR_UPDATES, STR_CHECK_UPDATES),
        (ACTION_SD_FIRMWARE_UPDATE, STR_SD_FIRMWARE_UPDATE),
        (ACTION_LANGUAGE, STR_LANGUAGE),
        (ACTION_DOWNLOAD_FONTS, STR_MANAGE_FONTS),
        (ACTION_TEXT_SETTINGS, STR_TEXT_SETTINGS),
        (ACTION_PLUGINS, STR_PLUGINS),
        (ACTION_KEYBOARD_LAYOUTS, STR_KEYBOARD_LAYOUTS),
        (ACTION_HOME_BUTTON, STR_HOME_BUTTON),
        (ACTION_ABOUT, STR_ABOUT),
    ];
    assert_eq!(actions.len(), ACTION_LABELS.len());
    for (i, (action, label)) in actions.into_iter().enumerate() {
        assert_eq!((usize::from(action), ACTION_LABELS[i]), (i, label));
    }
    let sections = [
        (SECTION_GENERAL, STR_SETTINGS_GENERAL),
        (SECTION_DISPLAY, STR_CAT_DISPLAY),
        (SECTION_READER, STR_CAT_READER),
        (SECTION_CONTROLS, STR_CAT_CONTROLS),
        (SECTION_LIBRARY, STR_LIBRARY),
        (SECTION_NETWORK, STR_SETTINGS_NETWORK),
    ];
    assert_eq!(sections.len(), TITLES.len());
    for (section, title) in sections {
        assert_eq!(TITLES[usize::from(section)], title);
    }
}

#[test]
fn a_long_dictionary_folder_is_stored_whole() {
    struct Folders([Vec<u8>; 3]);
    impl Files for Folders {
        fn families(&self) -> usize {
            0
        }
        fn family(&self, _: usize) -> &[u8] {
            unreachable!()
        }
        fn sizes(&self) -> &[u32; 8] {
            &[0; 8]
        }
        fn dictionaries(&self) -> usize {
            3
        }
        fn dictionary(&self, i: usize) -> &[u8] {
            &self.0[i]
        }
    }
    // Two folders that differ only after byte 31, the old field's last byte.
    let shared = [b'a'; 31];
    let folders = Folders([
        [&shared[..], b"-one"].concat(),
        [&shared[..], b"-two"].concat(),
        vec![b'b'; 127],
    ]);
    let row = TABLE
        .iter()
        .find(|r| r.key.name() == "dictionaryName")
        .unwrap();
    let board = Board::new(0, 0, true);
    let mut test = Test::new();
    let record = &mut test.memory;
    assert_eq!(row.choices(board, &folders), 4);
    for choice in 1..=3 {
        row.write(board, &folders, record, choice, b"");
        let name = folders.dictionary(usize::from(choice) - 1);
        assert_eq!(record.text(row.at), name);
        assert_eq!(row.read(board, &folders, record), choice);
        let label = row.choice(board, &folders, choice.into());
        assert_eq!(label, Some(Label::Text(name)));
    }
    // A stored name that matches no folder shows as None.
    record.put_text(row.at, &shared);
    assert_eq!(row.read(board, &folders, record), 0);
    row.write(board, &folders, record, 0, b"");
    assert_eq!(record.get(row.at), 0);
}

#[test]
fn text_stops_at_its_capacity_and_at_a_nul() {
    let mut test = Test::new();
    let record = &mut test.memory;
    record.put_text(at::sdFontFamilyName, &[b'x'; 40]);
    assert_eq!(record.text(at::sdFontFamilyName), &[b'x'; 31]);
    assert_eq!(record.bytes()[at::sdFontFamilyName.start() + 32], 0);
    record.put_text(at::sdFontFamilyName, b"ab\0cd");
    assert_eq!(record.text(at::sdFontFamilyName), b"ab");
    assert_eq!(record.bytes()[at::sdFontFamilyName.start() + 3], 0);
    assert_eq!(Control::Other as u8, 0);
}

// The former private C aliases in xp_ui_settings.h at 42ff1c342.
// Keep each number pinned across both the shared kit and the Settings policy.
#[test]
fn list_and_action_numbers_survive_the_private_abi_removal() {
    use crust_app::settings::ids as policy;
    use xp_ui::settings::protocol as kit;
    macro_rules! shared {
        ($($id:ident = $expected:literal,)+) => {
            $(
                assert_eq!(policy::$id, $expected);
                assert_eq!(kit::$id, $expected);
            )+
        };
    }
    shared! {
        ACTION_NONE = 0,
        ACTION_REMAP_FRONT_BUTTONS = 1,
        ACTION_CUSTOMISE_STATUS_BAR = 2,
        ACTION_CLOCK_SETTINGS = 3,
        ACTION_KOREADER_SYNC = 4,
        ACTION_OPDS_BROWSER = 5,
        ACTION_NETWORK = 6,
        ACTION_BLUETOOTH = 7,
        ACTION_CLEAR_CACHE = 8,
        ACTION_CHECK_FOR_UPDATES = 9,
        ACTION_SD_FIRMWARE_UPDATE = 10,
        ACTION_LANGUAGE = 11,
        ACTION_DOWNLOAD_FONTS = 12,
        ACTION_TEXT_SETTINGS = 13,
        ACTION_PLUGINS = 14,
        ACTION_KEYBOARD_LAYOUTS = 15,
        ACTION_HOME_BUTTON = 16,
        ACTION_ABOUT = 17,
        CLOCK_TIMEZONE = 0,
        CLOCK_DST = 1,
        CLOCK_FORMAT = 2,
        CLOCK_SHOW_ON_HOME = 3,
        CLOCK_SYNC = 4,
        STATUS_CHAPTER_PAGE_COUNT = 0,
        STATUS_BOOK_PROGRESS_PERCENTAGE = 1,
        STATUS_PROGRESS_BAR = 2,
        STATUS_PROGRESS_BAR_THICKNESS = 3,
        STATUS_TITLE = 4,
        STATUS_BATTERY = 5,
        STATUS_XTC_STATUS_BAR = 6,
        STATUS_CLOCK = 7,
        SECTION_GENERAL = 0,
        SECTION_DISPLAY = 1,
        SECTION_READER = 2,
        SECTION_CONTROLS = 3,
        SECTION_LIBRARY = 4,
        SECTION_NETWORK = 5,
        SECTION_COUNT = 6,
        SHARED_ROWS = 255,
    }
    assert_eq!(kit::ROOT, 0);
    assert_eq!(kit::SECTION, 1);
    assert_eq!(kit::ABOUT, 2);
    assert_eq!(kit::BLE, 3);
    assert_eq!(kit::REMAP, 4);
    assert_eq!(kit::CLOCK, 5);
    assert_eq!(kit::SYNC, 6);
    assert_eq!(kit::HOME_BUTTON, 7);
    assert_eq!(kit::LAYOUTS, 8);
    assert_eq!(kit::LANGUAGE, 9);
    assert_eq!(kit::STATUS_BAR, 10);
    assert_eq!(kit::TIMEZONE, 11);
    assert_eq!(kit::RESET, 4);
    assert_eq!(kit::COMMIT, 5);
    assert_eq!(kit::SAVE_VALUE, 6);
    assert_eq!(kit::POPUP, 7);
    assert_eq!(kit::OPEN, 8);
}
