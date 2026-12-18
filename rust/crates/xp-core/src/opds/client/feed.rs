use super::super::{atom::Atom, Consumer, Format, Sniffer};
use super::*;

// Reserve before constructing a backend. Keep the callback context small
// even when a feed starts during TLS. CL12 must also place the constructors
// directly in the reserved slot before enabling this on the device.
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
        // Keep the move out of the TLS/handshake frame.
        match parser.pop().unwrap() {
            Self::Atom(parser) => parser.into_feed(),
            Self::Json(parser) => parser.into_feed(),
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
            self.parser.try_reserve_exact(1)?;
            self.parser.push(match format {
                Format::Atom => Parser::Atom(Atom::new(blocks)?),
                Format::Json => Parser::Json(json::FeedParser::new(blocks(), blocks, primary)?),
            });
        }
        self.parser[0].consumer().write(data)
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
