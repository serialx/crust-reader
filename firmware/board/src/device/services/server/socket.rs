//! Synchronous C boundary of xp-core's Sockets. The app thread owns every
//! descriptor and blocks until the runner returns its last buffer loan.
use super::call;

pub const FAILED: i32 = -1;
pub const AGAIN: i32 = -2;
pub const DISCONNECTED: i32 = -3;

#[repr(C, align(4))]
#[derive(Default)]
pub struct Peer {
    pub address: [u8; 4],
    pub port: [u8; 2],
}

impl Peer {
    pub fn new(address: [u8; 4], port: u16) -> Self {
        Self {
            address,
            port: port.to_be_bytes(),
        }
    }

    pub fn port(&self) -> u16 {
        u16::from_be_bytes(self.port)
    }
}

pub enum Op<'a> {
    Listen(u16),
    Accept(i32, bool),
    NoDelay(i32, bool),
    Connected(i32),
    Available(i32),
    Readable(i32, u32),
    Read(i32, &'a mut [u8], u32),
    Write(i32, &'a [u8], u32),
    Datagram(u16),
    Receive(i32, &'a mut [u8], &'a mut Peer),
    Send(i32, &'a [u8], &'a Peer),
    Shutdown(i32),
    Close(i32),
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_listen(port: u16) -> i32 {
    call(Op::Listen(port))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_accept(fd: i32, no_delay: bool) -> i32 {
    call(Op::Accept(fd, no_delay))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_no_delay(fd: i32, on: bool) -> i32 {
    call(Op::NoDelay(fd, on))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_connected(fd: i32) -> i32 {
    call(Op::Connected(fd))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_available(fd: i32) -> i32 {
    call(Op::Available(fd))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_readable(fd: i32, timeout: u32) -> i32 {
    call(Op::Readable(fd, timeout))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn hal_web_receive(fd: i32, data: *mut u8, n: usize, timeout: u32) -> i32 {
    if n == 0 {
        return 0;
    }
    if data.is_null() || n > i32::MAX as usize {
        return FAILED;
    }
    // SAFETY: web/lwip.rs exclusively lends its initialized receive slice for this call.
    let buf = unsafe { core::slice::from_raw_parts_mut(data, n) };
    call(Op::Read(fd, buf, timeout))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn hal_web_send(fd: i32, data: *const u8, n: usize, timeout: u32) -> i32 {
    if n == 0 {
        return 0;
    }
    if data.is_null() || n > i32::MAX as usize {
        return FAILED;
    }
    // SAFETY: web/lwip.rs or SocketPrint lends n readable bytes until return.
    let buf = unsafe { core::slice::from_raw_parts(data, n) };
    call(Op::Write(fd, buf, timeout))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_udp(port: u16) -> i32 {
    call(Op::Datagram(port))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn hal_web_receive_from(
    fd: i32,
    data: *mut u8,
    n: usize,
    peer: *mut Peer,
) -> i32 {
    if data.is_null() || peer.is_null() || n > i32::MAX as usize {
        return FAILED;
    }
    // SAFETY: the session exclusively lends its initialized discovery buffer.
    let buf = unsafe { core::slice::from_raw_parts_mut(data, n) };
    let mut source = Peer::default();
    let result = call(Op::Receive(fd, buf, &mut source));
    if result >= 0 {
        // SAFETY: HalWebPeer is eight bytes, including tail padding, and aligned for u32.
        unsafe { peer.write(source) };
    }
    result
}

#[unsafe(no_mangle)]
unsafe extern "C" fn hal_web_send_to(fd: i32, data: *const u8, n: usize, peer: *const Peer) -> i32 {
    if data.is_null() || peer.is_null() || n > i32::MAX as usize {
        return FAILED;
    }
    // SAFETY: the session lends its initialized reply, disjoint from the peer.
    let buf = unsafe { core::slice::from_raw_parts(data, n) };
    // SAFETY: the session returns exactly the peer initialized by receive_from.
    let dest = unsafe { &*peer };
    call(Op::Send(fd, buf, dest))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_shutdown(fd: i32) -> i32 {
    call(Op::Shutdown(fd))
}

#[unsafe(no_mangle)]
extern "C" fn hal_web_close(fd: i32) -> i32 {
    call(Op::Close(fd))
}
