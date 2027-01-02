//! Borrow the two data pins only until SPI2 starts. No task can race this
//! short boot probe. SPI and (on Sticky) the card both start afterwards.
use super::*;
use crust_drivers::panel::{
    VersionBus,
    identify::{Panel as Id, Pins, Probe},
};

struct Wires<'a> {
    display: &'a mut Panel,
    clock: Output<'a>,
    data: Flex<'a>,
}

impl VersionBus for Wires<'_> {
    fn command(&mut self, active: bool) {
        self.display.dc.set_level(Level::from(!active));
    }
    fn data(&mut self, high: bool) {
        self.data.set_level(Level::from(high));
    }
    fn clock(&mut self, high: bool) {
        self.clock.set_level(Level::from(high));
    }
    fn read(&self) -> bool {
        self.data.is_high()
    }
    fn release(&mut self) {
        self.direction(false, false);
    }
}
impl Pins for Wires<'_> {
    fn select(&mut self, active: bool) {
        self.display.cs.set_level(Level::from(!active));
    }
    fn reset(&mut self, high: bool) {
        self.display
            .reset
            .as_mut()
            .unwrap()
            .set_level(Level::from(high));
    }
    fn busy(&self) -> bool {
        self.display.busy.is_high()
    }
    fn direction(&mut self, output: bool, pull_up: bool) {
        self.data.set_output_enable(false);
        self.data
            .apply_input_config(&InputConfig::default().with_pull(if pull_up {
                Pull::Up
            } else {
                Pull::None
            }));
        self.data.set_input_enable(!output);
        self.data.set_output_enable(output);
    }
}

static SELECTED: OnceLock<Id> = OnceLock::new();

pub(super) fn identify<'a>(display: &'a mut Panel, clock: AnyPin<'a>, data: AnyPin<'a>) {
    use embedded_hal::delay::DelayNs;
    let mut wires = Wires {
        display,
        clock: Output::new(clock, Level::Low, Default::default()),
        data: Flex::new(data),
    };
    let mut p = Probe(&mut wires, esp_hal::delay::Delay::new());
    if cfg!(feature = "sticky") {
        p.1.delay_ms(50);
    }
    let id = if cfg!(feature = "sticky") {
        p.sticky()
    } else if cfg!(feature = "picco") {
        p.picco()
    } else if cfg!(feature = "x4pro") {
        p.pro()
    } else {
        p.classic(
            updates::settings(|s| s.screen_type())
                .and_then(Result::ok)
                .flatten(),
        )
    };
    SELECTED.get_or_init(|| id);
}

// Upper byte selects the controller. Low byte is the SDK's panel variant.
#[unsafe(no_mangle)]
extern "C" fn board_display_id() -> u16 {
    match *SELECTED.try_get().unwrap() {
        Id::Ssd1677(v) => u16::from(v),
        Id::Ssd2677 => 0x104,
        Id::Uc8179(v) => 0x200 | u16::from(v),
        Id::Uc8279(v) => 0x300 | u16::from(v),
    }
}
