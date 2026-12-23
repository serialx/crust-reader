//! UI-oracle fixtures of the OPDS browser: the data that
//! `uiOracleOpdsEnter` staged on the native activity. Compiled only with
//! the `ui-oracle` feature. The staged screen paints through the shipping
//! shell and `Page` code.
use super::*;
use crate::app::catalog::shell::oracle::{launch, Stage};

// Case numbers passed by test/ui_screens/firmware/UiOracleEntry.cpp.
const BROWSE: u8 = 1;
const EMPTY: u8 = 2;
const AUTH_CASE: u8 = 3;
const ERROR_CASE: u8 = 4;
const LOADING_CASE: u8 = 5;
const DOWNLOAD: u8 = 6;
const BYTES: u8 = 7;

const TITLE: &[u8] = b"Fixture catalog";
const STATUS: &[u8] = b"A synthetic book with a long title that wraps onto a second line";
const ERROR_TEXT: &[u8] = b"The fixture server could not return its catalog. Please try again.";

/// Replaces the current activity with a browser for an empty server, as
/// the native fixture did with `OpdsBookBrowserActivity(..., OpdsServer{})`.
#[no_mangle]
pub extern "C" fn xp_opds_oracle_launch(case: u8) -> bool {
    let account = Account {
        name: Text::default(),
        url: Text::default(),
        username: Text::default(),
        password: Text::default(),
        header: Default::default(),
        normalized: Vec::new(),
        language: Vec::new(),
        key: Vec::new(),
    };
    let Some((screen, page)) = new_screen(account) else {
        return false;
    };
    launch(screen, page, case)
}

/// The 14 rows of the native browse fixture.
fn browse_feed() -> Option<Feed> {
    let mut feed = Feed::default();
    feed.entries.try_reserve_exact(14).ok()?;
    for i in 0..14 {
        let title: &[u8] = match i {
            0 => b"All books",
            1 => b"A synthetic observatory book with a long title to wrap",
            _ => b"The Observatory",
        };
        let heading: &[u8] = match i {
            0 => b"Browse",
            1 => b"Publications",
            _ => b"",
        };
        let entry = Entry {
            kind: if i % 3 == 0 {
                Kind::Navigation
            } else {
                Kind::Book
            },
            purchase: i == 2,
            title: feed.arena.store(title).ok()?,
            author: feed.arena.store(b"Synthetic Author").ok()?,
            heading: feed.arena.store(heading).ok()?,
            detail: feed.arena.store(if i == 2 { b"$3.00" } else { b"" }).ok()?,
            ..Entry::default()
        };
        feed.entries.push(entry);
    }
    Some(feed)
}

/// Applies one fixture in `enter`. False for an unknown case or when the
/// client cannot be set up, so the caller continues with a normal visit.
pub(super) fn stage(screen: &mut Opds, shell: &Shell<Opds>, case: u8) -> bool {
    let (mode, status): (u8, &[u8]) = match case {
        BROWSE | EMPTY => (BROWSING, STATUS),
        AUTH_CASE => (AUTH, b"Passphrase fixture"),
        ERROR_CASE => (ERROR, STATUS),
        LOADING_CASE => (LOADING, b"Loading fixture catalog"),
        DOWNLOAD | BYTES => (DOWNLOADING, STATUS),
        _ => return false,
    };
    let (progress, total) = match case {
        DOWNLOAD => (1_572_864, 4_194_304),
        BYTES => (1_572_864, 0),
        _ => (0, 0),
    };
    // Input on a staged row reaches the ordinary handlers, which need a
    // configured client like the native one after setServer.
    if !screen.connect(shell) {
        return false;
    }
    let Ok(title) = Text::copy(TITLE) else {
        return false;
    };
    let mut feed = None;
    if case == BROWSE {
        let (Some(rows), Ok(next), Ok(last), Ok(template)) = (
            browse_feed(),
            Text::copy(b"/page/2"),
            Text::copy(b"/page/4"),
            Text::copy(b"/search?q={searchTerms}"),
        ) else {
            return false;
        };
        feed = Some(rows);
        screen.pages[2] = next;
        screen.pages[3] = last;
        screen.template = template;
    }
    let stage = Stage {
        mode,
        status,
        error: ERROR_TEXT,
        progress,
        total,
    };
    shell.stage(&stage, |page, _| {
        page.feed_title = title;
        if let Some(rows) = feed {
            page.links = 0b1100;
            page.numbers = (1, 4);
            page.search = true;
            page.feed = Some(rows);
        }
    });
    true
}
