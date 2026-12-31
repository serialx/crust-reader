#[cfg(not(crust_shipping))]
use super::RenderGuard;
use super::{abi, facts, scene::painter::Canvas, App, Diagnostic};
use xp_ui::app::input::HomeAction;

impl abi::Runtime {
    pub(super) unsafe fn save_settings(&self, settings: &abi::Settings) {
        (self.settings_save)(settings);
        #[cfg(not(feature = "app-test"))]
        crate::settings::save::save();
    }
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub allow_sleep_at: u32,
    last_activity: Option<u32>,
    last_input: u32,
    last_memory: u32,
    maximum_loop: u32,
    gauge_pending: bool,
    console_pending: u8,
    screenshot_active: bool,
    applied_slide_action: Option<u8>,
    applied_slide_on: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            allow_sleep_at: 0,
            last_activity: None,
            last_input: 0,
            last_memory: 0,
            maximum_loop: 0,
            gauge_pending: true,
            console_pending: 0,
            screenshot_active: false,
            applied_slide_action: None,
            applied_slide_on: false,
        }
    }
}

#[optimize(speed)]
pub(super) fn run(app: &App) {
    let mut state = app.driver.get();
    iteration(app, &mut state);
    app.driver.set(state);
}

fn now(app: &App) -> u32 {
    app.runtime.clock_ms()
}
fn elapsed(app: &App, since: u32) -> u32 {
    now(app).wrapping_sub(since)
}

// Matches SleepPhase in main.cpp.
#[repr(u8)]
enum SleepPhase {
    Begin,
    #[cfg(not(any(test, feature = "app-test")))]
    Join,
    BeforeSave = 2,
    BeforeSync,
    Finish,
    Upload,
    Release,
}

#[cfg(not(any(test, feature = "app-test")))]
#[inline(never)]
unsafe fn sleep_events(app: &App, timeout: bool, entry: *mut usize) {
    // Queue the activity's session before sleep.enter and finish the metadata
    // visit before opening any outbox.
    app.navigation.prepare_sleep(app);
    let mut info = None::<(i32, i32)>;
    unsafe extern "C" fn progress(ctx: *mut core::ffi::c_void, view: *const abi::Screenshot) {
        // The visitor lends its snapshot only for this call.
        let view = &*view;
        if view.reader_type != 0 {
            *ctx.cast::<Option<(i32, i32)>>() =
                Some((view.progress_percent, view.end_progress_percent));
        }
    }
    unsafe {
        super::screenshot_info(progress, core::ptr::addr_of_mut!(info).cast());
        app.epub.emit_sleep(info);
        if ((app.epub.wifi_connected)() != 0 || crate::plugin::drain::wants_connect())
            && (app.runtime.sleep_enter)(timeout, entry, SleepPhase::Join as u8)
        {
            crate::plugin::drain::before_sleep();
        }
    }
}

fn sleep(app: &App, timeout: bool) {
    // The native lock and network live across delivery and the state save,
    // including a failed save.
    unsafe {
        app.runtime.frontlight_set(0);
        let mut entry = core::mem::MaybeUninit::<usize>::uninit();
        (app.runtime.sleep_enter)(timeout, entry.as_mut_ptr(), SleepPhase::Begin as u8);
        #[cfg(not(any(test, feature = "app-test")))]
        sleep_events(app, timeout, entry.as_mut_ptr());
        (app.runtime.sleep_enter)(timeout, entry.as_mut_ptr(), SleepPhase::BeforeSave as u8);
        #[cfg(not(test))]
        crate::settings::save::save_sleep_state();
        if (app.runtime.sleep_enter)(timeout, entry.as_mut_ptr(), SleepPhase::BeforeSync as u8) {
            #[cfg(not(any(test, feature = "app-test")))]
            app.prepare_sleep_sync();
        }
        #[cfg(not(any(test, feature = "app-test")))]
        super::exchange::sleep(
            app.runtime,
            timeout,
            SleepPhase::Upload as u8,
            SleepPhase::Release as u8,
        );
        (app.runtime.sleep_enter)(timeout, entry.as_mut_ptr(), SleepPhase::Finish as u8);
    }
}

fn toggle_light(app: &App, settings: &mut abi::Settings) {
    if unsafe { (app.runtime.frontlight_present)() } == 0 {
        return;
    }
    let on = unsafe { app.runtime.frontlight_state() } == 0;
    settings.frontlight_on = u8::from(on);
    unsafe {
        app.runtime.frontlight_set(u8::from(on));
        app.runtime.save_settings(settings);
    }
    app.report(Diagnostic::ToggleLight(on));
}

