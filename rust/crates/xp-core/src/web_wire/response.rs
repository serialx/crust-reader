use super::*;
pub const BAD_UPLOAD: &[u8] =
    b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";

fn reason(code: u16) -> &'static [u8] {
    match code {
        100 => b"Continue",
        101 => b"Switching Protocols",
        200 => b"OK",
        201 => b"Created",
        202 => b"Accepted",
        203 => b"Non-Authoritative Information",
        204 => b"No Content",
        205 => b"Reset Content",
        206 => b"Partial Content",
        300 => b"Multiple Choices",
        301 => b"Moved Permanently",
        302 => b"Found",
        303 => b"See Other",
        304 => b"Not Modified",
        305 => b"Use Proxy",
        307 => b"Temporary Redirect",
        400 => b"Bad Request",
        401 => b"Unauthorized",
        402 => b"Payment Required",
        403 => b"Forbidden",
        404 => b"Not Found",
        405 => b"Method Not Allowed",
        406 => b"Not Acceptable",
        407 => b"Proxy Authentication Required",
        408 => b"Request Time-out",
        409 => b"Conflict",
        410 => b"Gone",
        411 => b"Length Required",
        412 => b"Precondition Failed",
        413 => b"Request Entity Too Large",
        414 => b"Request-URI Too Large",
        415 => b"Unsupported Media Type",
        416 => b"Requested range not satisfiable",
        417 => b"Expectation Failed",
        500 => b"Internal Server Error",
        501 => b"Not Implemented",
        502 => b"Bad Gateway",
        503 => b"Service Unavailable",
        504 => b"Gateway Time-out",
        505 => b"HTTP Version not supported",
        _ => b"",
    }
}
fn print(out: &mut impl Output, mut value: usize, base: usize) -> Result<()> {
    let mut buf = [0; 20];
    // Match the server's single size-line write per block.
    let mut i = if base == 16 {
        buf[18..].copy_from_slice(b"\r\n");
        18
    } else {
        buf.len()
    };
    loop {
        i -= 1;
        buf[i] = b"0123456789abcdef"[value % base];
        value /= base;
        if value == 0 {
            return out.write(&buf[i..]);
        }
    }
}

pub struct Writer<'a, W> {
    out: &'a mut W,
    chunked: bool,
}
impl<'a, W: Output> Writer<'a, W> {
    /// Fields are supplied in application order after any sendHeader(first) calls.
    pub fn start(
        out: &'a mut W,
        minor: u8,
        code: u16,
        mime: &[u8],
        fields: &[(&[u8], &[u8])],
        length: Option<usize>,
    ) -> Result<Self> {
        out.write(b"HTTP/1.")?;
        print(out, minor as usize, 10)?;
        out.write(b" ")?;
        print(out, code as usize, 10)?;
        out.write(b" ")?;
        out.write(reason(code))?;
        out.write(b"\r\n")?;
        for &(k, v) in core::iter::once(&(b"Content-Type".as_slice(), mime)).chain(fields) {
            if k.iter().chain(v).any(|c| matches!(c, b'\r' | b'\n')) {
                continue;
            }
            out.write(k)?;
            out.write(b": ")?;
            out.write(v)?;
            out.write(b"\r\n")?;
        }
        let chunked = minor != 0 && length.is_none();
        if let Some(n) = length {
            out.write(b"Content-Length: ")?;
            print(out, n, 10)?;
            out.write(b"\r\n")?;
        } else if chunked {
            out.write(b"Accept-Ranges: none\r\nTransfer-Encoding: chunked\r\n")?;
        }
        out.write(b"Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: *\r\nAccess-Control-Allow-Headers: *\r\nConnection: close\r\n\r\n")?;
        out.flush()?;
        Ok(Self { out, chunked })
    }
    /// Borrow flash or the current file block, never the complete file.
    pub fn content(&mut self, data: &[u8]) -> Result<()> {
        block(self.out, self.chunked, data)?;
        self.chunked &= !data.is_empty();
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        if self.chunked {
            self.content(b"")?
        }
        Ok(())
    }
}

/// A synchronous producer can lend each body block separately. An empty
/// block is the terminator and must only be sent on successful completion.
pub fn block(out: &mut impl Output, chunked: bool, data: &[u8]) -> Result<()> {
    if !chunked {
        return out.write(data);
    }
    print(out, data.len(), 16)?;
    if !data.is_empty() {
        out.write(data)?;
    }
    out.write(b"\r\n")
}
