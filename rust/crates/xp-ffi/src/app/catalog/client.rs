#![forbid(unsafe_code)]
//! Host-only bridge for the catalog visit. The row presenter, token store
//! and temporary cover belong to the visit, outside the protocol client.
use super::{browser, Text};
use crate::opds::{
    client::{Client, Failure, Tokens, Transport},
    json::Publication,
    search, Feed,
};

pub trait Visit {
    type Book;
    fn save(&mut self, tokens: &Tokens) -> bool;
    fn install(&mut self, feed: &Feed, account: bool) -> usize;
    fn retain(&self, feed: &Feed, index: usize) -> Option<Self::Book>;
    fn self_href(book: &Self::Book) -> &[u8];
    // The visit owns the inline fallback and the acquisition/cover base.
    fn details(
        book: &mut Self::Book,
        feed: &[u8],
        document: Option<&[u8]>,
        publication: Option<Publication>,
    );
    fn release_fonts(&mut self);
    fn cover<T: Transport>(&mut self, book: &Self::Book, client: &Client<T>) -> Option<Text>;
    fn remove(&mut self, path: &[u8]);
}

pub struct Catalog<'a, T, V> {
    pub client: Client<'a, T>,
    pub visit: V,
    pub rows: Option<Feed>,
}

impl<T: Transport, V: Visit> browser::Client for Catalog<'_, T, V> {
    type Book = V::Book;
    type Error = Failure;
    fn resolve(&self, base: &[u8], path: &[u8]) -> Option<Text> {
        Text::copy(&self.client.http.resolve(base, path).ok()?).ok()
    }
    fn expand(&self, template: &[u8], query: &[u8]) -> Option<Text> {
        let encoded = search::percent_encode(query).ok()?;
        Text::copy(&search::expand(template, &encoded).ok()?).ok()
    }
    fn search_template(&mut self, url: &[u8]) -> Option<Text> {
        Text::copy(&self.client.description(url).ok()?).ok()
    }
    fn release_entries(&mut self) {
        self.rows = None;
    }
    fn fetch(&mut self, url: &[u8]) -> Result<browser::Feed, Failure> {
        self.release_entries();
        self.client.fetch_with(url, |feed| {
            let text = |s: &[u8]| Text::copy(s).map_err(|_| Failure::Allocation);
            let links = browser::Feed {
                pages: [
                    text(&feed.first)?,
                    text(&feed.previous)?,
                    text(&feed.next)?,
                    text(&feed.last)?,
                ],
                template: text(&feed.search_template)?,
                description: text(&feed.search_description)?,
                template_base: Text::default(),
            };
            self.rows = Some(feed);
            Ok(links)
        })
    }
    fn tokens_dirty(&self) -> bool {
        self.client.dirty()
    }
    fn persist_tokens(&mut self) -> bool {
        self.visit.save(&self.client.tokens)
    }
    fn install_rows(&mut self, account: bool) -> usize {
        self.rows
            .as_ref()
            .map_or(0, |rows| self.visit.install(rows, account))
    }
    fn retain_book(&self, index: usize) -> Option<Self::Book> {
        self.visit.retain(self.rows.as_ref()?, index)
    }
    fn release_fonts(&mut self) {
        self.visit.release_fonts()
    }
    fn publication(&mut self, book: &mut Self::Book, feed: &[u8]) {
        let href = V::self_href(book);
        let document = (!href.is_empty())
            .then(|| self.client.http.resolve(feed, href).ok())
            .flatten();
        let publication = document
            .as_deref()
            .and_then(|url| self.client.publication(url).ok());
        V::details(book, feed, document.as_deref(), publication);
    }
    fn load_cover(&mut self, book: &Self::Book) -> Option<Text> {
        self.visit.cover(book, &self.client)
    }
    fn remove_if_present(&mut self, path: &[u8]) {
        self.visit.remove(path)
    }
}
