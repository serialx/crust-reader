#![allow(unsafe_code)]
use super::super::{atom::Atom, Consumer, Format, Sniffer};
use super::*;

// Reserve one backend before sampling the block limit for its entries.
// Construction still returns by value. Check placement on the final device link.
enum Parser {
    Atom(Atom),
    Json(json::FeedParser),
}

impl Parser {
    fn consumer(&mut self) -> &mut dyn Consumer {
        match self {
            Self::Atom(parser) => parser,
            Self::Json(parser) => parser,
        }
    }
    #[inline(never)]
    fn into_feed(mut parser: Vec<Self>) -> Feed {
        // Leave the parser in its heap slot while transferring the feed.
        match &mut parser[0] {
            Self::Atom(parser) => parser.take_feed(),
            Self::Json(parser) => parser.take_feed(),
        }
    }
}

#[derive(Default)]
struct Stream {
    sniffer: Sniffer,
    parser: Vec<Parser>,
}

impl Stream {
    fn write(&mut self, bytes: &[u8], blocks: fn() -> Blocks, primary: &[u8]) -> Result<(), Error> {
        // OpdsFeedParser::error is true until the first deciding byte.
        let (format, data) = self.sniffer.select(bytes).ok_or(Error::Invalid)?;
        if self.parser.is_empty() {
            self.begin(format, blocks, primary)?;
        }
        self.parser[0].consumer().write(data)
    }
    // Out of line: the by-value construction must not stay in the sink frame
    // under every later parse call on the HTTP read stack.
    #[inline(never)]
    fn begin(
        &mut self,
        format: Format,
        blocks: fn() -> Blocks,
        primary: &[u8],
    ) -> Result<(), Error> {
        debug_assert!(self.parser.is_empty());
        self.parser.try_reserve_exact(1)?;
        // Allocate the feed first, then build the parser in its reserved slot
        // instead of moving a stack copy into it.
        let feed = Feed::new(blocks())?;
        let slot = &mut self.parser.spare_capacity_mut()[0];
        match format {
            Format::Atom => slot.write(Parser::Atom(Atom::with_feed(feed, blocks))),
            Format::Json => slot.write(Parser::Json(json::FeedParser::with_feed(
                feed, blocks, primary,
            ))),
        };
        // SAFETY: slot 0 of the reserved capacity was initialized above.
        unsafe { self.parser.set_len(1) };
        Ok(())
    }
}

impl<T: Transport> Client<'_, T> {
    pub fn fetch(&mut self, url: &[u8]) -> Result<Feed, Failure> {
        self.fetch_with(url, Ok)
    }
    pub fn fetch_with<R>(
        &mut self,
        url: &[u8],
        install: impl FnOnce(Feed) -> Result<R, Failure>,
    ) -> Result<R, Failure> {
        self.attempt(|client| client.fetch_inner(url).and_then(install))
    }
    fn fetch_inner(&mut self, url: &[u8]) -> Result<Feed, Failure> {
        if !self.basic
            && self.tokens.access.is_empty()
            && !self.server.username.is_empty()
            && !self.server.password.is_empty()
            && self.http.same_origin(self.server.url, url)
        {
            self.basic = true;
        }
        for attempt in 0..=2 {
            let mut stream = Stream::default();
            let mut parsed = Ok(());
            let language = self.server.primary();
            let blocks = self.http.blocks();
            let response = self
                .get(url, Resource::Feed, |bytes| {
                    parsed = stream.write(bytes, blocks, language);
                    parsed.is_ok()
                })
                .map_err(|error| match error {
                    Error::Allocation => Failure::Allocation,
                    Error::Invalid => Failure::FetchFailed,
                })?;
            if parsed.is_ok() {
                parsed = stream
                    .parser
                    .first_mut()
                    .ok_or(Error::Invalid)
                    .and_then(|p| p.consumer().finish());
            }
            if parsed == Err(Error::Allocation) {
                return Err(Failure::Allocation);
            }
            if !response.ok && response.status == 401 {
                if !response.redirected && self.unauthorized(url, attempt)? {
                    drop(stream);
                    self.http.phase(Phase::Retrying);
                    continue;
                }
                return Err(if self.missing {
                    Failure::CredentialsMissing
                } else {
                    Failure::AuthFailed
                });
            }
            if parsed.is_err() {
                return Err(Failure::ParseFailed);
            }
            if !response.ok {
                return Err(Failure::FetchFailed);
            }
            return Ok(Parser::into_feed(stream.parser));
        }
        unreachable!("the third 401 cannot advance")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_rows_survive_backend_release() {
        let inputs = [
            (
                b"<feed>".as_slice(),
                br#"<entry><title>Books</title><link type="application/atom+xml" href="/books"/></entry>"#.as_slice(),
                b"</feed>".as_slice(),
            ),
            (
                br#"{"navigation":["#,
                br#"{"title":"Books","href":"/books"}"#,
                b"]}",
            ),
        ];
        for (start, row, end) in inputs {
            let mut stream = Stream::default();
            let low = || Blocks {
                internal: 4096,
                psram: 0,
            };
            assert_eq!(stream.write(start, low, b""), Err(Error::Allocation));
            assert!(stream.parser.is_empty());

            let mut stream = Stream::default();
            let mut write = |bytes: &[u8]| stream.write(bytes, || Blocks::HOST, b"").unwrap();
            write(start);
            for i in 0..128 {
                if i > 0 && start.starts_with(b"{") {
                    write(b",");
                }
                write(row);
            }
            write(end);
            let parser = stream.parser[0].consumer();
            parser.finish().unwrap();
            let entries = parser.feed().entries.as_ptr();
            let feed = Parser::into_feed(stream.parser);
            assert_eq!(feed.entries.as_ptr(), entries);
            assert_eq!(feed.entries.len(), 62);
            assert_eq!(feed.omitted, 66);
            for entry in feed.entries {
                assert_eq!(feed.arena.get(entry.title), b"Books");
                assert_eq!(feed.arena.get(entry.href), b"/books");
            }
        }
    }
}
