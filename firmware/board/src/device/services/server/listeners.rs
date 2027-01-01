use super::socket::{AGAIN, DISCONNECTED, FAILED, Op, Peer};
use core::task::Poll;
use embassy_futures::poll_once;
use embassy_net::{
    IpAddress, Ipv4Address, Stack,
    tcp::{State, TcpSocket},
    udp::{PacketMetadata, UdpSocket},
};
use embassy_time::{Duration, with_timeout};

const HTTP: i32 = 80;
const WS: i32 = 81;
const DISCOVERY: i32 = 8134;
const HTTP_SLOTS: usize = 4;
// Two clients plus one socket on which to accept and reject an excess client.
pub(super) const COUNT: usize = HTTP_SLOTS + 3;
const WINDOW: usize = 1536;
pub const BYTES: usize = COUNT * WINDOW * 2 + 512;

struct Slot<'a> {
    stream: TcpSocket<'a>,
    port: i32,
    loaned: bool,
}

impl Slot<'_> {
    fn arm(&mut self) -> bool {
        if self.stream.state() != State::Closed {
            self.stream.abort();
        }
        // Embassy puts the socket in LISTEN on the first poll. Keep it
        // there between calls, while the task drives the other listeners.
        self.stream.set_timeout(Some(Duration::from_secs(130)));
        poll_once(self.stream.accept(self.port as u16)).is_pending()
    }

    fn accept(&mut self, no_delay: bool) -> bool {
        if self.loaned {
            return false;
        }
        if self.stream.state() == State::Closed {
            self.arm();
            return false;
        }
        if !self.stream.may_send() {
            return false;
        }
        self.stream.set_keep_alive(Some(Duration::from_secs(75)));
        self.stream.set_nagle_enabled(!no_delay);
        self.loaned = true;
        true
    }

    async fn release(&mut self) {
        self.stream.close();
        let _ = timed(1000, self.stream.flush()).await;
        self.loaned = false;
    }
}

pub struct Listeners<'a> {
    slots: [Slot<'a>; COUNT],
    http: bool,
    ws: bool,
    udp: UdpSocket<'a>,
}

async fn timed<T>(timeout: u32, operation: impl Future<Output = T>) -> Option<T> {
    if timeout == 0 {
        match poll_once(operation) {
            Poll::Pending => None,
            Poll::Ready(value) => Some(value),
        }
    } else {
        with_timeout(
            Duration::from_millis(timeout.into()),
            super::WAIT.run(operation),
        )
        .await
        .ok()
    }
}

impl<'a> Listeners<'a> {
    pub fn new(stack: Stack<'a>, data: &'a mut [u8], meta: &'a mut [PacketMetadata; 4]) -> Self {
        let (tcp, udp) = data.split_at_mut(COUNT * WINDOW * 2);
        let mut windows = tcp.as_chunks_mut::<{ WINDOW * 2 }>().0.iter_mut();
        let slots = core::array::from_fn(|index| {
            let (rx, tx) = windows.next().unwrap().split_at_mut(WINDOW);
            Slot {
                stream: TcpSocket::new(stack, rx, tx),
                port: if index < HTTP_SLOTS { HTTP } else { WS },
                loaned: false,
            }
        });
        let (rx, tx) = udp.split_at_mut(256);
        let (r, t) = meta.split_at_mut(2);
        Self {
            slots,
            http: false,
            ws: false,
            udp: UdpSocket::new(stack, r, rx, t, tx),
        }
    }

    pub fn active(&self) -> bool {
        self.ws || self.http || self.udp.is_open() || self.slots.iter().any(|s| s.loaned)
    }

    fn enable(&mut self, port: i32, on: bool) -> i32 {
        let enabled = match port {
            HTTP => &mut self.http,
            WS => &mut self.ws,
            _ => return FAILED,
        };
        if *enabled == on {
            return FAILED;
        }
        for slot in &mut self.slots {
            if slot.port == port && !slot.loaned {
                if !on {
                    slot.stream.abort();
                } else if !slot.arm() {
                    return FAILED;
                }
            }
        }
        *enabled = on;
        if on { port } else { 0 }
    }

    fn listening(&self, port: i32) -> bool {
        (port == HTTP && self.http) || (port == WS && self.ws)
    }

    pub async fn perform(&mut self, op: Op<'_>) -> i32 {
        let fd = match op {
            Op::Listen(port) => return self.enable(port.into(), true),
            Op::Close(port @ (HTTP | WS)) => return self.enable(port, false),
            Op::Accept(port, no_delay) => {
                if !self.listening(port) {
                    return FAILED;
                }
                return self
                    .slots
                    .iter_mut()
                    .position(|s| s.port == port && s.accept(no_delay))
                    .map_or(AGAIN, |n| n as i32);
            }
            Op::Datagram(8134) => {
                return if self.udp.bind(8134).is_ok() {
                    DISCOVERY
                } else {
                    FAILED
                };
            }
            Op::Close(DISCOVERY) => {
                self.udp.close();
                return 0;
            }
            Op::Receive(DISCOVERY, buf, peer) => {
                return match poll_once(self.udp.recv_from(buf)) {
                    Poll::Ready(Ok((n, meta))) => {
                        let IpAddress::Ipv4(ip) = meta.endpoint.addr;
                        *peer = Peer::new(ip.octets(), meta.endpoint.port);
                        n as i32
                    }
                    Poll::Pending => AGAIN,
                    _ => FAILED,
                };
            }
            Op::Send(DISCOVERY, bytes, peer) => {
                let dest = (Ipv4Address::from(peer.address), peer.port());
                return match poll_once(self.udp.send_to(bytes, dest)) {
                    Poll::Ready(Ok(())) => bytes.len() as i32,
                    Poll::Pending => AGAIN,
                    _ => FAILED,
                };
            }
            Op::Datagram(_) | Op::Receive(..) | Op::Send(..) => return FAILED,
            Op::NoDelay(f, _)
            | Op::Connected(f)
            | Op::Available(f)
            | Op::Readable(f, _)
            | Op::Read(f, ..)
            | Op::Write(f, ..)
            | Op::Shutdown(f)
            | Op::Close(f) => f,
        };
        let Some(slot) = self.slots.get_mut(fd as usize).filter(|s| s.loaned) else {
            return FAILED;
        };
        let s = &mut slot.stream;
        match op {
            Op::NoDelay(_, on) => {
                s.set_nagle_enabled(!on);
                0
            }
            Op::Connected(_) => i32::from(s.may_send() || s.can_recv()),
            Op::Available(_) => s.recv_queue() as i32,
            Op::Readable(_, ms) => {
                if s.can_recv() || !s.may_recv() {
                    return 1;
                }
                i32::from(ms != 0 && timed(ms, s.wait_read_ready()).await.is_some())
            }
            Op::Read(_, data, ms) => match timed(ms, s.read(data)).await {
                None => AGAIN,
                Some(Err(_) | Ok(0)) => DISCONNECTED,
                Some(Ok(n)) => n as i32,
            },
            Op::Write(_, data, ms) => match timed(ms, s.write(data)).await {
                None => AGAIN,
                Some(Err(_)) => DISCONNECTED,
                Some(Ok(n)) => n as i32,
            },
            Op::Shutdown(_) => {
                s.abort();
                0
            }
            Op::Close(_) => {
                slot.release().await;
                if (slot.port == HTTP && self.http) || (slot.port == WS && self.ws) {
                    slot.arm();
                }
                0
            }
            _ => FAILED,
        }
    }
}
