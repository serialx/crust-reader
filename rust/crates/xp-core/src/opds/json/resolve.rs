#![forbid(unsafe_code)]
//! The download resolver prefers any direct EPUB over every other type,
//! regardless of rank. It also accepts unknown types as fallbacks.
use super::*;

#[derive(Default)]
pub struct Resolver {
    sax: Sax,
    state: Indirect,
}

impl Resolver {
    pub fn write(&mut self, input: &[u8]) -> Result<(), Error> {
        self.sax.write(input, &mut self.state)
    }
    pub fn finish(&self) -> Result<bool, Error> {
        self.sax.finish()?;
        if self.state.link || self.state.links || self.state.href.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(self.state.epub)
    }
    pub fn href(&self) -> &[u8] {
        &self.state.href
    }
}

#[derive(Default)]
struct Indirect {
    depth: usize,
    links: bool,
    link: bool,
    key: [u8; 16],
    candidate: Vec<u8>,
    candidate_rank: i8,
    candidate_epub: bool,
    href: Vec<u8>,
    rank: i8,
    epub: bool,
}

impl Events for Indirect {
    fn open(&mut self, object: bool) {
        self.depth += 1;
        if object {
            if self.links && !self.link && self.depth == 3 {
                self.link = true;
                self.candidate.clear();
                self.candidate_rank = -1;
                self.candidate_epub = false;
            }
            self.key[0] = 0;
        } else if self.depth == 2 && cstr(&self.key) == b"links" {
            self.links = true;
        }
    }

    fn close(&mut self, object: bool) -> Result<(), Error> {
        if object && self.link && self.depth == 3 {
            self.link = false;
            if !self.candidate.is_empty()
                && self.candidate_rank >= 0
                && (self.href.is_empty()
                    || (self.candidate_epub, self.candidate_rank) > (self.epub, self.rank))
            {
                core::mem::swap(&mut self.href, &mut self.candidate);
                self.rank = self.candidate_rank;
                self.epub = self.candidate_epub;
            }
        } else if !object && self.depth == 2 {
            self.links = false;
        }
        self.depth = self.depth.saturating_sub(1);
        self.key[0] = 0;
        Ok(())
    }

    fn token(&mut self, kind: Token, bytes: &[u8]) -> Result<(), Error> {
        if kind == Token::Key {
            set(&mut self.key, bytes);
        } else if kind == Token::String && self.link {
            match (self.depth, cstr(&self.key)) {
                (3, b"href") => assign(&mut self.candidate, bytes, MAX_HREF)?,
                (3, b"type") => self.candidate_epub |= cstr(bytes) == links::EPUB,
                (3 | 4, b"rel") => {
                    self.candidate_rank = self.candidate_rank.max(acquisition_rank(cstr(bytes)))
                }
                _ => {}
            }
        }
        Ok(())
    }
}
