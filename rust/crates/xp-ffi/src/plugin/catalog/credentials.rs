//! The Rust catalog borrows its file store and client for one step. The native
//! callback table is only needed by the legacy host entry in drain.rs.
#![forbid(unsafe_code)]
use super::*;
use alloc::string::ToString;

pub trait FilesIo {
    fn read(&mut self, path: &[u8], limit: usize) -> Option<Bytes>;
    fn write(&mut self, path: &[u8], data: &[u8]) -> bool;
    /// Note an allocation failure of a file step (ContextVars::memory for
    /// the HAL); the step still returns its failure value.
    fn memory(&self) {}
    /// `memory` was called since the binding last took the note.
    fn out_of_memory(&self) -> bool {
        false
    }
}

// Match Files::allowed, including the full candidate and the FAT prefix.
// Release the temporary scratch before starting any file operation.
fn permitted(name: &[u8]) -> bool {
    if !plugin_path_candidate(name) {
        return false;
    }
    let path = c_prefix(name);
    let mut scratch = alloc::vec![0; path.len() + 1];
    !sensitive(path, &mut scratch)
}

fn read(io: &mut impl FilesIo, name: &[u8]) -> Option<Bytes> {
    if !permitted(name) {
        return None;
    }
    io.read(name, 2048).filter(|s| s.len() <= 2048)
}

// Share the string decoder between field names, values and tokens.
#[inline(never)]
fn append_text(out: &mut Bytes, value: Value<'_>) {
    let _ = value.cstring(|s| out.extend_from_slice(s));
}

fn append(out: &mut Bytes, value: Value<'_>) {
    if let Some(number) = value.integer() {
        *out = number.to_string().into_bytes();
    } else {
        append_text(out, value);
    }
}

// Keep field initialization out of the catalog iterator loop.
#[inline(never)]
fn config_field(pairs: &mut Fields, key: Value<'_>, item: Value<'_>) {
    let (k, v) = pairs.push_mut(Default::default());
    append_text(k, key);
    append(v, item);
}

fn config(io: &mut impl FilesIo, name: &[u8], pairs: &mut Fields) {
    pairs.clear();
    let Some(raw) = read(io, name) else { return };
    if let Ok(value) = Value::parse(&raw, MAX_DEPTH) {
        pairs.reserve(value.count_entries());
        for (key, item) in value.legacy_pairs() {
            config_field(pairs, key, item);
        }
    }
}

impl Document {
    fn store(&self, io: &mut impl FilesIo, name: &[u8], value: &[u8]) -> bool {
        if !permitted(name) {
            return false;
        }
        match token_document(&self.token_path, value) {
            Ok(bytes) => io.write(name, &bytes),
            Err(TokenSave::Memory) => {
                io.memory();
                false
            }
            Err(_) => false,
        }
    }

    pub fn save<C: FilesIo>(&self, io: &mut C, value: &[u8]) -> bool {
        let Some(name) = join(&[&self.token_file]) else {
            io.memory();
            return false;
        };
        self.store(io, &name, value)
    }

    // Keep the request and response off the token load and save stacks.
    #[inline(never)]
    fn mint(&self, vars: &ContextVars, io: &mut impl Client) -> Result<Bytes, i32> {
        let request = self.expand(vars, &self.auth, None, None).ok_or(REFUSED)?;
        let (status, body) = io.request(&request, 8192, None);
        let mut minted = Bytes::new();
        if (200..300).contains(&status) && body.len() <= 8192 {
            if let Ok(doc) = Value::parse(&body, MAX_DEPTH) {
                append(&mut minted, resolve(doc, &self.grant_path));
            }
        }
        drop(request);
        drop(body);
        Ok(minted)
    }

    pub fn authorize<C: Client + FilesIo>(
        &self,
        vars: &mut ContextVars,
        io: &mut C,
        previous: Option<i32>,
    ) -> Result<(), i32> {
        let config_file = vars.join(&[&self.config_file]).ok_or(-1)?;
        let file = vars.join(&[&self.token_file]).ok_or(-1)?;
        let failure = previous.unwrap_or(-1);
        if previous.is_none() {
            config(io, &config_file, &mut vars.credentials.config);
            let token = &mut vars.credentials.token;
            token.clear();
            if file.is_empty() {
                return Ok(());
            }
            if let Some(raw) = read(io, &file) {
                if let Ok(doc) = legacy::parse(&raw, true) {
                    append(token, resolve(doc, &self.token_path));
                    if !token.is_empty() {
                        return Ok(());
                    }
                }
            }
        } else if !matches!(failure, 401 | 403) {
            return Err(failure);
        }
        if !self.password {
            return Err(failure);
        }
        // A missed initial token still reloads config before expanding the grant.
        config(io, &config_file, &mut vars.credentials.config);
        if io.out_of_memory() || vars.memory.get() {
            return Err(failure);
        }
        let minted = self.mint(vars, io)?;
        if minted.is_empty() || !self.store(io, &file, &minted) {
            return Err(failure);
        }
        vars.credentials.token = minted;
        Ok(())
    }
}
