//! Stand-in for the Embassy runner on a Mac. The application and C socket
//! entry points are identical. Only the network and clock use host services.
#[path = "../board/src/device/services/server/socket.rs"]
mod socket;
use socket::*;
use std::{
    cell::RefCell,
    io::{self, ErrorKind, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    thread::sleep,
    time::Duration,
};

enum Socket {
    Listener(TcpListener),
    Client(TcpStream),
    Discovery(UdpSocket),
}

thread_local! {
    static SOCKETS: RefCell<Vec<Option<Socket>>> = const { RefCell::new(Vec::new()) };
}

fn insert(slots: &mut Vec<Option<Socket>>, socket: Socket) -> i32 {
    let index = slots
        .iter()
        .position(Option::is_none)
        .unwrap_or(slots.len());
    if index == slots.len() {
        slots.push(None);
    }
    slots[index] = Some(socket);
    index as i32
}

fn run(slots: &mut Vec<Option<Socket>>, op: Op<'_>) -> io::Result<i32> {
    let local = (Ipv4Addr::LOCALHOST, 0);
    let fd = match &op {
        Op::Listen(port) => {
            let s = TcpListener::bind(local)?;
            s.set_nonblocking(true)?;
            println!("{port} {}", s.local_addr()?.port());
            return Ok(insert(slots, Socket::Listener(s)));
        }
        Op::Datagram(port) => {
            let s = UdpSocket::bind(local)?;
            s.set_nonblocking(true)?;
            println!("{port} {}", s.local_addr()?.port());
            io::stdout().flush()?;
            return Ok(insert(slots, Socket::Discovery(s)));
        }
        Op::Accept(fd, _)
        | Op::NoDelay(fd, _)
        | Op::Connected(fd)
        | Op::Available(fd)
        | Op::Readable(fd, _)
        | Op::Read(fd, ..)
        | Op::Write(fd, ..)
        | Op::Receive(fd, ..)
        | Op::Send(fd, ..)
        | Op::Shutdown(fd)
        | Op::Close(fd) => *fd,
    };
    let Some(slot @ Some(_)) = slots.get_mut(fd as usize) else {
        return Ok(FAILED);
    };
    if matches!(op, Op::Close(_)) {
        *slot = None;
        return Ok(0);
    }
    Ok(match (op, slot.as_mut().unwrap()) {
        (Op::Accept(_, delay), Socket::Listener(l)) => {
            let (stream, _) = l.accept()?;
            stream.set_nodelay(delay)?;
            stream.set_nonblocking(true)?;
            insert(slots, Socket::Client(stream))
        }
        (Op::Connected(_), Socket::Client(s)) => match s.peek(&mut [0]) {
            Err(e) if e.kind() != ErrorKind::WouldBlock => 0,
            _ => 1,
        },
        (Op::Available(_), Socket::Client(s)) => match s.peek(&mut [0; 8192]) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => 0,
            r => r? as i32,
        },
        (Op::Readable(_, timeout), Socket::Client(s)) => {
            assert_eq!(timeout, 0);
            match s.peek(&mut [0]) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => 0,
                r => {
                    r?;
                    1
                }
            }
        }
        (Op::Read(_, buf, timeout), Socket::Client(s)) => {
            assert_eq!(timeout, 0);
            match s.read(buf)? {
                0 => DISCONNECTED,
                n => n as i32,
            }
        }
        (Op::Write(_, buf, timeout), Socket::Client(s)) => {
            assert!(matches!(timeout, 0 | 1000));
            s.write(buf)? as i32
        }
        (Op::NoDelay(_, value), Socket::Client(s)) => {
            s.set_nodelay(value)?;
            0
        }
        (Op::Shutdown(_), Socket::Client(s)) => {
            s.shutdown(Shutdown::Both)?;
            0
        }
        (Op::Receive(_, buf, peer), Socket::Discovery(s)) => {
            let (n, SocketAddr::V4(addr)) = s.recv_from(buf)? else {
                return Ok(FAILED);
            };
            *peer = Peer::new(addr.ip().octets(), addr.port());
            n as i32
        }
        (Op::Send(_, buf, peer), Socket::Discovery(s)) => {
            s.send_to(buf, (Ipv4Addr::from(peer.address), peer.port()))? as i32
        }
        _ => FAILED,
    })
}

fn call(op: Op<'_>) -> i32 {
    let accept = matches!(op, Op::Accept(_, true));
    SOCKETS
        .with(|slots| run(&mut slots.borrow_mut(), op))
        .unwrap_or_else(|e| match e.kind() {
            ErrorKind::WouldBlock => {
                if accept {
                    sleep(Duration::from_millis(1));
                }
                AGAIN
            }
            ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionReset
            | ErrorKind::BrokenPipe
            | ErrorKind::NotConnected => DISCONNECTED,
            _ => FAILED,
        })
}
