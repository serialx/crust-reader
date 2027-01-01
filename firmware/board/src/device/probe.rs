//! The X4 controller answers on MOSI, before either SPI client starts.
use crust_drivers::x4::{self, Controller};
use embassy_time::Delay;
use esp_hal::{
    Async,
    delay::Delay as Pulse,
    gpio::{Flex, InputConfig, Level, Output, OutputConfig, Pull},
    peripherals::{GPIO7, GPIO8, GPIO10, SPI2},
    spi::master::{Config, Spi},
    time::Rate,
};

use super::hardware::Panel;

pub(super) struct BusPins {
    pub spi: SPI2<'static>,
    pub clock: GPIO8<'static>,
    pub input: GPIO7<'static>,
    pub data: GPIO10<'static>,
}

impl BusPins {
    pub async fn detect(&mut self, panel: &mut Panel) -> Controller {
        panel.dc.set_low();
        let mut probe = Probe {
            panel,
            clock: Output::new(self.clock.reborrow(), Level::Low, OutputConfig::default()),
            data: Flex::new(self.data.reborrow()),
            pulse: Pulse::new(),
        };
        probe.data.apply_output_config(&OutputConfig::default());
        x4::identify(&mut probe, &mut Delay).await
    }

    pub fn start(self) -> Spi<'static, Async> {
        Spi::new(
            self.spi,
            Config::default().with_frequency(Rate::from_khz(400)),
        )
        .unwrap()
        .with_sck(self.clock)
        .with_miso(self.input)
        .with_mosi(self.data)
        .into_async()
    }
}

struct Probe<'a> {
    panel: &'a mut Panel,
    clock: Output<'a>,
    data: Flex<'a>,
    pulse: Pulse,
}

impl Probe<'_> {
    fn tick(&mut self) {
        self.clock.set_high();
        self.pulse.delay_micros(1);
        self.clock.set_low();
    }
}

impl x4::Probe for Probe<'_> {
    fn reset(&mut self, high: bool) {
        self.panel.reset.set_level(high.into());
    }

    fn read(&mut self, command: u8, reply: &mut [u8]) {
        self.data.set_input_enable(false);
        self.data.set_output_enable(true);
        self.panel.dc.set_low();
        self.panel.cs.set_low();
        self.pulse.delay_micros(1);
        for bit in (0..8).rev() {
            self.data.set_level((command & (1 << bit) != 0).into());
            self.pulse.delay_micros(1);
            self.tick();
        }
        self.panel.dc.set_high();
        self.data.set_output_enable(false);
        self.data
            .apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        self.data.set_input_enable(true);
        self.pulse.delay_micros(1);
        for byte in reply {
            *byte = 0;
            for _ in 0..8 {
                // The panel shifts on falling edges. Sample while SCLK is low.
                self.pulse.delay_micros(1);
                *byte = (*byte << 1) | u8::from(self.data.is_high());
                self.tick();
            }
        }
        self.panel.cs.set_high();
        self.data.apply_input_config(&InputConfig::default());
    }
}
