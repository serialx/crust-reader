//! UI-oracle fixtures of the plugin catalog: the data that
//! `uiOraclePluginEnter` staged on the native activity. Compiled only with
//! the `ui-oracle` feature. The staged screen paints through the shipping
//! shell and `View` code.
use super::*;
use crate::app::catalog::shell::oracle::{launch, Stage};

// Case numbers passed by test/ui_screens/firmware/UiOracleEntry.cpp.
const BROWSE: u8 = 1;
const XML_CASE: u8 = 2;
const LISTS_CASE: u8 = 3;
const EMPTY: u8 = 4;
const ERROR_CASE: u8 = 5;
const LOADING_CASE: u8 = 6;
const WIFI: u8 = 7;
const SEARCH: u8 = 8;
const DOWNLOAD: u8 = 9;
const DONE_CASE: u8 = 10;
const NO_TOKEN_CASE: u8 = 11;
const AUTH_CASE: u8 = 12;

const TITLE: &[u8] = b"Fixture plugins";
const STATUS: &[u8] = b"A synthetic plugin with a long title that wraps onto a second line";
const ERROR_TEXT: &[u8] = b"The fixture server could not return its catalog. Please try again.";

/// Replaces the current activity with a plugin catalog, as the native
/// fixture did with `PluginCatalogActivity(renderer, input)`.
#[no_mangle]
pub extern "C" fn xp_plugin_oracle_launch(case: u8) -> bool {
    let Some(app) = app() else {
        return false;
    };
    launch(Catalog::new(), View::new(app), case)
}

/// The 16 items of the browse and XML fixtures.
fn items(xml: bool) -> Option<Group> {
    let mut g = Group::default();
    g.rows.try_reserve_exact(16).ok()?;
    for i in 0..16 {
        let title: &[u8] = if i == 0 {
            b"A synthetic observatory plugin with a long title to wrap"
        } else {
            b"The Observatory"
        };
        let directory = xml && i % 3 == 0;
        let status: &[u8] = if i % 3 == 0 { b"Update" } else { b"Installed" };
        let label = g.push(&[title])?;
        let subtitle = g.push(&[b"A long synthetic description of the observatory and its many shelves, tools and reading rooms. This text tests the catalog subtitle wrapping."])?;
        let value = g.push(&[if directory { b">" } else { status }])?;
        g.rows.push(Cells {
            label,
            subtitle,
            value,
            directory,
        });
    }
    Some(g)
}

/// The 14 lists of the list picker fixture.
fn lists() -> Option<Group> {
    let mut g = Group::default();
    g.rows.try_reserve_exact(14).ok()?;
    for i in 0..14 {
        let title: &[u8] = if i == 0 {
            b"A long synthetic collection name for the observatory"
        } else {
            b"Observatory collection"
        };
        let label = g.push(&[title])?;
        g.rows.push(Cells {
            label,
            subtitle: Slot::None,
            value: Slot::None,
            directory: false,
        });
    }
    Some(g)
}

/// Applies one fixture in `enter`. False for an unknown case, so the
/// caller continues with a normal visit.
pub(super) fn stage(catalog: &mut Catalog, shell: &Shell<Catalog>, case: u8) -> bool {
    // The emulator selects case 13 at xp_plugin_oracle_launch. Unlike the
    // paint-only list it needs a real item for Confirm to open Details.
    if case == 13 {
        let host = &mut catalog.host;
        let raw = br#"{"browse":{"url":"fixture","items":"rows","fields":{"version":"version"}}}"#;
        host.doc = Document::parse(raw, b"", &host.vars);
        let mut item = ItemRow::default();
        item.row.fields[0] = STATUS.to_vec();
        host.rows.push(item);
        shell.set_mode(BROWSING);
        catalog.show(shell, None, ITEMS);
        shell.request(false);
        return true;
    }
    let mode = match case {
        BROWSE | XML_CASE | EMPTY => BROWSING,
        LISTS_CASE => LIST_PICKER,
        ERROR_CASE => ERROR,
        LOADING_CASE => LOADING,
        WIFI => CHECK_WIFI,
        SEARCH => SEARCH_INPUT,
        DOWNLOAD => DOWNLOADING,
        DONE_CASE => DONE,
        NO_TOKEN_CASE => NO_TOKEN,
        AUTH_CASE => AUTH,
        _ => return false,
    };
    let (progress, total) = if case == DOWNLOAD {
        (1_572_864, 4_194_304)
    } else {
        (0, 0)
    };
    let browse = matches!(case, BROWSE | XML_CASE);
    let rows = if browse {
        items(case == XML_CASE)
    } else {
        Some(Group::default())
    };
    let list = if case == LISTS_CASE {
        lists()
    } else {
        Some(Group::default())
    };
    let (Some(mut rows), Some(mut list), Ok(mut title)) = (rows, list, Text::copy(TITLE)) else {
        return false;
    };
    let (mut url, mut code) = (Text::default(), Text::default());
    if case == AUTH_CASE
        && (url.assign(b"https://example.invalid/activate").is_err()
            || code.assign(b"TEST-ABCD").is_err())
    {
        return false;
    }
    let now = shell.now();
    let stage = Stage {
        mode,
        status: STATUS,
        error: ERROR_TEXT,
        progress,
        total,
    };
    shell.stage(&stage, |view, state| {
        core::mem::swap(&mut view.items, &mut rows);
        core::mem::swap(&mut view.lists, &mut list);
        core::mem::swap(&mut view.catalog, &mut title);
        core::mem::swap(&mut view.auth_url, &mut url);
        core::mem::swap(&mut view.auth_code, &mut code);
        // manifest.searchUrl is set; hasSearch is false for an XML list.
        view.search = case == BROWSE;
        // authType "device_code".
        state.plugin_flags |= DEVICE_CODE;
        if browse {
            if case == XML_CASE {
                state.plugin_flags |= XML;
            }
            state.page = 2;
            state.plugin_flags |= MORE;
        }
        if case == AUTH_CASE {
            state.auth_next_poll_ms = now.wrapping_add(3_600_000);
        }
    });
    true
}
