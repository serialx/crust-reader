"""Run the firmware text recorder in host font fixtures. Host bytes are never in flash."""


def record_ui_text(source):
    gate = '#[cfg(all(feature = "display-uc8253", target_os = "none"))]'
    flash = "crate::app::text_paint::XP_APP_TEXT_FACTS.flash,"
    assert source.count(gate) == 1 and source.count(flash) == 2
    source = source.replace(gate, '#[cfg(feature = "display-uc8253")]')
    source = source.replace(flash, 'host_flash,') + '\nextern "C" fn host_flash(_: *const u8) -> bool { false }\n'
    return source
