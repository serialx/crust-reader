use super::{abi, App, Feedback, HomeAction, HomeBindings, HomeContact};

#[cfg(not(feature = "app-test"))]
#[repr(u8)]
// Send in order; only Poll returns a sample. Feedback returns zero.
enum PollPhase {
    Poll,
    Feedback,
}

impl App {
    pub(super) fn poll_input(&self, shared_power: bool) -> abi::MappedSnapshot {
        #[cfg(feature = "app-test")]
        unsafe {
            (self.runtime.input_shared_power_mode)(u8::from(shared_power));
        }
        #[cfg(not(feature = "app-test"))]
        self.poll_edges(shared_power, false);
        self.snapshot(true, false, false)
    }

    /// mappedInput.update(true): a poll inside a transfer. The configured action
    /// of this frame stays visible and is also kept for the next driver poll.
    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    pub(super) fn poll_deferred(&self) {
        self.poll_edges(self.settings().short_power == 1, true);
    }

    #[cfg(not(feature = "app-test"))]
    fn poll_edges(&self, shared_power: bool, defer: bool) {
        unsafe {
            let sample = (self.runtime.input_poll)(PollPhase::Poll as u8, u8::from(shared_power));
            crate::hal::gpio::xp_hal_input_update(sample.state, sample.buttons, sample.usb);
            (self.runtime.input_poll)(PollPhase::Feedback as u8, 0);
            self.input_polled(defer);
            super::buttons::finish();
        }
    }

    #[inline(never)]
    pub(super) fn snapshot(
        &self,
        poll: bool,
        full_buttons: bool,
        consume_release: bool,
    ) -> abi::MappedSnapshot {
        let mut output = core::mem::MaybeUninit::uninit();
        // SAFETY: The host callback fills the entire record. On device we
        // initialize it before any probe and lend only this frame to the
        // native tail. Neither path keeps a pointer after returning.
        unsafe {
            #[cfg(feature = "app-test")]
            (self.runtime.input_mapped_snapshot)(
                u8::from(poll),
                u8::from(full_buttons),
                u8::from(consume_release),
                output.as_mut_ptr(),
            );
            #[cfg(not(feature = "app-test"))]
            {
                let frame = output.write(abi::MappedSnapshot::default());
                let home = self.input.borrow().action() as u8;
                if full_buttons {
                    self.epub.sample_buttons(home, &mut frame.input);
                }
                if consume_release {
                    frame.suppressed_release = u8::from(super::buttons::consume());
                }
                (self.runtime.input_mapped_query)(
                    u8::from(poll),
                    u8::from(full_buttons),
                    u8::from(consume_release),
                    home,
                    frame,
                );
            }
            output.assume_init()
        }
    }

    #[optimize(speed)]
    pub(super) fn input_polled(&self, defer: bool) {
        let frame = self.snapshot(false, false, false);
        let settings = self.settings();
        let action = |value| HomeAction::try_from(value).unwrap_or(HomeAction::Ignore);
        let bindings = HomeBindings {
            tap: action(settings.home_tap),
            double_tap: action(settings.home_double),
            long_press: action(settings.home_long),
        };
        let contact = (frame.has_home_key != 0).then_some(HomeContact {
            tapped: frame.home_key_tapped != 0,
            long_pressed: frame.home_key_long_pressed != 0,
            swiped: frame.input.swipe != 0,
            pressed: frame.home_key_pressed != 0,
        });
        let feedback =
            self.input
                .borrow_mut()
                .sample_contact(frame.input.now_ms, contact, bindings);
        match feedback {
            Feedback::None => {}
            Feedback::Tap => unsafe { (self.runtime.touch_feedback)(0) },
            Feedback::LongPress => unsafe { (self.runtime.touch_feedback)(1) },
        }
        let mut input = self.input.borrow_mut();
        let double = if settings.can_double_power != 0 {
            settings.double_power
        } else {
            0
        };
        let action = input.power.update(
            xp_ui::app::power::Sample {
                now: frame.input.now_ms,
                held: frame.power_held != 0,
                physical: frame.power_physical != 0,
                released: frame.power_released != 0,
                shared_release: frame.shared_confirm_release != 0,
                duration: frame.power_held_ms,
                down: frame.physical_down != 0,
            },
            settings.power_duration,
            settings.short_power,
            double,
            defer,
        );
        if double != 0 {
            input.classified_action(action);
        }
        input.finish_frame(action, defer);
        #[cfg(not(feature = "app-test"))]
        unsafe {
            (self.runtime.input_power_suppressed)(u8::from(input.power.suppressed()))
        };
    }
}
