//! Real TCP peers exercise the same header parser and body sink as the board.
use crust_board::http::{Connect, Error, Request, Response, Result, Sink, Stream, Url};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

struct Local(Instant);
struct Socket(TcpStream);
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
#[derive(Default)]
struct File {
    data: Vec<u8>,
    error: Option<Error>,
}
impl Sink for File {
    fn chunk(&mut self, data: &[u8], _: &Response) -> Result<()> {
        if let Some(e) = self.error {
            return Err(e);
        }
        self.data.extend_from_slice(data);
        Ok(())
    }
}
fn exchange(payload: &'static [u8], fail: Option<Error>) -> (Result<()>, Response, File) {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let mut s = listener.accept().unwrap().0;
        let expected = format!(
            "GET /opds?q=1 HTTP/1.1\r\nHost: localhost:{port}\r\nUser-Agent: CrossPoint/fixture\r\nConnection: keep-alive\r\nAccept: text/xml\r\n\r\n"
        );
        let mut wire = vec![0; expected.len()];
        s.read_exact(&mut wire).unwrap();
        assert_eq!(wire, expected.as_bytes());
        if payload.is_empty() {
            thread::sleep(Duration::from_millis(120));
        } else {
            s.write_all(payload).unwrap();
        }
    });
    let mut req = Request::default();
    req.begin(format!("http://localhost:{port}/opds?q=1#here").as_bytes())
        .unwrap();
    req.agent.set(b"CrossPoint/fixture").unwrap();
    req.headers.field(b"Accept", b"text/xml").unwrap();
    req.timeout = if payload.is_empty() { 30 } else { 1500 };
    let mut file = File {
        error: fail,
        ..File::default()
    };
    let mut reply = Response::default();
    let result = req.send(
        &mut Local(Instant::now()),
        "GET",
        b"",
        &mut file,
        &mut reply,
    );
    server.join().unwrap();
    (result, reply, file)
}
#[test]
fn framing_and_disconnect() {
    let (result, reply, file) = exchange(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbook", None);
    assert_eq!(result, Ok(()));
    assert_eq!(file.data, b"book");
    assert!(reply.facts.complete);
    let (result, reply, file) = exchange(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbo", None);
    assert_eq!(result, Err(Error::Truncated));
    assert_eq!(file.data, b"bo");
    assert!(!reply.facts.complete);
    let (result, _, _) = exchange(b"", None);
    assert_eq!(result, Err(Error::Timeout));
}
#[test]
fn chunks_duplicates_and_bad_chunk() {
    let (result,reply,file)=exchange(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX: first\r\nx: second\r\n\r\n2;ok\r\nbo\r\n2\r\nok\r\n0\r\n\r\n",None);
    assert_eq!(result, Ok(()));
    assert_eq!(file.data, b"book");
    assert_eq!(reply.combined(b"x").unwrap().bytes(), b"first, second");
    let (result, _, _) = exchange(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\ng\r\n",
        None,
    );
    assert_eq!(result, Err(Error::Invalid));
}
#[test]
fn sink_failure_is_not_a_successful_short_transfer() {
    for cause in [Error::Storage, Error::Memory, Error::Aborted] {
        let (result, reply, file) = exchange(b"HTTP/1.0 200 OK\r\n\r\nbook", Some(cause));
        assert_eq!(result, Err(cause));
        assert!(!reply.facts.complete);
        assert!(file.data.is_empty());
        assert_eq!(reply.facts.aborted, cause == Error::Aborted);
    }
    assert!(Url::parse(b"http://localhost:99999/").is_err());
    assert!(Url::parse(b"https://localhost:443/").unwrap().tls);
}

#[cfg(feature = "tls-host")]
#[test]
fn negotiate_product_versions_and_reject_invalid_peer() {
    use crust_board::tls::Session;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    let mut server = Command::new("python3.13")
        .arg("tests/peer.py")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let port: u16 = line.trim().parse().unwrap();
    let connect = || {
        let peer = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        Socket(peer)
    };
    for fallback in [false, false, true] {
        let mut tls = Session::open(connect(), "localhost", fallback).unwrap();
        tls.write_all(b"GET /fixture HTTP/1.0\r\n\r\n").unwrap();
        let mut reply = [0u8; 64];
        let n = tls.read(&mut reply).unwrap();
        assert_eq!(
            &reply[..n],
            b"HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\nbook"
        );
    }
    assert!(Session::open(connect(), "localhost", false).is_err());
    assert!(server.wait().unwrap().success());
}

#[path = "client/fetch.rs"]
mod fetch;
