#![forbid(unsafe_code)]
use super::super::alloc::vec::Vec;
use super::*;
use core::mem;
use xp_ui::catalog::network::{self, Command, Event};

#[derive(Default)]
struct Location {
    path: Text,
    query: Text,
}

#[derive(Default)]
pub struct Feed {
    pub pages: [Text; 4],
    pub template: Text,
    pub description: Text,
    pub template_base: Text,
}

impl Feed {
    fn filter_pages(&mut self) {
        for (outer, inner) in [(0, 1), (3, 2)] {
            if self.pages[inner].is_empty()
                || self.pages[outer].bytes() == self.pages[inner].bytes()
            {
                self.pages[outer].clear()
            }
        }
    }
    pub fn mask(&self) -> u8 {
        self.pages
            .iter()
            .enumerate()
            .fold(0, |m, (i, p)| m | (u8::from(!p.is_empty()) << i))
    }
}

// One retained SDK client, transport and entry vector. Return owned links,
// never a reference into entries being released for the next TLS request.
pub trait Client {
    type Book;
    type Error;
    fn resolve(&self, base: &[u8], path: &[u8]) -> Option<Text>;
    fn expand(&self, template: &[u8], query: &[u8]) -> Option<Text>;
    fn search_template(&mut self, url: &[u8]) -> Option<Text>;
    fn release_entries(&mut self);
    fn fetch(&mut self, url: &[u8]) -> Result<Feed, Self::Error>;
    fn tokens_dirty(&self) -> bool;
    fn persist_tokens(&mut self) -> bool;
    fn install_rows(&mut self, include_account: bool) -> usize;
    fn retain_book(&self, index: usize) -> Option<Self::Book>;
    fn release_fonts(&mut self);
    fn publication(&mut self, book: &mut Self::Book, feed: &[u8]);
    fn load_cover(&mut self, book: &Self::Book) -> Option<Text>;
    fn remove_if_present(&mut self, path: &[u8]);
}

#[derive(Debug, PartialEq)]
pub enum Route {
    Browse,
    Home,
    Redraw,
    Failed,
    Stay,
}

pub struct Browser<C: Client> {
    pub client: C,
    server: Text,
    current: Location,
    history: Vec<Location>,
    pub feed: Feed,
    details: Option<C::Book>,
    cover: Option<Text>,
}

impl<C: Client> Browser<C> {
    pub fn new(client: C, server: Text) -> Self {
        Self {
            client,
            server,
            current: Location::default(),
            history: Vec::new(),
            feed: Feed::default(),
            details: None,
            cover: None,
        }
    }
    pub fn query(&self) -> &[u8] {
        self.current.query.bytes()
    }
    fn url(&self) -> Option<Text> {
        self.client
            .resolve(self.server.bytes(), self.current.path.bytes())
    }

    pub fn browse<R: Copy + Eq>(
        &mut self,
        model: &mut impl row_presenter::Lock<State, Hits, R>,
    ) -> Result<bool, C::Error> {
        model.with(|m| m.changed());
        self.client.release_entries();
        model.with(|m| {
            m.state.select(0, true);
            m.state.set_mode(LOADING);
        });
        let Some(url) = (!self.server.is_empty()).then(|| self.url()).flatten() else {
            model.with(|m| m.state.set_mode(ERROR));
            return Ok(false);
        };
        let result = self.client.fetch(url.bytes());
        if self.client.tokens_dirty() {
            // Cache failure is diagnostic only, even on a failed handshake.
            let _ = self.client.persist_tokens();
        }
        let mut feed = result.inspect_err(|_| model.with(|m| m.state.set_mode(ERROR)))?;
        feed.filter_pages();
        feed.template_base.clear();
        self.feed = feed;
        model.with(|m| m.state.select(0, true));
        let rows = self.client.install_rows(self.history.is_empty());
        model.with(|m| m.state.set_mode(if rows == 0 { ERROR } else { BROWSING }));
        Ok(rows != 0)
    }

    fn visit(&mut self, path: Text, query: Text) -> Route {
        if self.history.try_reserve(1).is_err() {
            return Route::Failed;
        }
        self.history
            .push(mem::replace(&mut self.current, Location { path, query }));
        Route::Browse
    }

