#![forbid(unsafe_code)]
//! Interactive plugin login. The visit owns the challenge between requests.
//! No network, storage or model borrow survives a response.
use super::{resolve, Cow, Kind, Value, Vec};
use xp_core::json::reader::MAX_DEPTH;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Refused,
    Authentication,
    Allocation,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    StartBrowse,
}

pub struct Paths {
    user: Cow<'static, [u8]>,
    verify: Cow<'static, [u8]>,
    device: Cow<'static, [u8]>,
    interval: Cow<'static, [u8]>,
    expires: Cow<'static, [u8]>,
    token: Cow<'static, [u8]>,
    error: Cow<'static, [u8]>,
}

impl Paths {
    pub fn read(auth: Value<'_>) -> Result<Self, Failure> {
        let path = |key: &[u8], default: &'static [u8]| {
            let value = auth.member(key);
            if value.kind == Kind::String {
                variant(value).map(Cow::Owned)
            } else {
                Ok(Cow::Borrowed(default))
            }
        };
        Ok(Self {
            user: path(b"code_path", b"user_code")?,
            verify: path(b"verify_url_path", b"verification_uri")?,
            device: path(b"device_code_path", b"device_code")?,
            interval: path(b"interval_path", b"interval")?,
            expires: path(b"expires_path", b"expires_in")?,
            token: path(b"token_path", b"access_token")?,
            error: path(b"error_path", b"error")?,
        })
    }
}

// Match pluginhttp::variantToString, including signed integers and -0.
pub(super) fn variant(value: Value<'_>) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    if value.kind == Kind::String {
        let mut failed = false;
        value
            .cstring(|part| {
                if bytes.try_reserve(part.len()).is_err() {
                    failed = true;
                } else {
                    bytes.extend_from_slice(part);
                }
            })
            .map_err(|_| Failure::Authentication)?;
        if failed {
            return Err(Failure::Allocation);
        }
    } else if let Some(n) = value.integer() {
        let mut buf = [0; 32];
        let digits = xp_core::json::number::integer(n.unsigned_abs(), &mut buf);
        bytes
            .try_reserve_exact(digits.len() + usize::from(n < 0))
            .map_err(|_| Failure::Allocation)?;
        if n < 0 {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(digits);
    }
    Ok(bytes)
}

pub struct Challenge {
    pub user: Vec<u8>,
    pub verify: Vec<u8>,
    pub device: Vec<u8>,
    interval: u32,
    deadline: u32,
}

impl Challenge {
    pub fn begin(
        paths: &Paths,
        response: Result<(i32, &[u8]), Failure>,
        mut now: impl FnMut() -> u32,
    ) -> Result<(Self, u32), Failure> {
        let (status, bytes) = response?;
        if !(200..300).contains(&status) {
            return Err(Failure::Authentication);
        }
        let root = Value::parse(bytes, MAX_DEPTH).map_err(|_| Failure::Authentication)?;
        let user = variant(resolve(root, &paths.user))?;
        let verify = variant(resolve(root, &paths.verify))?;
        let device = variant(resolve(root, &paths.device))?;
        if user.is_empty() || device.is_empty() {
            return Err(Failure::Authentication);
        }
        // The firmware's long and millis() are both 32 bits.
        let duration = |path, default, min| {
            let secs = resolve(root, path)
                .integer()
                .and_then(|x| i32::try_from(x).ok())
                .unwrap_or(default)
                .max(min);
            (secs as u32).wrapping_mul(1000)
        };
        let interval = duration(&paths.interval, 5, 3);
        let expires = duration(&paths.expires, 900, 60);
        let deadline = now().wrapping_add(expires);
        let first = now().wrapping_add(interval);
        Ok((
            Self {
                user,
                verify,
                device,
                interval,
                deadline,
            },
            first,
        ))
    }

    /// Publish the returned deadline before expanding or sending the poll.
    pub fn schedule(&self, mut now: impl FnMut() -> u32) -> Result<u32, Failure> {
        if now().wrapping_sub(self.deadline) < 0x8000_0000 {
            return Err(Failure::Authentication);
        }
        Ok(now().wrapping_add(self.interval))
    }

    pub fn receive(
        &mut self,
        paths: &Paths,
        response: Result<(i32, &[u8]), Failure>,
        save: impl FnOnce(&[u8]) -> bool,
    ) -> Result<Outcome, Failure> {
        let (status, bytes) = response?;
        if status < 0 {
            return Ok(Outcome::Pending);
        }
        let Ok(root) = Value::parse(bytes, MAX_DEPTH) else {
            return Ok(Outcome::Pending);
        };
        let token = variant(resolve(root, &paths.token))?;
        if !token.is_empty() {
            return if save(&token) {
                Ok(Outcome::StartBrowse)
            } else {
                Err(Failure::Authentication)
            };
        }
        match variant(resolve(root, &paths.error))?.as_slice() {
            b"slow_down" => self.interval = self.interval.wrapping_add(5000),
            b"expired_token" | b"access_denied" => return Err(Failure::Authentication),
            _ => {}
        }
        Ok(Outcome::Pending)
    }
}

#[cfg(test)]
mod tests;