fn slide_switch(
    app: &App,
    state: &mut State,
    frame: &abi::MappedSnapshot,
    settings: &mut abi::Settings,
) {
    if frame.has_switch == 0 {
        return;
    }
    let on = frame.switch_on != 0;
    if state.applied_slide_action == Some(settings.slide_action) && state.applied_slide_on == on {
        return;
    }
    state.applied_slide_action = Some(settings.slide_action);
    state.applied_slide_on = on;
    match settings.slide_action {
        1 => {
            if (settings.screen_inverted != 0) == on {
                return;
            }
            settings.screen_inverted = u8::from(on);
        }
        2 => {
            if (settings.touch_reader != 0) == on {
                return;
            }
            settings.touch_reader = u8::from(on);
        }
        _ => {
            if unsafe { (app.runtime.frontlight_present)() } == 0
                || ((unsafe { app.runtime.frontlight_state() } != 0) == on
                    && (settings.frontlight_on != 0) == on)
            {
                return;
            }
            unsafe { app.runtime.frontlight_set(u8::from(on)) };
            settings.frontlight_on = u8::from(on);
        }
    }
    unsafe { app.runtime.save_settings(settings) };
    app.request(false);
    app.report(Diagnostic::SlideSwitch(on));
}

fn poll_display(app: &App, state: &mut State, input: bool, blocked: bool, fading_fix: u8) {
    if input {
        state.last_input = now(app);
    }
    #[cfg(not(feature = "app-test"))]
    unsafe {
        let idle_due = blocked && elapsed(app, state.last_input) >= 30_000;
        (app.runtime.display_poll)(fading_fix, u8::from(idle_due));
    }
    #[cfg(feature = "app-test")]
    let _ = (blocked, fading_fix);
}

enum Dispatch {
    Done,
    Sleep {
        timeout: bool,
    },
    Exclusive {
        input: bool,
        fading_fix: u8,
    },
    Activity {
        started: u32,
        last_activity: u32,
        idle_power_saving: u32,
    },
}

// Release the input snapshot and settings before entering sleep or an activity.
#[inline(never)]
fn prepare(app: &App, state: &mut State) -> Dispatch {
    let started = now(app);
    let mut settings = app.settings();
    let frame = app.poll_input(settings.short_power == 1);
    let current = unsafe { facts() };
    let scene = abi::BleScene {
        visit: current.visit,
        r#where: if current.remote_context != 0 {
            1
        } else if current.foreground_home_shown != 0 {
            3
        } else {
            0
        },
        page_shown: u8::from(current.remote_context != 0 || current.foreground_home_shown != 0),
        storage_busy: current.exclusive_storage,
        wifi_on: 0,
    };
    let remote_acted = unsafe { app.runtime.ble_tick(&scene) } != 0;
    let input = frame.any_pressed != 0
        || frame.any_released != 0
        || frame.touch_activity != 0
        || remote_acted;
    if current.exclusive_storage != 0 {
        return Dispatch::Exclusive {
            input,
            fading_fix: settings.fading_fix,
        };
    }
    slide_switch(app, state, &frame, &mut settings);
    let tilt_activity = unsafe {
        app.runtime.tilt_update(
            settings.tilt,
            settings.reader_orientation,
            current.reader_in_stack,
        )
    } != 0;
    if state.gauge_pending {
        #[cfg(crust_shipping)]
        let guard = crust_platform::try_render_lock();
        #[cfg(not(crust_shipping))]
        let guard = {
            let token = unsafe { (app.runtime.render_try_lock)() };
            (!token.is_null()).then(|| RenderGuard {
                token,
                runtime: app.runtime,
            })
        };
        if let Some(_guard) = guard {
            state.gauge_pending = unsafe { (app.runtime.battery_capacity_step)() } != 0;
        }
    }
    #[cfg(feature = "app-test")]
    unsafe {
        (app.runtime.fading_fix)(settings.fading_fix)
    };
    if elapsed(app, state.last_memory) >= 10_000 {
        unsafe { (app.runtime.memory_diagnostic)() };
        state.last_memory = now(app);
    }
    state.console_pending = unsafe { (app.runtime.console_service)(state.console_pending) };
    let prevent_sleep = unsafe { facts() }.prevent_sleep != 0;
    let user_input = input || tilt_activity;
    poll_display(app, state, user_input, prevent_sleep, settings.fading_fix);
    let last_activity = state.last_activity.get_or_insert_with(|| now(app));
    if user_input || prevent_sleep {
        *last_activity = now(app);
        unsafe { app.runtime.power_saving(0) };
    }
    if frame.power_held != 0 && frame.physical_down != 0 {
        if !state.screenshot_active {
            state.screenshot_active = true;
            let _guard = <App as xp_ui::app::Services<super::Owner>>::render_lock(app);
            super::take_screenshot(app.runtime);
        }
        return Dispatch::Done;
    }
    if state.screenshot_active {
        if frame.power_held != 0 {
            return Dispatch::Done;
        }
        state.screenshot_active = false;
        if frame.power_released != 0 {
            return Dispatch::Done;
        }
    }
    let power = app.input.borrow().power.frame;
    if power.consumed && !power.hold_sleep {
        return Dispatch::Done;
    }
    if settings.is_papermono != 0 && started < state.allow_sleep_at {
        app.input.borrow_mut().power.begin(false, false);
    } else if power.click_sleep {
        return Dispatch::Sleep { timeout: false };
    }
    let sleep_timeout = crate::settings::xp_setting_sleep_ms(settings.sleep_minutes as u8);
    if sleep_timeout > 0 && elapsed(app, *last_activity) >= sleep_timeout {
        app.report(Diagnostic::AutoSleep(sleep_timeout));
        return Dispatch::Sleep { timeout: true };
    }
    let awaiting_click = settings.can_double_power != 0
        && settings.double_power != 0
        && settings.short_power == 1
        && frame.power_held_ms <= 300;
    if !awaiting_click && now(app) >= state.allow_sleep_at && power.hold_sleep {
        if frame.physical_down != 0 {
            return Dispatch::Done;
        }
        app.report(Diagnostic::PowerHeld(frame.power_held_ms));
        return Dispatch::Sleep { timeout: false };
    }
    if power.consumed {
        return Dispatch::Done;
    }
    if settings.is_papermono != 0
        && matches!(settings.short_power, 0 | 1)
        && started >= state.allow_sleep_at
        && power.single
    {
        return Dispatch::Sleep { timeout: false };
    }
    let home_action = app.input.borrow().action();
    if home_action == HomeAction::ToggleFrontlight {
        toggle_light(app, &mut settings);
    }
    if home_action == HomeAction::Refresh || settings.short_power == 3 && power.single {
        app.report(Diagnostic::ManualRefresh);
        if !app.forced_refresh() {
            let _guard = <App as xp_ui::app::Services<super::Owner>>::render_lock(app);
            Canvas(app.resources).refresh(xp_ui::scene::Refresh::Half);
        }
    }
    if frame.usb_changed != 0 && unsafe { facts() }.reader_in_stack == 0 {
        app.request(false);
    }
    Dispatch::Activity {
        started,
        last_activity: *last_activity,
        idle_power_saving: settings.idle_power_saving,
    }
}