    pub fn follow(&mut self, href: &[u8]) -> Route {
        let Some(path) = self
            .url()
            .and_then(|url| self.client.resolve(url.bytes(), href))
        else {
            return Route::Failed;
        };
        let paging = !href.is_empty() && self.feed.pages.iter().any(|p| p.bytes() == href);
        let Ok(query) = Text::copy(if paging { self.query() } else { &[] }) else {
            return Route::Failed;
        };
        self.visit(path, query)
    }
    pub fn page(&mut self, index: usize) -> Route {
        let Some(href) = self.feed.pages.get(index).filter(|h| !h.is_empty()) else {
            return Route::Stay;
        };
        let Ok(copy) = Text::copy(href.bytes()) else {
            return Route::Failed;
        };
        self.follow(copy.bytes())
    }
    pub fn search(&mut self, state: &mut State, result: Option<&[u8]>) -> Route {
        if network::next(
            Some(state),
            Event::SearchResult {
                cancelled: result.is_none(),
            },
        ) != Command::Search
        {
            return Route::Redraw;
        }
        let Some(query) = result.filter(|s| !s.is_empty()) else {
            return Route::Redraw;
        };
        state.set_mode(LOADING);
        if self.feed.template.is_empty() {
            if self.feed.description.is_empty() {
                return Route::Failed;
            }
            let Some(base) = self.url().and_then(|u| {
                self.client
                    .resolve(u.bytes(), self.feed.description.bytes())
            }) else {
                return Route::Failed;
            };
            let Some(template) = self.client.search_template(base.bytes()) else {
                return Route::Failed;
            };
            self.feed.template = template;
            self.feed.template_base = base;
        }
        // Resolving a raw template would escape the braces.
        let Some(expanded) = self.client.expand(self.feed.template.bytes(), query) else {
            return Route::Failed;
        };
        let base;
        let origin = if self.feed.template_base.is_empty() {
            let Some(url) = self.url() else {
                return Route::Failed;
            };
            base = url;
            base.bytes()
        } else {
            self.feed.template_base.bytes()
        };
        let Some(path) = self.client.resolve(origin, expanded.bytes()) else {
            return Route::Failed;
        };
        let Ok(query) = Text::copy(query) else {
            return Route::Failed;
        };
        self.visit(path, query)
    }
    pub fn back(&mut self, held_home: bool) -> Route {
        if !held_home {
            if let Some(previous) = self.history.pop() {
                self.current = previous;
                return Route::Browse;
            }
        }
        Route::Home
    }

    // DetailsActivity::onExit transfers the existing file to detached X3
    // rows when sleep still needs it. The parent then sees an empty path.
    pub fn take_sleep_cover(&mut self) -> Option<Text> {
        self.cover.take()
    }
    fn cleanup(&mut self) {
        if let Some(path) = self.cover.take() {
            self.client.remove_if_present(path.bytes())
        }
    }
    pub fn details<R: Copy + Eq>(
        &mut self,
        model: &mut impl row_presenter::Lock<State, Hits, R>,
        index: usize,
        push: impl FnOnce(&C::Book, Option<&Text>) -> bool,
    ) -> Route {
        if self.details.is_some() {
            return Route::Stay;
        }
        let Some(mut book) = self.client.retain_book(index) else {
            return Route::Stay;
        };
        let Some(feed) = self.url() else {
            return Route::Failed;
        };
        model.with(|m| {
            m.state.set_mode(LOADING);
            m.changed();
        });
        self.client.release_entries();
        self.client.release_fonts();
        self.client.publication(&mut book, feed.bytes());
        self.cleanup();
        self.cover = self.client.load_cover(&book);
        if !push(&book, self.cover.as_ref()) {
            self.cleanup();
            model.with(|m| {
                m.state.set_mode(ERROR);
                m.changed();
            });
            return Route::Failed;
        }
        self.details = Some(book);
        Route::Stay
    }
    pub fn returned(&mut self, cancelled: bool) -> Return<C::Book> {
        let Some(book) = self.details.take() else {
            return Return::Stay;
        };
        self.cleanup();
        if cancelled {
            Return::Reload
        } else {
            Return::Acquire(book)
        }
    }
    pub fn exit(&mut self) {
        self.client.release_entries();
        self.history.clear();
        self.cleanup();
    }
}
