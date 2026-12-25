use super::abi::Runtime;

/// Raw contacts, read without an input update.
#[cfg(not(feature = "app-test"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Contacts {
    pub power: bool,
    /// Any other contact. Not known while power is down: the sample stops there.
    pub other: bool,
}
#[cfg(not(feature = "app-test"))]
impl Contacts {
    pub fn any(self) -> bool {
        self.power || self.other
    }
}

impl Runtime {
    /// On touch boards this takes the latched touch edge.
    #[cfg(not(feature = "app-test"))]
    pub(super) unsafe fn contacts(&self) -> Contacts {
        let mut sample = core::mem::MaybeUninit::uninit();
        (self.raw_input_sample)(sample.as_mut_ptr());
        let sample = sample.assume_init();
        let power = sample.power != 0;
        Contacts {
            power,
            other: !power
                && (sample.auxiliary != 0
                    || crate::hal::gpio::xp_hal_input_adc(sample.first, sample.second)),
        }
    }

    pub(super) unsafe fn idle_wait(&self, duration: u32, slice: u32) {
        #[cfg(feature = "app-test")]
        (self.idle_wait)(duration, slice);
        #[cfg(not(feature = "app-test"))]
        {
            let started = (self.now_ms)();
            while (self.now_ms)().wrapping_sub(started) < duration {
                (self.delay_ms)(slice);
                if self.contacts().any() {
                    self.power_saving(0);
                    break;
                }
            }
        }
    }

    pub(super) unsafe fn power_saving(&self, enabled: u8) {
        #[cfg(feature = "app-test")]
        (self.power_saving)(enabled);
        #[cfg(not(feature = "app-test"))]
        {
            let mut context = core::mem::MaybeUninit::uninit();
            (self.power_context)(context.as_mut_ptr());
            let context = context.assume_init();
            crate::hal::power::xp_hal_power_set(context.state, &context.services, enabled != 0);
        }
    }

    pub(super) unsafe fn tilt_update(&self, enabled: u8, orientation: u8, reader: u8) -> u8 {
        #[cfg(feature = "app-test")]
        {
            (self.tilt_update)(enabled, orientation, reader)
        }
        #[cfg(not(feature = "app-test"))]
        {
            let mut context = core::mem::MaybeUninit::uninit();
            (self.tilt_context)(context.as_mut_ptr());
            let context = context.assume_init();
            crate::hal::tilt::xp_hal_tilt_update(
                context.state,
                &context.services,
                enabled,
                orientation,
                reader != 0,
            );
            u8::from(crate::hal::tilt::xp_hal_tilt_take(context.state, 2))
        }
    }

    pub(super) unsafe fn frontlight_state(&self) -> u8 {
        #[cfg(feature = "app-test")]
        {
            (self.frontlight_state)()
        }
        #[cfg(not(feature = "app-test"))]
        {
            u8::from((*((self.light_state)())).is_on())
        }
    }

    pub(super) unsafe fn frontlight_set(&self, enabled: u8) {
        #[cfg(feature = "app-test")]
        (self.frontlight_set)(enabled);
        #[cfg(not(feature = "app-test"))]
        {
            let state = (self.light_state)();
            if crate::hal::xp_hal_light_on(state, enabled != 0) {
                (self.light_output)(crate::hal::xp_hal_light_output(state));
            }
        }
    }
}
