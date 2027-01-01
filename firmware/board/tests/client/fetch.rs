use super::{Error, File, Instant, Local, Read, Request, TcpListener, Write, thread};
use crust_board::server::fetch::{Download, Target, download};

impl Target for File {
    fn cancelled(&self) -> bool {
        self.error == Some(Error::Aborted)
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        if self.error.is_some() {
            return false;
        }
        self.data.extend_from_slice(bytes);
        true
    }
    fn rewind(&mut self) -> bool {
        self.data.clear();
        true
    }
}

fn get(file: &mut File, replies: &'static [(&str, &str)]) -> Download {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut req = Request::default();
    req.begin(
        format!(
            "http://localhost:{}/file",
            listener.local_addr().unwrap().port()
        )
        .as_bytes(),
    )
    .unwrap();
    req.headers.field(b"X-Header", b"present").unwrap();
    let peer = thread::spawn(move || {
        for (expected, reply) in replies {
            let mut stream = listener.accept().unwrap().0;
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.contains(expected));
            assert!(head.contains("X-Header: present\r\n"));
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    let offset = file.data.len();
    let response = download(
        &mut Local(Instant::now()),
        &req,
        file,
        offset,
        "GET",
        b"",
        true,
    )
    .unwrap();
    peer.join().unwrap();
    response
}

#[test]
fn cut_resume_and_refuse_inconsistent_parts() {
    let mut file = File::default();
    let r = get(
        &mut file,
        &[
            (
                "GET /file ",
                "HTTP/1.1 302 Found\r\nLocation: next\r\nContent-Length: 0\r\n\r\n",
            ),
            (
                "GET /next ",
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbo",
            ),
            (
                "Range: bytes=2-\r\n",
                "HTTP/1.1 206 Partial\r\nContent-Length: 2\r\nContent-Range: bytes 2-3/4\r\n\r\nok",
            ),
        ],
    );
    assert!(r.complete);
    assert_eq!(r.total, 4);
    assert_eq!(file.data, b"book");
    let r = get(
        &mut file,
        &[(
            "Range: bytes=4-\r\n",
            "HTTP/1.1 206 Partial\r\nContent-Length: 2\r\nContent-Range: bytes 2-3/4\r\n\r\nna",
        )],
    );
    assert!(!r.complete);
    assert_eq!(file.data, b"book");
}

#[test]
fn ignored_range_and_failed_output() {
    let mut file = File {
        data: b"bo".to_vec(),
        error: None,
    };
    let r = get(
        &mut file,
        &[(
            "Range: bytes=2-",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nnew",
        )],
    );
    assert!(r.complete);
    assert_eq!(file.data, b"new");
    file.error = Some(Error::Storage);
    let r = get(
        &mut file,
        &[(
            "Range: bytes=3-",
            "HTTP/1.1 206 Partial\r\nContent-Range: bytes 3-3/4\r\nContent-Length: 1\r\n\r\n!",
        )],
    );
    assert!(!r.complete);
    assert_eq!(file.data, b"new");
    file.error = Some(Error::Aborted);
    assert!(!get(&mut file, &[]).complete);
}
