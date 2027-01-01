//! All packet buffers are owned here, inside the lifetime of the radio
//! runner. An inbound loan cannot outlive its reply or race a mode switch.
extern crate alloc;
use super::{
    listeners::{self, Listeners},
    socket::{FAILED, Op},
};
use crate::device::radio;
use alloc::vec::Vec;
use core::task::Poll;
use crust_board::{
    radio::Mode,
    server::{self, Destination, Leases, MULTICAST},
};
use embassy_futures::{
    poll_once,
    select::{Either, select},
};
use embassy_net::{
    IpEndpoint, Ipv4Address, Stack,
    udp::{PacketMetadata, UdpSocket},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer};

pub(super) enum Action<'a> {
    Socket(Op<'a>),
    Captive(bool),
    Mdns(bool),
}

static MAIL: Signal<CriticalSectionRawMutex, usize> = Signal::new();

pub(super) fn submit(action: Action<'_>) -> i32 {
    let mut loan = Some(action);
    let result = radio::server_call(|| {
        MAIL.signal(core::ptr::from_mut(&mut loan).expose_provenance());
    });
    if result == super::NO_MEMORY {
        super::memory();
    }
    result
}

struct Message(usize);

impl Message {
    fn take(&mut self) -> Action<'_> {
        let p = core::ptr::with_exposed_provenance_mut::<Option<Action<'_>>>(self.0);
        // SAFETY: submit lends one live Option and waits inside the radio
        // gate. serve consumes the loan before replying, even on errors.
        unsafe { (*p).take() }.unwrap()
    }
}

const PACKET: usize = 768;
const BYTES: usize = listeners::BYTES + 8 * PACKET;

fn udp<'a>(
    stack: Stack<'a>,
    buf: &'a mut [u8],
    meta: &'a mut [PacketMetadata; 4],
) -> UdpSocket<'a> {
    let (rx, tx) = buf.split_at_mut(PACKET);
    let (r, t) = meta.split_at_mut(2);
    UdpSocket::new(stack, r, rx, t, tx)
}

struct Names<'a> {
    captive: UdpSocket<'a>,
    dhcp: UdpSocket<'a>,
    mdns: UdpSocket<'a>,
    leases: Leases,
    next: Instant,
    input: &'a mut [u8],
    output: &'a mut [u8],
}

enum Port {
    Captive,
    Dhcp,
    Mdns,
}

impl Names<'_> {
    fn configure(&mut self, stack: Stack<'_>, mode: Mode, action: Action<'_>) -> i32 {
        let group = Ipv4Address::from(MULTICAST);
        match action {
            Action::Mdns(true) => {
                if self.mdns.bind(5353).is_err() {
                    return FAILED;
                }
                self.mdns.set_hop_limit(Some(255));
                if stack.join_multicast_group(group).is_err() {
                    self.mdns.close();
                    return FAILED;
                }
            }
            Action::Mdns(false) => {
                self.mdns.close();
                let _ = stack.leave_multicast_group(group);
            }
            Action::Captive(true) if mode == Mode::AccessPoint => {
                if self.dhcp.bind(67).is_err() || self.captive.bind(53).is_err() {
                    self.dhcp.close();
                    self.captive.close();
                    return FAILED;
                }
            }
            Action::Captive(false) => {
                self.dhcp.close();
                self.captive.close();
                self.leases = Leases::default();
            }
            _ => return FAILED,
        }
        0
    }

    async fn answer(&mut self, stack: Stack<'_>, port: Port) {
        let socket = match port {
            Port::Captive => &self.captive,
            Port::Dhcp => &self.dhcp,
            Port::Mdns => &self.mdns,
        };
        let Poll::Ready(Ok((n, from))) = poll_once(socket.recv_from(self.input)) else {
            return;
        };
        let packet = &self.input[..n];
        let mut to = from.endpoint;
        let len = match port {
            Port::Captive => server::captive(packet, self.output),
            Port::Dhcp => {
                if to.port != 68 {
                    return;
                }
                let now = embassy_time::Instant::now().as_secs() as u32;
                to = IpEndpoint::new(Ipv4Address::BROADCAST.into(), 68);
                self.leases.answer(now, packet, self.output)
            }
            Port::Mdns => {
                let Some(config) = stack.config_v4() else {
                    return;
                };
                let ip = config.address.address().octets();
                let Some((len, dest)) = server::mdns(packet, to.port, ip, self.output) else {
                    return;
                };
                if dest == Destination::Group {
                    to = IpEndpoint::new(Ipv4Address::from(MULTICAST).into(), 5353);
                }
                Some(len)
            }
        };
        if let Some(len) = len {
            let _ = embassy_time::with_timeout(
                embassy_time::Duration::from_millis(20),
                super::WAIT.run(socket.send_to(&self.output[..len], to)),
            )
            .await;
        }
    }

    async fn wait(&mut self, stack: Stack<'_>) -> Message {
        // Registering a UDP receive waker wakes the stack runner. Both
        // futures have the same task waker, so waiting on an empty socket
        // in select would continuously reschedule the high-priority task.
        // Bound the service interval even when the app polls continuously.
        loop {
            if Instant::now() >= self.next {
                self.next = Instant::now() + Duration::from_millis(10);
                if self.dhcp.is_open() {
                    self.answer(stack, Port::Dhcp).await;
                    self.answer(stack, Port::Captive).await;
                }
                if self.mdns.is_open() {
                    self.answer(stack, Port::Mdns).await;
                }
            }
            if let Either::First(addr) = select(MAIL.wait(), Timer::at(self.next)).await {
                return Message(addr);
            }
        }
    }
}

pub(crate) async fn serve(stack: Stack<'_>, mode: Mode) {
    loop {
        let mut message = Message(MAIL.wait().await);
        let first = message.take();
        if matches!(first, Action::Captive(false) | Action::Mdns(false)) {
            radio::server_reply(0);
            continue;
        }
        let mut data = Vec::new();
        if data.try_reserve_exact(BYTES).is_err() {
            radio::server_reply(super::NO_MEMORY);
            continue;
        }
        data.resize(BYTES, 0);
        let (tcp, buf) = data.split_at_mut(listeners::BYTES);
        let (a, buf) = buf.split_at_mut(PACKET * 2);
        let (b, buf) = buf.split_at_mut(PACKET * 2);
        let (c, buf) = buf.split_at_mut(PACKET * 2);
        let (input, output) = buf.split_at_mut(PACKET);
        let [mut t, mut d, mut q, mut m] = [[PacketMetadata::EMPTY; 4]; 4];
        let mut listeners = Listeners::new(stack, tcp, &mut t);
        let mut names = Names {
            captive: udp(stack, a, &mut d),
            dhcp: udp(stack, b, &mut q),
            mdns: udp(stack, c, &mut m),
            leases: Leases::default(),
            next: Instant::now(),
            input,
            output,
        };
        let mut pending = Some(first);
        loop {
            let mut next;
            let op = match pending.take() {
                Some(first) => first,
                None => {
                    next = names.wait(stack).await;
                    next.take()
                }
            };
            let result = match op {
                Action::Socket(op) => listeners.perform(op).await,
                other => names.configure(stack, mode, other),
            };
            radio::server_reply(result);
            if !(listeners.active() || names.captive.is_open() || names.mdns.is_open()) {
                break;
            }
        }
    }
}
