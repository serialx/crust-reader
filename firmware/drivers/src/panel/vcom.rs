//! UcVcom.cpp:44-82, 104-122 and UcVcom.h:18-29. A timed fallback is
//! valid only for the A4's explicit three-reading calibration.
// Each caller awaits inline in the bus owner, without spawning a Send future.
#[allow(async_fn_in_trait)]
pub trait Bus {
    fn millis(&self) -> u32;
    fn busy(&self) -> bool;
    async fn delay(&mut self, ms: u32);
    async fn write(&mut self, command: u8, byte: u8) -> Option<()>;
    async fn read(&mut self, command: u8) -> Option<u8>;
}

pub fn median(mut values: [u8; 3]) -> u8 {
    values.sort_unstable();
    values[1]
}

pub async fn measure(bus: &mut impl Bus, a4: bool, manual: bool) -> Option<u8> {
    if a4 && bus.busy() {
        return None;
    }
    let start = bus.millis();
    bus.write(0x80, 0x11).await?;
    while !bus.busy() {
        let elapsed = bus.millis().wrapping_sub(start);
        if elapsed >= if a4 { 11_000 } else { 50 } {
            break;
        }
        bus.delay(if elapsed < 100 { 1 } else { 10 }).await;
    }
    let asserted = bus.busy();
    if a4 && !asserted && !manual {
        return None;
    }
    if !a4 {
        bus.delay(1).await;
    }
    while bus.busy() {
        if bus.millis().wrapping_sub(start) >= if a4 { 12_000 } else { 30_000 } {
            return None;
        }
        bus.delay(if a4 { 10 } else { 1 }).await;
    }
    let elapsed = bus.millis().wrapping_sub(start);
    let byte = bus.read(0x81).await?;
    let window = if a4 { 0x28..=0x46 } else { 0x0a..=0x28 };
    let timed = a4 && !asserted && manual;
    (window.contains(&byte) && (timed || (8_000..=11_000).contains(&elapsed))).then_some(byte)
}
