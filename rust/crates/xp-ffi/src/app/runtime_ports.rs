use super::abi::Runtime;

impl Runtime {
    pub(super) fn clock_ms(&self) -> u32 {
        #[cfg(crust_shipping)]
        return crust_platform::now_ms();
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.now_ms)()
        }
    }

    pub(super) fn wait_ms(&self, ms: u32) {
        #[cfg(crust_shipping)]
        crust_platform::delay_ms(ms);
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.delay_ms)(ms)
        }
    }

    /// Whether a button or the screen is touched, read without an input update.
    /// On touch boards this takes the latched touch edge.
    #[cfg(not(feature = "app-test"))]
    pub(super) unsafe fn contact(&self) -> bool {
        let mut sample = core::mem::MaybeUninit::uninit();
        (self.raw_input_sample)(sample.as_mut_ptr());
        let sample = sample.assume_init();
        sample.power != 0
            || sample.auxiliary != 0
            || crate::hal::gpio::xp_hal_input_adc(sample.first, sample.second)
    }

    pub(super) unsafe fn idle_wait(&self, duration: u32, slice: u32) {
        #[cfg(feature = "app-test")]
        (self.idle_wait)(duration, slice);
        #[cfg(not(feature = "app-test"))]
        {
            let started = self.clock_ms();
            while self.clock_ms().wrapping_sub(started) < duration {
                self.wait_ms(slice);
                if self.contact() {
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
