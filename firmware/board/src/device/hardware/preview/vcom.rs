//! The panel owns SPI2 on these three boards. Change direction on SIO0
//! between command and response without releasing CS (EpdBus.cpp:206-239).
use super::*;
use crust_drivers::panel::vcom::{self, Bus};
use crust_flash::Vcom;
use embedded_hal_async::spi::SpiBus;
use esp_hal::spi::master::{Address, Command, DataMode};

const A4: bool = cfg!(feature = "eego_a4");
const DEFAULT: u8 = if A4 { 0x32 } else { 0x14 };

struct Port<'a>(&'a mut Panel, &'a mut Spi<'static, Async>);

impl Bus for Port<'_> {
    fn millis(&self) -> u32 {
        crate::device::millis()
    }
    fn busy(&self) -> bool {
        self.0.busy.is_low()
    }
    async fn delay(&mut self, ms: u32) {
        Timer::after_millis(u64::from(ms)).await;
    }
    async fn write(&mut self, command: u8, byte: u8) -> Option<()> {
        self.1
            .apply_config(&Config::default().with_frequency(Rate::from_hz(PANEL_HZ)))
            .ok()?;
        self.0.dc.set_low();
        self.0.cs.set_low();
        let r = async {
            SpiBus::write(self.1, &[command]).await.ok()?;
            SpiBus::flush(self.1).await.ok()?;
            self.0.dc.set_high();
            SpiBus::write(self.1, &[byte]).await.ok()?;
            SpiBus::flush(self.1).await.ok()
        }
        .await;
        self.0.cs.set_high();
        r
    }
    async fn read(&mut self, command: u8) -> Option<u8> {
        self.1
            .apply_config(&Config::default().with_frequency(Rate::from_khz(250)))
            .ok()?;
        self.0.dc.set_low();
        self.0.cs.set_low();
        let r = async {
            SpiBus::write(self.1, &[command]).await.ok()?;
            SpiBus::flush(self.1).await.ok()?;
            self.0.dc.set_high();
            let mut result = [0];
            self.1
                .half_duplex_read(
                    DataMode::Single,
                    Command::None,
                    Address::None,
                    0,
                    &mut result,
                )
                .ok()?;
            Some(result[0])
        }
        .await;
        self.0.cs.set_high();
        r
    }
}

fn voltage() -> u8 {
    updates::settings(|s| s.vcom())
        .and_then(Result::ok)
        .flatten()
        .filter(|h| h.count == 3)
        .map_or(DEFAULT, |h| vcom::median(h.readings))
}

pub(super) async fn request(panel: &mut Panel, bus: &mut Spi<'static, Async>, r: Request) -> u64 {
    let mut port = Port(panel, bus);
    let result = match r.slot {
        0 => voltage(),
        1 => {
            if let Some(byte) = vcom::measure(&mut port, A4, false).await {
                updates::settings(|s| {
                    let mut h = s.vcom()?.unwrap_or(Vcom {
                        count: 0,
                        readings: [0; 3],
                    });
                    h.readings.rotate_right(1);
                    h.readings[0] = byte;
                    h.count = (h.count + 1).min(3);
                    s.save_vcom(h)
                });
            }
            voltage()
        }
        2 if A4 => vcom::measure(&mut port, true, true).await.unwrap_or(0),
        3 if A4 => {
            let [a, b, c, ..] = r.arg.to_le_bytes();
            let readings = [a, b, c];
            let saved = updates::settings(|s| s.save_vcom(Vcom { count: 3, readings }));
            if matches!(saved, Some(Ok(()))) {
                vcom::median(readings)
            } else {
                0
            }
        }
        _ => 0,
    };
    u64::from(result)
}

#[unsafe(no_mangle)]
extern "C" fn board_vcom(op: u32, readings: u32) -> u32 {
    call(55, op as usize, 0, 0, u64::from(readings)) as u32
}