#[optimize(speed)]
fn iteration(app: &App, state: &mut State) {
    let (started, last_activity, idle_power_saving) = match prepare(app, state) {
        Dispatch::Done => return,
        Dispatch::Sleep { timeout } => return sleep(app, timeout),
        Dispatch::Exclusive { input, fading_fix } => {
            app.activity_loop();
            finish_exclusive(app, state, input, fading_fix);
            return;
        }
        Dispatch::Activity {
            started,
            last_activity,
            idle_power_saving,
        } => (started, last_activity, idle_power_saving),
    };
    let activity_started = now(app);
    app.activity_loop();
    let activity_duration = elapsed(app, activity_started);
    // Synchronous transfers can outlast the sleep timeout.
    let last_activity = last_activity.wrapping_add(activity_duration);
    state.last_activity = Some(last_activity);
    let duration = elapsed(app, started);
    if duration > state.maximum_loop {
        state.maximum_loop = duration;
        if duration > 50 {
            app.report(Diagnostic::LoopMaximum {
                total: duration,
                activity: activity_duration,
            });
        }
    }
    idle(app, last_activity, idle_power_saving);
}

// Keep the storage wait and its delay callback separate from sleep dispatch.
#[inline(never)]
fn finish_exclusive(app: &App, state: &mut State, input: bool, fading_fix: u8) {
    let prevent_sleep = unsafe { facts() }.prevent_sleep != 0;
    poll_display(app, state, input, prevent_sleep, fading_fix);
    unsafe {
        app.runtime.power_saving(u8::from(!prevent_sleep));
        app.runtime.wait_ms(if prevent_sleep { 10 } else { 50 });
    }
}

#[inline(never)]
fn idle(app: &App, last_activity: u32, idle_power_saving: u32) {
    #[cfg(crust_shipping)]
    let guard = crust_platform::try_render_lock();
    #[cfg(not(crust_shipping))]
    let guard = {
        let token = unsafe { (app.runtime.render_try_lock)() };
        (!token.is_null()).then(|| RenderGuard {
            token,
            runtime: app.runtime,
        })
    };
    let Some(guard) = guard else {
        app.runtime.wait_ms(10);
        return;
    };
    let skip_delay = app.skip_delay();
    drop(guard);
    if skip_delay {
        unsafe {
            app.runtime.power_saving(0);
            #[cfg(crust_shipping)]
            crust_platform::yield_task();
            #[cfg(not(crust_shipping))]
            (app.runtime.yield_task)();
        }
    } else if elapsed(app, last_activity) >= idle_power_saving
        && app.snapshot(false, false, false).cpu_hold == 0
    {
        unsafe {
            app.runtime.power_saving(1);
            app.runtime.idle_wait(50, 10);
        }
    } else {
        app.runtime.wait_ms(10);
    }
}
