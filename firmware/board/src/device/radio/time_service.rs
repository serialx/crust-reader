//! Runs alongside the TCP service, borrowing only the active station stack.
//! Flash commits stay on the application thread.
use super::{CriticalSectionRawMutex, Duration, Mutex, Signal, Stack, socket, with_timeout};
use crust_board::ntp::{self, Datagram};
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_time::Timer;

#[derive(Default)]
struct Clock {
    active: bool,
    generation: u32,
    completed: bool,
    dirty: bool,
}
static CLOCK: Mutex<Clock> = Mutex::new(Clock {
    active: false,
    generation: 0,
    completed: false,
    dirty: false,
});
static START: Signal<CriticalSectionRawMutex, (u32, bool)> = Signal::new();

#[unsafe(no_mangle)]
extern "C" fn board_ntp_start(rtc: bool, restart: bool) {
    let generation = CLOCK.with(|c| {
        if c.active && !restart {
            return None;
        }
        c.active = true;
        c.generation = c.generation.wrapping_add(1);
        c.completed = false;
        Some(c.generation)
    });
    if let Some(id) = generation {
        START.signal((id, rtc));
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_ntp_done() -> bool {
    CLOCK.with(|c| c.completed)
}
#[unsafe(no_mangle)]
extern "C" fn board_ntp_dirty() -> bool {
    CLOCK.with(|c| core::mem::take(&mut c.dirty))
}

use crust_board::socket_wait::SocketWait;
static UDP: SocketWait = SocketWait::new();

struct Net<'a>(Stack<'a>);
impl Datagram for Net<'_> {
    async fn exchange(
        &self,
        host: &str,
        port: u16,
        packet: &[u8],
        response: &mut [u8],
    ) -> Option<usize> {
        let target = socket::resolve(self.0, host).await.ok()?;
        let mut rx = [0; 64];
        let mut tx = [0; 48];
        let mut rm = [PacketMetadata::EMPTY];
        let mut tm = [PacketMetadata::EMPTY];
        let mut udp = UdpSocket::new(self.0, &mut rm, &mut rx, &mut tm, &mut tx);
        udp.bind(0).ok()?;
        UDP.run(udp.send_to(packet, (target, port))).await.ok()?;
        let (n, from) = UDP.run(udp.recv_from(response)).await.ok()?;
        (from.endpoint.addr == target.into() && from.endpoint.port == port).then_some(n)
    }
}
pub(super) fn stop() {
    START.reset();
    CLOCK.with(|clock| clock.active = false);
}

pub(super) async fn run(stack: Stack<'_>) {
    // A foreground request reconfigures SNTP immediately, even if the
    // previous background lookup is still waiting for its first reply.
    let mut request = START.wait().await;
    loop {
        match super::select(START.wait(), synchronize(stack, request)).await {
            super::Either::First(next) => request = next,
            super::Either::Second(()) => unreachable!(),
        }
    }
}

async fn synchronize(stack: Stack<'_>, (generation, rtc): (u32, bool)) {
    // Match the product's lwIP sntp_opts.h receive, retry and hourly poll
    // intervals. The application has its own foreground wait budget.
    const RECEIVE: u64 = 15;
    let mut retry = RECEIVE;
    loop {
        let mut sampled = false;
        for host in [ntp::POOL, ntp::SECONDARY]
            .into_iter()
            .take(if rtc { 2 } else { 1 })
        {
            if let Ok(Some(t)) =
                with_timeout(Duration::from_secs(RECEIVE), ntp::sample(&Net(stack), host)).await
            {
                CLOCK.with(|c| {
                    if generation == c.generation {
                        super::super::wall::board_set_wall_time(t);
                        c.completed = true;
                        c.dirty = true;
                    }
                });
                sampled = true;
                break;
            }
        }
        if sampled {
            retry = RECEIVE;
            Timer::after_secs(3600).await;
        } else {
            Timer::after_secs(retry).await;
            retry = (2 * retry).min(RECEIVE * 10);
        }
    }
}
