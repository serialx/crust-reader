#![deny(unsafe_code)]
mod activity;
mod bookmark_actions;
mod bookmark_activity;
#[cfg(feature = "app-test")]
mod bookmark_host;
pub(super) mod bookmark_owned;
mod bookmark_view;
mod bookmark_window;
mod chapter_book;
pub(in crate::app) mod chapter_view;
mod chapters;
#[path = "results.rs"]
mod child_result;
pub(in crate::app) mod clip;
mod clipping_actions;
mod clipping_activity;
mod clipping_view;
mod clipping_window;
mod commands;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) mod displayed;
#[cfg(feature = "app-test")]
mod host;
#[cfg(not(feature = "app-test"))]
use crate::app::icons;
mod input;
mod launch;
pub(in crate::app) mod list;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) mod list_navigation;
mod menu;
mod menu_actions;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(super) mod menu_underlay;
mod menu_view;
mod owned;
mod parent;
mod percent;
mod physical;
mod qr;
#[cfg(not(feature = "app-test"))]
pub(in crate::app) mod text;
mod toolbar_owner;
pub(super) mod toolbar_view;
pub(in crate::app::epub) use toolbar_view::ToolbarPaint;

pub(in crate::app) use child_result::ReaderChildResult;
pub(in crate::app) use definition_owned::{DefinitionOwner as Definition, DefinitionSession};

pub(in crate::app) use owned::{ChildTarget, ReaderChild};
pub(in crate::app) use physical::Physical;

pub(in crate::app::epub) use toolbar_owner::{ToolbarSlot, ToolbarTarget};

mod definition_input;
mod definition_navigation;
mod definition_owned;
pub(in crate::app) mod definition_physical;
mod definition_plain;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    feature = "app-test"
))]
#[path = "../../../../../../test/dictionary_engine/band.rs"]
mod definition_run_test;
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
mod definition_runs;
mod definition_selection;
mod definition_text;
mod definition_view;
pub(super) mod end;
mod footnote;
mod lookup;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
pub(super) mod lookup_bands;
mod lookup_view;
mod selection_owned;
pub(in crate::app::epub) mod selection_physical;
#[cfg(all(target_os = "none", not(feature = "app-test")))]
pub(in crate::app) mod selection_render;
#[cfg(not(feature = "band-only"))]
mod selection_resources;
mod selection_scene;

#[cfg(all(test, feature = "app-test"))]
mod selection_tests;

#[cfg(test)]
mod definition_session_tests;

#[cfg(feature = "app-test")]
mod definition_test_bridge;

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(in crate::app) use percent::{percent_leaf, percent_page};
