//! LEDC timers outlive their channels. No timer is shared with an ISR.
use embedded_hal::pwm::SetDutyCycle;
use esp_hal::{
    gpio::{AnyPin, DriveMode},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelIFace},
        timer::{self, TimerIFace},
    },
    peripherals::LEDC,
    time::Rate,
};
use static_cell::StaticCell;

type Channel = channel::Channel<'static, LowSpeed>;
pub struct Pwm {
    first: Channel,
    second: Option<Channel>,
}
impl Pwm {
    pub fn new(p: LEDC<'static>, a: AnyPin<'static>, b: Option<AnyPin<'static>>, hz: u32) -> Self {
        static TIMER: StaticCell<timer::Timer<'static, LowSpeed>> = StaticCell::new();
        let mut ledc = Ledc::new(p);
        ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
        let timer = TIMER.init(ledc.timer(timer::Number::Timer0));
        let duty = if b.is_some() {
            timer::config::Duty::Duty10Bit
        } else {
            timer::config::Duty::Duty8Bit
        };
        timer
            .configure(timer::config::Config {
                duty,
                clock_source: timer::LSClockSource::APBClk,
                frequency: Rate::from_hz(hz),
            })
            .unwrap();
        let attach = |number, pin| {
            let mut ch = ledc.channel(number, pin);
            ch.configure(channel::config::Config {
                timer,
                duty_pct: 0,
                drive_mode: DriveMode::PushPull,
            })
            .unwrap();
            ch
        };
        Self {
            first: attach(channel::Number::Channel0, a),
            second: b.map(|pin| attach(channel::Number::Channel1, pin)),
        }
    }
    pub fn set(&mut self, levels: [u16; 2]) -> bool {
        if self.first.set_duty_cycle(levels[0]).is_err() {
            return false;
        }
        self.second
            .as_mut()
            .is_none_or(|ch| ch.set_duty_cycle(levels[1]).is_ok())
    }
}

#[cfg(feature = "metalio_eink4")]
pub struct Motor {
    pub pwm: Pwm,
    pub gain: u8,
    pub enabled: bool,
    pub sequence: Option<(u32, bool)>,
}
#[cfg(feature = "metalio_eink4")]
impl Motor {
    pub fn update(&mut self, now: u32) {
        let Some((at, pattern)) = self.sequence else {
            return;
        };
        let t = now.wrapping_sub(at);
        let duration = if pattern { 145 } else { 35 };
        let on = t < duration && (!pattern || !(45..100).contains(&t));
        let duty = crust_drivers::peripherals::light::motor(self.enabled && on, self.gain, 255);
        self.pwm.set([duty, 0]);
        if t >= duration {
            self.sequence = None;
        }
    }
    pub fn command(&mut self, op: usize, value: u8, now: u32) -> bool {
        match op {
            0 => {
                self.enabled = value != 0;
                if !self.enabled {
                    self.sequence = None;
                    self.pwm.set([0; 2]);
                }
            }
            1 => self.gain = value,
            2 => return true,
            3 | 4 => self.sequence = Some((now, op == 4)),
            _ => return false,
        }
        self.update(now);
        true
    }
}
