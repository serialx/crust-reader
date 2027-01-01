//! Real TCP peers exercise the same header parser and body sink as the board.
use crust_board::http::{Connect, Error, Result, Stream, Url};
use std::{
    io::{ErrorKind, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

pub struct Local(pub Instant);
pub struct Socket(pub TcpStream);
fn io(e: std::io::Error) -> Error {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => Error::Timeout,
        _ => Error::Network,
    }
}
impl Stream for Socket {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        self.0.read(b).map_err(io)
    }
    fn write(&mut self, b: &[u8]) -> Result<usize> {
        self.0.write(&b[..b.len().min(7)]).map_err(io)
    }
}
impl Connect for Local {
    type Connection = Socket;
    fn connect(&mut self, url: Url<'_>, ms: u32) -> Result<Socket> {
        assert_eq!(url.host, "localhost");
        assert!(!url.tls);
        let peer = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, url.port)).map_err(io)?;
        peer.set_read_timeout(Some(Duration::from_millis(ms.into())))
            .unwrap();
        Ok(Socket(peer))
    }
    fn millis(&self) -> u32 {
        self.0.elapsed().as_millis() as u32
    }
}
