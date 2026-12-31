"""Exact bindings from the frozen route ledger to today's platform symbols."""

BEGIN = "ActivityManager::begin(XpAppRuntime const&)::"
ALLOC = "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc"
UNLOCK = BEGIN + "{lambda(void*)#8}::_FUN(void*)"
RESOURCES = "rustAppResources(GfxRenderer&, MappedInputManager&)::"
REQUEST = RESOURCES + "{lambda(unsigned char, unsigned int)#1}::_FUN(unsigned char, unsigned int)"
RETURN = RESOURCES + "{lambda(unsigned char, unsigned char*)#1}::_FUN(unsigned char, unsigned char*)"
# A folded Option drop forwards the strip to Buffer::drop on this build.
BUFFER_ALLOCATE = "<xp_ffi::app::resources::Buffer>::allocate"
BUFFER_DROP = "<crust_platform::Buffer as core::ops::drop::Drop>::drop"
BUFFER_PATHS = {
    ("<xp_ffi::app::epub::children::commands::Commands>::reserve", REQUEST): [BUFFER_ALLOCATE],
    ("<xp_ffi::app::epub::render_resources::Slot>::release", RETURN): [
        "core::ptr::drop_glue::<core::option::Option<xp_ffi::page_render::gray::GrayPlan>>",
        BUFFER_DROP,
    ],
}
MOVED = {
    "<xp_ffi::app::epub::children::percent::Labels>::paint":
        "<xp_ffi::app::scene::painter::Binding>::new::paint::<xp_ffi::app::epub::children::percent::Labels>",
    "<xp_ffi::app::epub::children::qr::Drawing>::paint":
        "<xp_ffi::app::scene::painter::Binding>::new::paint::<xp_ffi::app::epub::children::qr::Drawing>",
    ALLOC: "<crust_sys::InternalHeap as core::alloc::global::GlobalAlloc>::alloc",
    UNLOCK: "xp_platform_render_unlock",
    BEGIN + "{lambda()#1}::_FUN()": "xp_platform_render_lock",
    BEGIN + "{lambda()#2}::_FUN()": "xp_platform_render_try_lock",
    BEGIN + "{lambda()#3}::_FUN()": "xp_platform_render_owned",
    BEGIN + "{lambda()#4}::_FUN()": "xp_platform_model_lock",
    BEGIN + "{lambda()#5}::_FUN()": "xp_platform_model_unlock",
    BEGIN + "{lambda()#6}::_FUN()": "xp_platform_notify_render",
}


ALLOCATOR = MOVED[ALLOC]
MODEL_LOCK = MOVED[BEGIN + "{lambda()#4}::_FUN()"]
MODEL_UNLOCK = MOVED[BEGIN + "{lambda()#5}::_FUN()"]


def current(name):
    return MOVED.get(name, name)


def bind(routes, edges):
    for route in routes.values():
        chain = route["segments"]
        # Only the specified owners moved. Keep the original callback for other users.
        steps = []
        for i, name in enumerate(chain):
            path = BUFFER_PATHS.get((chain[i - 1], name)) if i else None
            steps.extend(path or [current(name)])
        route["segments"] = steps
    for edge in edges:
        # dispatch.json still names the original typed callback.
        if edge["callee"] in MOVED:
            edge["logical_target"] = edge["callee"]
        for key in ("caller", "callee"):
            edge[key] = current(edge[key])
