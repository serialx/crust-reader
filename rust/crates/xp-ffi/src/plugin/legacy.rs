//! Only the released token writer and outbox variable fields emitted raw string bytes.
use crate::json::{Select, Value};
#[cfg(not(crust_shipping))]
use crate::json_slice::View;
use xp_core::json::reader::{self, Error, Kind, StringPolicy, Visitor, MAX_DEPTH};

struct Released {
    select: Select<'static>,
    token: bool,
    depth: usize,
    token_keys: [bool; MAX_DEPTH],
    vars_key: bool,
    key_pos: Option<usize>,
    in_vars: bool,
}

impl Visitor for Released {
    fn begin(&mut self, kind: Kind, start: usize) -> Result<StringPolicy, Error> {
        self.select.begin(kind, start)?;
        let mut allow = false;
        if self.token {
            // saveTokenToFile builds a chain of single-member objects with a string leaf.
            if self.depth == 0 && kind != Kind::Object {
                return Err(Error::Syntax);
            }
            match kind {
                Kind::Key => {
                    let used = &mut self.token_keys[self.depth - 1];
                    if *used {
                        return Err(Error::Syntax);
                    }
                    *used = true;
                    allow = true;
                }
                Kind::String => allow = true,
                Kind::Object | Kind::Null => {}
                _ => return Err(Error::Syntax),
            }
        } else if self.depth == 1 {
            if kind == Kind::Key {
                self.key_pos = Some(0);
            } else {
                self.in_vars = self.vars_key && kind == Kind::Object;
                self.vars_key = false;
            }
        } else if self.depth == 2 && self.in_vars {
            // Event names, timestamps and IDs are generated. Only vars came from callers.
            allow = matches!(kind, Kind::Key | Kind::String);
        }
        if matches!(kind, Kind::Object | Kind::Array) {
            if self.depth == MAX_DEPTH {
                return Err(Error::Depth);
            }
            self.token_keys[self.depth] = false;
            self.depth += 1;
        }
        Ok(StringPolicy {
            raw_controls: allow,
            non_utf8: allow,
            retained: true,
        })
    }
    fn text(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if let Some(pos) = self.key_pos {
            self.key_pos = b"vars"
                .get(pos..)
                .filter(|s| s.starts_with(bytes))
                .map(|_| pos + bytes.len());
        }
        self.select.text(bytes)
    }
    fn end(&mut self, kind: Kind, end: usize) -> Result<(), Error> {
        if matches!(kind, Kind::Object | Kind::Array) {
            self.depth -= 1;
            if self.depth == 1 {
                self.in_vars = false;
            }
        } else if kind == Kind::Key && self.depth == 1 {
            self.vars_key = self.key_pos.take() == Some(4);
        }
        self.select.end(kind, end)
    }
}

pub(super) fn parse(bytes: &[u8], token: bool) -> Result<Value<'_>, Error> {
    if let Ok(root) = Value::parse(bytes, MAX_DEPTH) {
        return Ok(root);
    }
    let mut visitor = Released {
        select: Select::default(),
        token,
        depth: 0,
        token_keys: [false; MAX_DEPTH],
        vars_key: false,
        key_pos: None,
        in_vars: false,
    };
    reader::document(reader::SliceLexer::new(bytes), MAX_DEPTH, &mut visitor)?;
    Ok(Value {
        legacy_strings: true,
        ..Value::from_span(bytes, visitor.select.result)
    })
}

/// # Safety
/// The returned view borrows the caller's token or outbox buffer.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_saved_document(
    data: *const u8,
    len: usize,
    token: bool,
    out: &mut View,
) -> bool {
    if data.is_null() {
        return false;
    }
    let Ok(root) = parse(core::slice::from_raw_parts(data, len), token) else {
        return false;
    };
    *out = View::new(root);
    true
}
