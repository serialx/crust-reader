// SAFETY(unsafe_code): The emulator alone calls this launcher on the loop task. It uses the normal session and stack.
use super::settings::section::create;
use crate::app;
use crust_app::settings::{ids::SECTION_CONTROLS, menu::Menu, section::rows::Group};

#[no_mangle]
pub extern "C" fn xp_app_oracle_home_button() -> bool {
    let Some(app) = app::app() else { return false };
    let Some(owner) = create(app, SECTION_CONTROLS, Group::Root, Some(Menu::Home)) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation.replace(owner, app);
    true
}
