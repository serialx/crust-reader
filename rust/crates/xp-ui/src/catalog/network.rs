#![forbid(unsafe_code)]
//! Synchronous decisions for the browser, plugins and Hub. Each reply is
//! consumed before the host samples the next fact. No lock spans a child,
//! radio call, cache release or request.
use super::driver::{Action, Delivery};
use super::state::{
    State, BROWSER, BROWSING, DOWNLOADING, HUB, PLUGINS, SEARCH_INPUT, WIFI_SELECTION,
};

#[repr(u8)]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Input {
    Ignore,
    Search,
    Retry,
    Cancel,
}

pub fn input(kind: u8, delivery: &Delivery) -> Input {
    if !matches!(kind, BROWSER | PLUGINS | HUB) {
        return Input::Ignore;
    }
    match delivery.action {
        Action::Search => Input::Search,
        Action::Retry => Input::Retry,
        Action::CancelTransfer => Input::Cancel,
        _ => Input::Ignore,
    }
}

#[repr(u8)]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Command {
    None,
    PickWifi,
    Browse,
    Retry,
    WifiCancelled,
    Search,
    Redraw,
    Cancel,
    CancelForHome,
    ReleaseCaches,
    CheckBlock,
    Get,
    Post,
    ReadStatus,
    Complete,
    Cancelled,
    Home,
    DownloadFailed,
    RequestTooLarge,
    DisconnectAndRestart,
    CheckAddress,
    Push,
    MemoryError,
}

pub enum Event {
    WifiStatus {
        connected: bool,
    },
    WifiAllocated(bool),
    KeyboardAllocated(bool),
    BeginDownload,
    Progress {
        downloaded: u32,
        total: u32,
        now: u32,
    },
    Address {
        nonzero: bool,
        retry: bool,
    },
    WifiResult {
        cancelled: bool,
    },
    SearchResult {
        cancelled: bool,
    },
    Pump {
        back: bool,
        home: bool,
    },
    Prepare,
    FreeHeap(u32),
    LargestBlock {
        bytes: u32,
        post: bool,
    },
    GetResult(u32),
    Finish {
        result: u32,
        home: bool,
    },
    Exit {
        radio_on: bool,
    },
}

// HttpDownloader::DownloadError and the two TLS floors are checked by
// the native fixture at the boundary, including both equality cases.
const OK: u32 = 0;
const HTTP_ERROR: u32 = 1;
const ABORTED: u32 = 3;
const UNAUTHORIZED: u32 = 4;
const REQUEST_TOO_LARGE: u32 = 5;

pub fn next(state: Option<&mut State>, event: Event) -> Command {
    use Command::*;
    match event {
        Event::WifiStatus { connected: true } => CheckAddress,
        Event::WifiStatus { connected: false } | Event::Address { nonzero: false, .. } => PickWifi,
        Event::WifiAllocated(false) | Event::KeyboardAllocated(false) => MemoryError,
        Event::WifiAllocated(true) | Event::KeyboardAllocated(true) => {
            let Some(state) = state else {
                return MemoryError;
            };
            state.set_mode(if matches!(event, Event::WifiAllocated(_)) {
                WIFI_SELECTION
            } else {
                SEARCH_INPUT
            });
            Push
        }
        Event::Address { retry: true, .. } => Retry,
        Event::Address { .. } | Event::WifiResult { cancelled: false } => Browse,
        Event::WifiResult { cancelled: true } => WifiCancelled,
        Event::SearchResult { cancelled } => {
            let Some(state) = state else { return None };
            state.set_mode(BROWSING);
            if cancelled {
                Redraw
            } else {
                Search
            }
        }
        Event::Pump { home: true, .. } => CancelForHome,
        Event::Pump { back: true, .. } => Cancel,
        Event::BeginDownload | Event::Prepare => {
            let Some(state) = state else { return None };
            state.set_mode(DOWNLOADING);
            if matches!(event, Event::BeginDownload) {
                Redraw
            } else {
                ReleaseCaches
            }
        }
        Event::Progress {
            downloaded,
            total,
            now,
        } => {
            if state.is_some_and(|s| s.progress(downloaded, total, now)) {
                Redraw
            } else {
                None
            }
        }
        Event::FreeHeap(bytes) if bytes >= 40_000 => CheckBlock,
        Event::LargestBlock { bytes, post } if bytes >= 20_000 => {
            if post {
                Post
            } else {
                Get
            }
        }
        Event::GetResult(HTTP_ERROR | UNAUTHORIZED) => ReadStatus,
        Event::Finish { result, home } => match result {
            ABORTED if home => Home,
            ABORTED => Cancelled,
            OK => Complete,
            REQUEST_TOO_LARGE => RequestTooLarge,
            _ => DownloadFailed,
        },
        // A failed join may still have enabled the radio.
        Event::Exit { radio_on: true } => DisconnectAndRestart,
        Event::FreeHeap(_)
        | Event::LargestBlock { .. }
        | Event::GetResult(_)
        | Event::Pump { .. }
        | Event::Exit { radio_on: false } => None,
    }
}
