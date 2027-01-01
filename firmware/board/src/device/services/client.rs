use super::*;

unavailable! {
    xp_event_header(Handle,Span,Span);
    xp_event_prepare(Handle,Span,*const c_char,Span,*const c_char,u32,u32,Handle) -> bool = false;
    xp_event_release(Handle);
    xp_event_request(Handle,usize);
    xp_net_addresses(bool,*const c_char,*const c_char);
    xp_net_connected(*const c_char);
    xp_plugin_catalog_prepare(Handle,Handle,Span,Span,Span,usize,*const c_char,Handle);
    xp_prepare_join_network() -> bool = false;
}
