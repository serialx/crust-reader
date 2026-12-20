//! Socket adapter for lib/hal/HalWebSocket.h. No socket operation
//! retains a pointer or calls the application. All timeouts here are zero.
use xp_core::web_wire::session::{Clock, Fault, Io, Sockets};

#[derive(Default)]
#[repr(C)]
pub struct Peer {
    address: u32,
    port: u16,
}

extern "C" {
    fn hal_web_listen(port: u16) -> i32;
    fn hal_web_accept(listener: i32, no_delay: bool) -> i32;
    fn hal_web_no_delay(fd: i32, enabled: bool) -> i32;
    fn hal_web_connected(fd: i32) -> i32;
    fn hal_web_readable(fd: i32, timeout: u32) -> i32;
    fn hal_web_available(fd: i32) -> i32;
    fn hal_web_receive(fd: i32, data: *mut u8, n: usize, timeout: u32) -> i32;
    fn hal_web_send(fd: i32, data: *const u8, n: usize, timeout: u32) -> i32;
    fn hal_web_udp(port: u16) -> i32;
    fn hal_web_receive_from(fd: i32, data: *mut u8, n: usize, peer: *mut Peer) -> i32;
    fn hal_web_send_to(fd: i32, data: *const u8, n: usize, peer: *const Peer) -> i32;
    fn hal_web_copy_file(fd: i32, path: *const core::ffi::c_char) -> bool;
    fn hal_web_shutdown(fd: i32) -> i32;
    fn hal_web_close(fd: i32) -> i32;
}
fn result(n: i32) -> Io<i32> {
    match n {
        0.. => Ok(n),
        -2 => Err(Fault::Again),
        -3 => Err(Fault::Disconnected),
        _ => Err(Fault::Failed),
    }
}
pub struct Network<C>(pub C);
impl<C: Clock> Clock for Network<C> {
    fn phase(&self, phase: xp_core::web_wire::session::Phase) {
        self.0.phase(phase)
    }

    fn now(&self) -> u32 {
        self.0.now()
    }
    fn delay(&self, n: u32) {
        self.0.delay(n)
    }
    fn yield_task(&self) {
        self.0.yield_task()
    }
}
// SAFETY: scalar calls pass only socket handles from this backend. Each
// buffer and peer below is borrowed for exactly the synchronous HAL call.
impl<C: Clock> Sockets for Network<C> {
    type Handle = i32;
    type Peer = Peer;
    fn listen(&self, p: u16) -> Io<i32> {
        result(unsafe { hal_web_listen(p) })
    }
    fn accept(&self, l: i32, no_delay: bool) -> Io<i32> {
        result(unsafe { hal_web_accept(l, no_delay) })
    }
    fn no_delay(&self, f: i32) -> Io<()> {
        result(unsafe { hal_web_no_delay(f, true) }).map(|_| ())
    }
    fn connected(&self, f: i32) -> bool {
        unsafe { hal_web_connected(f) == 1 }
    }
    fn readable(&self, f: i32) -> Io<bool> {
        Ok(result(unsafe { hal_web_readable(f, 0) })? > 0)
    }
    fn available(&self, f: i32) -> Io<usize> {
        Ok(result(unsafe { hal_web_available(f) })? as usize)
    }
    fn receive(&self, f: i32, b: &mut [u8]) -> Io<usize> {
        Ok(result(unsafe { hal_web_receive(f, b.as_mut_ptr(), b.len(), 0) })? as usize)
    }
    fn send(&self, f: i32, b: &[u8]) -> Io<usize> {
        Ok(result(unsafe { hal_web_send(f, b.as_ptr(), b.len(), 0) })? as usize)
    }
    fn copy_file(&self, f: i32, path: &core::ffi::CStr) -> bool {
        unsafe { hal_web_copy_file(f, path.as_ptr()) }
    }
    fn shutdown(&self, f: i32) -> Io<()> {
        result(unsafe { hal_web_shutdown(f) }).map(|_| ())
    }
    fn close(&self, f: i32) {
        unsafe {
            hal_web_close(f);
        }
    }
    fn udp(&self, p: u16) -> Io<i32> {
        result(unsafe { hal_web_udp(p) })
    }
    fn receive_from(&self, f: i32, b: &mut [u8], p: &mut Peer) -> Io<usize> {
        Ok(result(unsafe { hal_web_receive_from(f, b.as_mut_ptr(), b.len(), p) })? as usize)
    }
    fn send_to(&self, f: i32, b: &[u8], p: &Peer) -> Io<usize> {
        Ok(result(unsafe { hal_web_send_to(f, b.as_ptr(), b.len(), p) })? as usize)
    }
}
