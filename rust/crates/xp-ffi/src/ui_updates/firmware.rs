use crate::{ota, web_jobs::flash};
use core::ffi::c_char;
#[cfg(not(crust_shipping))]
use core::{ffi::c_void, mem::MaybeUninit};
#[cfg(not(crust_shipping))]
use xp_ui::updates::state::{Event, Firmware, State};

#[repr(C)]
pub(crate) struct ReleaseCheck {
    pub(crate) api: ota::Services,
    pub(crate) state: *mut ota::State,
    pub(crate) current: *const c_char,
}
#[repr(C)]
pub(crate) struct ReleaseInstall {
    pub(crate) api: ota::Services,
    pub(crate) state: *mut ota::State,
}
#[repr(C)]
pub(crate) struct ImageValidation {
    pub(crate) api: flash::Services,
    pub(crate) limit: usize,
}
#[repr(C)]
pub(crate) struct ImageWrite {
    pub(crate) api: flash::Services,
    pub(crate) boot: ota::BootServices,
}
#[cfg(not(crust_shipping))]
type Prepare<T> = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut T);
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Binding {
    activity: *mut c_void,
    mutex: *mut c_void,
    lock: unsafe extern "C" fn(*mut c_void, bool),
    check: Option<Prepare<ReleaseCheck>>,
    install: Option<Prepare<ReleaseInstall>>,
    validate: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut ImageValidation) -> bool>,
    write: Option<Prepare<ImageWrite>>,
    destroy: unsafe extern "C" fn(*mut c_void),
    result: u32,
}

// Native constructors check size and alignment. Use separate frames so
// network downloads never carry the SHA context or file handle.
#[cfg(not(crust_shipping))]
#[inline(never)]
unsafe fn check(b: &Binding, prepare: Prepare<ReleaseCheck>) -> u32 {
    let mut ctx = MaybeUninit::<[usize; 7]>::uninit();
    let mut job = MaybeUninit::uninit();
    let ptr = ctx.as_mut_ptr().cast();
    prepare(b.activity, ptr, job.as_mut_ptr());
    let job = job.assume_init();
    let result = ota::xp_ota_check(job.state, &job.api, job.current);
    (b.destroy)(ptr);
    result
}

#[cfg(not(crust_shipping))]
#[inline(never)]
unsafe fn install(b: &Binding, prepare: Prepare<ReleaseInstall>) -> u32 {
    let mut ctx = MaybeUninit::<[usize; 7]>::uninit();
    let mut job = MaybeUninit::uninit();
    let ptr = ctx.as_mut_ptr().cast();
    prepare(b.activity, ptr, job.as_mut_ptr());
    let job = job.assume_init();
    let result = ota::xp_ota_install(job.state, &job.api);
    (b.destroy)(ptr);
    result
}

#[cfg(not(crust_shipping))]
#[inline(never)]
unsafe fn validate(b: &Binding) -> u32 {
    let mut ctx = MaybeUninit::<[u64; 24]>::uninit();
    let mut job = MaybeUninit::uninit();
    let ptr = ctx.as_mut_ptr().cast();
    let Some(prepare) = b.validate else {
        return u32::MAX;
    };
    if !prepare(b.activity, ptr, job.as_mut_ptr()) {
        return u32::MAX;
    }
    let job = job.assume_init();
    let result = flash::xp_flash_validate(&job.api, job.limit);
    (b.destroy)(ptr);
    result
}

#[cfg(not(crust_shipping))]
#[inline(never)]
unsafe fn write(b: &Binding, prepare: Prepare<ImageWrite>) -> u32 {
    let mut ctx = MaybeUninit::<[u64; 24]>::uninit();
    let mut job = MaybeUninit::uninit();
    let ptr = ctx.as_mut_ptr().cast();
    prepare(b.activity, ptr, job.as_mut_ptr());
    let job = job.assume_init();
    // Removable media can change while confirmation is on screen.
    let result = flash::xp_flash_run(&job.api, false, &job.boot);
    (b.destroy)(ptr);
    result
}

/// # Safety
/// A null binding requires an exclusively borrowed model. Otherwise the
/// loop owns the activity through return. Its lock protects the model and
/// prepare fills one job borrowing only the supplied storage and activity.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_updates_result(
    state: *mut State,
    event: u8,
    a: u32,
    b: u32,
    binding: *mut Binding,
) -> u8 {
    let Some(binding) = binding.as_mut() else {
        return super::ffi::service(state, event, a, b);
    };
    (binding.lock)(binding.mutex, true);
    let (action, work) = match (state.as_mut(), Event::from_byte(event)) {
        (Some(s), Some(e)) if s.valid() => {
            let work = s.firmware(e, a, b);
            (s.service(e, a, b), work)
        }
        _ => (0, None),
    };
    (binding.lock)(binding.mutex, false);
    binding.result = match work {
        Some(Firmware::Check) => binding.check.map_or(u32::MAX, |f| check(binding, f)),
        Some(Firmware::Install) => binding.install.map_or(u32::MAX, |f| install(binding, f)),
        Some(Firmware::Validate) => validate(binding),
        Some(Firmware::Write) => binding.write.map_or(u32::MAX, |f| write(binding, f)),
        None => u32::MAX,
    };
    action
}
