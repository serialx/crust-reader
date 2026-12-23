//! Login and account creation share the progress screen's gate and presentation.
//! They never open a book or allocate native progress records.
use super::*;

#[inline(never)]
fn account(signup: bool, frozen: bool) -> Option<alloc::boxed::Box<ManualSync>> {
    let empty = abi::Text::from_bytes(b"");
    create(
        empty,
        Position::default(),
        &XpEpubSavedProgress {
            xpath: empty,
            percentage: 0.0,
        },
        empty,
        false,
        frozen,
        if signup {
            Screen::SignUp
        } else {
            Screen::Login
        },
    )
}

pub(in crate::app) fn push(signup: bool) -> bool {
    let Some(mut owner) = account(signup, false) else {
        return false;
    };
    // Reserve before Push while the settings row can still report failure.
    // initialize() reuses these commands when the auth screen enters.
    if !owner.commands.get_mut().reserve(6) {
        return false;
    }
    let app = owner.app;
    app.input.borrow_mut().reset();
    app.navigation
        .queue(Transition::Push(Owner::ManualSync(owner.into())));
    true
}

impl ManualSync {
    pub(super) fn finish_auth(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    #[inline(never)]
    pub(super) fn enter_auth(&self) {
        super::super::book_owner::log::message(
            self.app.epub,
            0,
            b"ACT",
            format_args!("Entering activity: KOReaderAuth"),
        );
        if !unsafe { self.initialize() } {
            return self.finish_auth();
        }
        if self.frozen {
            self.app.request(false)
        } else if unsafe { (self.app.epub.wifi_connected)() } != 0 {
            self.auth_joined(false)
        } else if !crate::app::wifi::push_auth_wifi() {
            self.failed_push();
        }
    }
    #[inline(never)]
    pub(in crate::app) fn failed_push(&self) {
        let status = self.tr(STR_MEMORY_ERROR);
        self.model.with(|m| {
            m.state.publish(Phase::Failed as u8, 0);
            m.status = status;
        });
        self.app.request(false);
    }
    #[inline(never)]
    pub(super) fn auth_joined(&self, cancelled: bool) {
        if cancelled {
            self.publish(Phase::Failed as u8, Message::WifiFailed as u32, false);
            self.app.request(false);
            return;
        }
        self.publish(Phase::Authenticating as u8, Message::AuthBusy as u32, false);
        self.app.request(false);
        if self.running.replace(true) {
            return;
        }
        unsafe {
            let http = &*(XP_READER_SYNC.http)();
            let token = guard_enter(http.radio, http.diagnostics);
            xp_ui::koreader::abi::auth((self.screen == Screen::SignUp).into(), &self.services());
            guard_exit(token, http.radio, http.diagnostics);
        }
        self.running.set(false);
    }
    #[inline(never)]
    pub(super) unsafe fn exit_auth(&self) {
        super::super::book_owner::log::message(
            self.app.epub,
            0,
            b"ACT",
            format_args!("Exiting activity: KOReaderAuth"),
        );
        if (self.app.runtime.wifi_active)() != 0 {
            (self.app.epub.wifi_disconnect)(0);
            (self.app.runtime.delay_ms)(30);
            if (XP_READER_SYNC.prepare_home)() {
                let r = self.app.resources;
                r.popup_draw(r.translate(STR_LOADING_POPUP));
                (self.app.epub.restart_reader)(RestartPhase::Finish as u8);
            }
        }
    }
}

#[no_mangle]
extern "C" fn xp_ko_auth_fixture(signup: bool, phase: u8) {
    if let Some(owner) = account(signup, true) {
        let message = if phase == Phase::Failed as u8 {
            Message::WifiFailed
        } else {
            Message::AuthBusy
        };
        owner.publish(phase, message as u32, false);
        owner.app.replace(Owner::ManualSync(owner.into()));
    }
}

#[cfg(all(feature = "chapter-test", not(target_os = "none")))]
#[no_mangle]
extern "C" fn xp_test_ko_auth(signup: bool, cancelled: bool) -> u8 {
    let owner = account(signup, false).unwrap();
    owner.joined(cancelled);
    owner.app.flush_update();
    let phase = owner.model.with(|m| m.state.phase);
    owner.exit();
    phase
}
