//! Runs alongside the TCP service, borrowing only the active station stack.
//! Flash commits stay on the application thread.
use super::{CriticalSectionRawMutex, Duration, Mutex, Signal, Stack, socket, with_timeout};
use crust_board::ntp::{self, Datagram};
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_time::{Instant, Timer};

#[derive(Default)]
struct Clock {
    generation: u32,
    sample: Option<(i64, Instant)>,
    completed: bool,
    dirty: bool,
}
static CLOCK: Mutex<Clock> = Mutex::new(Clock {
    generation: 0,
    sample: None,
    completed: false,
    dirty: false,
});
static START: Signal<CriticalSectionRawMutex, (u32, bool)> = Signal::new();

#[unsafe(no_mangle)]
extern "C" fn board_ntp_start(rtc: bool) {
    let generation = CLOCK.with(|c| {
        c.generation = c.generation.wrapping_add(1);
        c.completed = false;
        c.generation
    });
    START.signal((generation, rtc));
}
#[unsafe(no_mangle)]
extern "C" fn board_ntp_now() -> i64 {
    CLOCK.with(|c| {
        c.sample
            .map_or(0, |(t, start)| t + start.elapsed().as_secs() as i64)
    })
}
#[unsafe(no_mangle)]
extern "C" fn board_ntp_done() -> bool {
    CLOCK.with(|c| c.completed)
}
#[unsafe(no_mangle)]
extern "C" fn board_ntp_dirty() -> bool {
    CLOCK.with(|c| core::mem::take(&mut c.dirty))
}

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
        udp.send_to(packet, (target, port)).await.ok()?;
        let (n, from) = udp.recv_from(response).await.ok()?;
        (from.endpoint.addr == target.into() && from.endpoint.port == port).then_some(n)
    }
}
pub(super) async fn run(stack: Stack<'_>) {
    loop {
        let (generation, rtc) = START.wait().await;
        let mut retry = 1;
        loop {
            let mut sampled = false;
            for host in [ntp::POOL, ntp::SECONDARY]
                .into_iter()
                .take(if rtc { 2 } else { 1 })
            {
                if let Ok(Some(t)) =
                    with_timeout(Duration::from_secs(2), ntp::sample(&Net(stack), host)).await
                {
                    CLOCK.with(|c| {
                        if generation == c.generation {
                            c.sample = Some((t, Instant::now()));
                            c.completed = true;
                            c.dirty = true;
                        }
                    });
                    sampled = true;
                    break;
                }
            }
            if START.signaled() {
                break;
            }
            let delay = if sampled { 3600 } else { retry };
            if let super::Either::Second(next) =
                super::select(Timer::after_secs(delay), START.wait()).await
            {
                // Restart with the new configuration instead of waking the old poll.
                START.signal(next);
                break;
            }
            retry = (2 * retry).min(60);
        }
    }
}
