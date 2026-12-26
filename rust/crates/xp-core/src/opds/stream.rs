#![forbid(unsafe_code)]
//! Consume loans synchronously. Only the XML parser owns unfinished tokens.
use super::Error;
use crate::xml::{Event, Kind, Parser};

#[derive(Default)]
pub(crate) struct Stream {
    parser: Parser,
    failed: Option<Error>,
}

pub(super) fn local(name: &[u8]) -> &[u8] {
    name.splitn(2, |&c| c == b':').last().unwrap_or_default()
}

pub(crate) fn attr<'a>(e: &Event<'a>, key: &[u8], unqualified: bool) -> Option<&'a [u8]> {
    e.fields[1..].chunks_exact(2).find_map(|pair| {
        let name = &e.data[pair[0].range.clone()];
        let name = if unqualified { local(name) } else { name };
        (name == key).then(|| &e.data[pair[1].range.clone()])
    })
}

impl Stream {
    pub fn run(
        &mut self,
        mut input: &[u8],
        last: bool,
        mut visit: impl FnMut(&Event<'_>, &[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        let result = 'input: loop {
            let n = self.parser.feed(input, last);
            input = &input[n..];
            loop {
                let e = self.parser.next();
                match e.kind {
                    Kind::Start | Kind::End | Kind::Text => {
                        if let Err(error) = visit(&e, &e.data[e.fields[0].range.clone()]) {
                            break 'input Err(error);
                        }
                    }
                    Kind::Error if e.error == 1 => break 'input Err(Error::Allocation),
                    Kind::Error | Kind::Stopped => break 'input Err(Error::Invalid),
                    Kind::Done => break 'input Ok(()),
                    Kind::NeedInput if input.is_empty() && !last => break 'input Ok(()),
                    Kind::NeedInput if n == 0 => break 'input Err(Error::Invalid),
                    Kind::NeedInput => continue 'input,
                    _ => {}
                }
            }
        };
        self.failed = result.err();
        result
    }
}
