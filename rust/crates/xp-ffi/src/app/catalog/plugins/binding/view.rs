#![forbid(unsafe_code)]
//! Decide row contents and activation from the same catalog snapshot.
//! The presenter resolves translations and copies visible text before transfer.
use super::*;
use xp_core::i18n::ids::*;
use xp_ui::catalog::state::*;

#[derive(Debug, PartialEq)]
pub(super) enum Label<'a> {
    Key(u16),
    Literal(&'a [u8]),
    Version(&'a [u8]),
    Events(u8, &'a [u8]),
    #[cfg_attr(not(test), allow(dead_code))] // Only the host heading builds it.
    Search(&'a [u8]),
}
use Label::*;

#[derive(Debug, PartialEq)]
pub(super) struct Row<'a> {
    pub label: Label<'a>,
    pub subtitle: Option<Label<'a>>,
    pub value: Option<Label<'a>>,
}

fn text_if_present(s: &[u8]) -> Option<Label<'_>> {
    (!s.is_empty()).then_some(Literal(s))
}

fn previous(s: &State) -> bool {
    s.mode == BROWSING && s.plugin_flags & XML == 0 && s.page > 1
}

fn next(s: &State) -> bool {
    s.mode == BROWSING && s.plugin_flags & (XML | MORE) == MORE
}

impl<C: Hal> Binding<'_, C> {
    // Like prepareRows, add a page suffix only to the browsing title.
    // The device builds the heading and footer from the View copies.
    #[cfg(test)]
    pub(super) fn heading<'a>(&'a self, visit: &'a Plugins, s: &State) -> (Label<'a>, Option<i32>) {
        let page = (s.mode == BROWSING && s.page > 1).then_some(s.page);
        if matches!(s.mode, LIST_PICKER | BROWSING) && !visit.query.is_empty() {
            return (Search(visit.query.bytes()), page);
        }
        if s.mode == BROWSING {
            if let Some(list) = usize::try_from(s.current_list)
                .ok()
                .and_then(|i| self.doc.as_ref()?.lists.get(i))
            {
                return (Literal(&list.title), page);
            }
        }
        let title = self
            .active
            .and_then(|i| self.entries.get(i))
            .map_or(Key(STR_PLUGINS), |entry| Literal(&entry.title));
        (title, page)
    }

    pub(super) fn count(&self, visit: &Plugins, s: &State) -> usize {
        match s.mode {
            PLUGIN_PICKER => self.entries.len() + usize::from(visit.prompt),
            LIST_PICKER => self.doc.as_ref().map_or(0, |d| d.lists.len()),
            BROWSING => self.rows.len() + usize::from(previous(s)) + usize::from(next(s)),
            _ => 0,
        }
    }

    pub(super) fn row(&self, visit: &Plugins, s: &State, index: usize) -> Option<Row<'_>> {
        if index >= self.count(visit, s) {
            return None;
        }
        let (label, subtitle, value) = match s.mode {
            PLUGIN_PICKER if visit.prompt && index == 0 => (
                Key(STR_PLUGIN_HUB),
                Some(Key(STR_PLUGIN_HUB_DESCRIPTION)),
                Some(Literal(b">")),
            ),
            PLUGIN_PICKER => {
                let e = &self.entries[index - usize::from(visit.prompt)];
                let subtitle = if e.kind == 0 {
                    Some(Key(STR_PLUGIN_WEB_ONLY))
                } else if e.events != 0 {
                    Some(Events(e.events, &e.description))
                } else {
                    text_if_present(&e.description)
                };
                (Literal(&e.title), subtitle, text_if_present(&e.version))
            }
            LIST_PICKER => (Literal(&self.doc.as_ref()?.lists[index].title), None, None),
            BROWSING if previous(s) && index == 0 => {
                (Key(STR_PREV_PAGE), None, Some(Literal(b"<")))
            }
            BROWSING => {
                let i = index - usize::from(previous(s));
                if i == self.rows.len() {
                    (Key(STR_NEXT_PAGE), None, Some(Literal(b">")))
                } else {
                    let item = &self.rows[i];
                    let [title, author, _, _, version, _] = &item.row.fields;
                    let status = match item.status {
                        _ if item.directory => Some(Literal(b">")),
                        Badge::Available => Some(Version(version)),
                        Badge::Installed => Some(Key(STR_INSTALLED)),
                        Badge::Update => Some(Key(STR_UPDATE_AVAILABLE)),
                        Badge::None => None,
                    };
                    (Literal(title), text_if_present(author), status)
                }
            }
            _ => return None,
        };
        Some(Row {
            label,
            subtitle,
            value,
        })
    }

    pub(super) fn has_details(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            !d.xml && (!d.fields[4].is_empty() || d.details[1..=3].iter().any(|f| !f.is_empty()))
        })
    }

    // Logical Back, Confirm, Up and Down. The shared popup owns its own labels.
    #[cfg(test)]
    pub(super) fn footer(&self, visit: &Plugins, s: &State) -> Option<[Option<u16>; 4]> {
        if s.popup != 0 {
            return None;
        }
        let mut labels = [Some(STR_BACK), None, None, None];
        match s.mode {
            PLUGIN_PICKER | LIST_PICKER | BROWSING => {
                let count = self.count(visit, s);
                let selected = usize::try_from(s.list.selected)
                    .ok()
                    .and_then(|i| i.checked_sub(usize::from(previous(s))))
                    .and_then(|i| self.rows.get(i));
                labels[1] = match selected {
                    _ if count == 0 => None,
                    _ if s.mode != BROWSING => Some(STR_OPEN),
                    Some(item) if item.directory => Some(STR_OPEN),
                    Some(_) if self.has_details() => Some(STR_DETAILS),
                    _ => Some(STR_FETCH),
                };
                if count > 1 {
                    labels[2] = Some(STR_DIR_UP);
                    labels[3] = Some(STR_DIR_DOWN);
                }
                if s.mode == BROWSING
                    && s.list.selected == 0
                    && self.doc.as_ref().is_some_and(|d| {
                        !d.xml && (!d.search.url.is_empty() || !d.search.body.is_empty())
                    })
                {
                    labels[2] = Some(STR_SEARCH);
                }
            }
            NO_TOKEN if s.plugin_flags & DEVICE_CODE != 0 => labels[1] = Some(STR_PLUGIN_SIGN_IN),
            NO_TOKEN | ERROR => labels[1] = Some(STR_RETRY),
            DOWNLOADING => labels[0] = Some(STR_CANCEL),
            _ => {}
        }
        Some(labels)
    }

    pub(super) fn activate(&self, visit: &mut Plugins, s: &mut State, row: i32) -> Action {
        let Ok(index) = usize::try_from(row) else {
            return Action::Stay;
        };
        if s.popup != 0 || index >= self.count(visit, s) {
            return Action::Stay;
        }
        match s.mode {
            PLUGIN_PICKER => {
                let action = visit.pick(self, index);
                if action == Action::HubMenu {
                    s.popup = 1;
                }
                action
            }
            LIST_PICKER => Action::List(index),
            BROWSING => {
                let Ok(item) = usize::try_from(s.item(row, self.rows.len() as i32)) else {
                    return Action::Fetch(s.page);
                };
                let Some(entry) = self.rows.get(item) else {
                    return Action::Fetch(s.page);
                };
                if entry.directory {
                    let Ok(path) = Text::copy(&entry.row.fields[3]) else {
                        return Action::Memory;
                    };
                    visit.directory(s, path)
                } else if self.has_details() {
                    Action::Details(item)
                } else {
                    Action::Download(item)
                }
            }
            _ => Action::Stay,
        }
    }
}
