use super::*;

unavailable! {
    xp_update_active(*const c_char) -> bool = false;
    xp_update_cache_close(Handle,Handle,u32,u32);
    xp_update_cache_next(Handle,*mut u8,*mut bool) -> bool = false;
    xp_update_cache_open(Handle) -> bool = false;
    xp_update_cache_remove(*const u8) -> bool = false;
    xp_update_check(Handle,Handle,Handle);
    xp_update_close_manifest(Handle,Handle);
    xp_update_crc(*const c_char,*mut u32) -> bool = false;
    xp_update_delete(*const c_char,*mut bool) -> bool = false;
    xp_update_directory(*const c_char,*const c_char) -> bool = false;
    xp_update_end_flash(Handle);
    xp_update_end_ota(Handle);
    xp_update_end_probe(Handle);
    xp_update_filename(*const c_char,*const c_char,*const c_char,*mut c_char);
    xp_update_fixture_data(Handle,u8,u8) -> bool = false;
    xp_update_install(Handle,Handle,Handle,ReadOnly,Handle);
    xp_update_magic(*const c_char) -> bool = false;
    xp_update_matches(*const c_char,u32) -> bool = false;
    xp_update_newer(Handle) -> bool = false;
    xp_update_open_manifest(Handle,Handle,Handle) -> bool = false;
    xp_update_ota_url(Handle,bool) -> ReadOnly = Default::default();
    xp_update_partition() -> u32 = 0;
    xp_update_probe(Handle,*const u8,*mut u32) -> bool = false;
    xp_update_sizes(Handle,*mut u32,*mut u32);
    xp_update_station();
    xp_update_url() -> *const c_char = Default::default();
    xp_update_validation(Handle,Handle,*const u8,u32);
    xp_update_write(Handle,Handle,*const u8,ReadOnly,Handle);
}

#[unsafe(no_mangle)]
extern "C" fn xp_update_restart() -> ! {
    super::super::board_restart()
}
