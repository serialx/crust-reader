//! Host preparation for the plugin visit. The application still launches C++.
use super::*;
pub use device_code::{Challenge, Failure as AuthFailure, Outcome};
use device_code::{Failure, Paths};
use xp_core::json::reader::MAX_DEPTH;
use xp_ui::catalog::state::page_template;

#[cfg(not(feature = "app-test"))]
pub mod device;
mod manifest;
mod template;
#[cfg(test)]
mod tests;
pub use manifest::*;
pub use template::*;

pub type Bytes = Vec<u8>;
pub type Fields = Vec<(Bytes, Bytes)>;
pub const WIRE: usize = 16384;
pub const RESPONSE: &[u8] = b"/.pcat_tmp.json";
pub const REFUSED: i32 = -2;
pub const API: usize = 48 * 1024;

pub fn join(parts: &[&[u8]]) -> Option<Bytes> {
    let mut out = Bytes::new();
    out.try_reserve_exact(parts.iter().map(|p| p.len()).sum())
        .ok()?;
    for p in parts {
        out.extend_from_slice(p)
    }
    Some(out)
}

/// The plugin path check; None when its scratch cannot be allocated.
fn allowed(path: &[u8]) -> Option<bool> {
    if !unsafe { xp_plugin_path_candidate(path.as_ptr(), path.len()) } {
        return Some(false);
    }
    let path = c_prefix(path);
    let mut scratch = Bytes::new();
    scratch.try_reserve_exact(path.len() + 1).ok()?;
    scratch.resize(path.len() + 1, 0);
    // The FAT check borrows separate, fully initialized scratch.
    Some(!unsafe { xp_sensitive_path(path.as_ptr(), path.len(), scratch.as_mut_ptr()) })
}
impl ContextVars<'_> {
    /// The plugin path check; a path refused for lack of memory is noted.
    pub fn allowed(&self, path: &[u8]) -> bool {
        self.reserve(allowed(path).ok_or(())).unwrap_or(false)
    }
}

pub fn origin(url: &[u8]) -> &[u8] {
    let Some(i) = url.windows(3).position(|s| s == b"://") else {
        return b"";
    };
    &url[..url[i + 3..]
        .iter()
        .position(|v| b"/?#".contains(v))
        .map_or(url.len(), |n| n + i + 3)]
}

pub fn rooted(url: &[u8]) -> bool {
    url.starts_with(b"/") && !url.starts_with(b"//")
}

pub struct Identity<'a> {
    pub family: &'a [u8],
    pub version: &'a [u8],
    pub capabilities: &'a [u8],
    pub api: i32,
}

#[derive(Default)]
pub struct Navigation {
    pub list: Option<usize>,
    pub query: Bytes,
    pub page: i32,
    pub xml_path: Bytes,
}

#[derive(Default)]
pub struct Credentials {
    pub token: Bytes,
    pub config: Fields,
}

#[derive(Default)]
pub struct Spec {
    pub url: Bytes,
    pub body: Bytes,
    pub headers: Fields,
    pub method: Bytes,
}

pub struct RequestBytes {
    pub spec: Spec,
    pub basic: Option<(Bytes, Bytes)>,
}

// The physical leaf owns begin/connect, escaping the raw URL once, TLS,
// redirects and the response sink. Every operation borrows this same client.
pub trait Client {
    fn request(&mut self, request: &Spec, limit: usize, file: Option<&[u8]>) -> (i32, Bytes);
}

impl Document {
    pub fn index(&mut self, vars: &ContextVars, io: &mut impl Client) -> Result<usize, i32> {
        let request = self.expand(vars, &self.index, None, None).ok_or(REFUSED)?;
        let (status, body) = io.request(&request, WIRE, None);
        if !(200..300).contains(&status) || body.len() > WIRE {
            return Err(status);
        }
        self.update_lists(&body, &request.url, vars).ok_or(status)
    }

    pub fn browse(&self, vars: &mut ContextVars, io: &mut impl Client) -> i32 {
        if self.xml {
            if self.item.is_empty() {
                return REFUSED;
            }
            if vars.nav.xml_path.is_empty() {
                let Some(path) =
                    self.variables(vars, None)
                        .expand(b"", &self.browse.url, false, WIRE, None)
                else {
                    return REFUSED;
                };
                vars.nav.xml_path = path;
            }
        }
        let (prefix, url, body) = self.active(&vars.nav);
        let source = if self.xml {
            (&vars.nav.xml_path[..], &self.browse.body[..])
        } else {
            (url, body)
        };
        let Some(req) =
            self.variables(vars, None)
                .build(&self.browse, prefix, source, None, false, None)
        else {
            return REFUSED;
        };
        io.request(&req.spec, 1024 * 1024, Some(RESPONSE)).0
    }

    pub fn begin(
        &self,
        vars: &ContextVars,
        io: &mut impl Client,
        now: impl FnMut() -> u32,
    ) -> Result<(Challenge, u32), Failure> {
        let req = self
            .expand(vars, &self.auth, None, None)
            .ok_or(Failure::Refused)?;
        let (status, body) = io.request(&req, API, None);
        if body.len() > API {
            return Err(Failure::Authentication);
        }
        Challenge::begin(&self.paths, Ok((status, &body)), now)
    }

    pub fn poll<C: Client>(
        &self,
        vars: &ContextVars,
        challenge: &mut Challenge,
        io: &mut C,
        now: impl FnMut() -> u32,
        publish: impl FnOnce(u32),
        save: impl FnOnce(&mut C, &[u8]) -> bool,
    ) -> Result<Outcome, Failure> {
        publish(challenge.schedule(now)?);
        let req = self
            .expand(vars, &self.poll, None, Some(&challenge.device))
            .ok_or(Failure::Refused)?;
        let (status, body) = io.request(&req, API, None);
        let status = if body.len() > API { -1 } else { status };
        challenge.receive(&self.paths, Ok((status, &body)), |token| save(io, token))
    }
}

mod credentials;
pub use credentials::FilesIo;

mod discovery;
pub use discovery::*;

pub fn answer(body: &[u8], path: &[u8]) -> Option<Bytes> {
    let value = resolve(Value::parse(body, MAX_DEPTH).ok()?, path);
    device_code::variant(value).ok()
}
