"""Compile source slices without SDK includes. The reference never reads live bodies."""

import hashlib
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FROZEN = HERE / "frozen"
ABI = "rust/crates/xp-ffi/src"
UI = "rust/crates/xp-ui/src"


def between(source, first, end=None):
    start = source.index(first)
    return source[start:source.index(end, start) if end else None]


def function(source, start, indent=""):
    return between(source, start, "\n" + indent + "}") + "\n" + indent + "}\n"


def slices(read):
    main = read("src/main.cpp")
    yield "constants.inc", between(main, "constexpr uint32_t SILENT_REBOOT_MAGIC", "\n// Latched true")
    yield "display.inc", function(main, "void setupDisplayAndFonts(bool seamless = false) {")
    yield "setup.inc", between(main, "void setup() {")
    for name in ("ActivityManager.h", "ActivityManager.cpp", "Activity.h", "Activity.cpp",
                 "RenderLock.h", "RustActivityAdapter.h", "RustActivityAdapter.cpp"):
        yield name, read("src/activities/" + name)
    yield "ScreenshotInfo.h", read("src/util/ScreenshotInfo.h")
    yield "SettingsSection.h", read("src/activities/settings/SettingsSection.h")
    images = read(ABI + "/page_render/images.rs")
    yield "size.rs", between(images, "#[repr(C)]\n#[derive(Default)]\npub(crate) struct ViewerSize",
                             '#[cfg(not(feature = "app-test"))]\npub(crate) enum ViewerOutput') + "type Size = ViewerSize;\n"
    # Only the row/model conversion is simulated. Keep each native migration
    # decision, including the call that requests the deferred save.
    for label, path, call in (
        ("settings", "src/CrossPointSettings.cpp", "xp_settings_read("),
        ("sync", "lib/KOReaderSync/KOReaderCredentialStore.cpp", "xp_sync_store_load("),
    ):
        yield label + ".inc", between(read(path), "  if (" + call, "\n}") + "\n"
    sync = read("lib/KOReaderSync/KOReaderCredentialStore.cpp")
    yield "sync_load.inc", function(sync, "void load() {")
    yield "sync_migrate.inc", function(sync, "bool File::migrate() {").replace("std::mutex", "StoreLock")
    store = read("lib/Serialization/PersistableStore.h")
    credentials = read(ABI + "/settings/browser.rs")
    startup = (HERE / "Credentials.rs").read_text()
    startup += between(credentials, "struct Guard(StoreKind);", "    pub(in crate::settings) fn parse")
    startup += between(credentials, "    pub(crate) fn load(self)", "// ---- OPDS tokens")
    startup += between(read(ABI + "/settings.rs"), '#[no_mangle]\npub extern "C" fn xp_servers_load',
                       '#[no_mangle]\npub extern "C" fn xp_store_string_length')
    yield "credentials.rs", startup
    wire = read(ABI + "/settings.rs")
    yield "store.inc", store
    if "xp_store_begin_load(" in store:
        # STORE2 B splits the same transaction into a begin and a finish.
        native = read("lib/Serialization/PersistableStore.cpp")
        yield "locks.inc", (function(native, 'extern "C" void xp_store_acquire(')
                            + function(native, 'extern "C" bool xp_store_release('))
        yield "load.rs", between(wire, "/// Opaque native record", '#[path = "settings/codec.rs"]')
    else:
        yield "load.rs", function(wire, '#[no_mangle]\npub unsafe extern "C" fn xp_store_load(')
    yield "app.rs", read(UI + "/app/mod.rs")
    yield "runtime.rs", read(UI + "/runtime.rs")
    yield "runtime_ffi.rs", read(UI + "/runtime_ffi.rs")
    yield "model.rs", between(read(UI + "/model.rs"), "#[repr(C)]", "pub const SWIPE_UP")
    dispatcher = read(ABI + "/app/mod.rs")
    yield "guard.rs", function(dispatcher, "impl Drop for RenderGuard {")
    yield "remote.rs", function(dispatcher, "    fn remote_click(&self,", "    ")
    yield "idle.rs", function(read(ABI + "/app/driver.rs"), "fn idle(app:")


def reference():
    for line in (HERE / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split()
        data = (FROZEN / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError("Changed frozen J5a source " + name)
        yield name.removesuffix(".txt"), data.decode()


def replace(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Expected exactly one mutation site: " + before)
    return source.replace(before, after)


def plant(src):
    # Never edit the checkout. Each switch changes just one path in a third executable.
    locale = "I18N.setLanguage(static_cast<Language>(SETTINGS.language));"
    boot = replace(src["setup.inc"], locale + "\n  KOREADER_STORE.loadFromFile();",
                   f"if (fault != 1) {locale}\n  KOREADER_STORE.loadFromFile();\n  if (fault == 1) {locale}")
    boot = replace(boot, "const bool isSharedBackPower =",
                   "if (fault == 3) mappedInputManager.isPressed(MappedInputManager::Button::Back);\n"
                   "  const bool isSharedBackPower =")
    src["setup.inc"] = replace(boot, "if (recoveryFirmwareMode) {\n    // Skip",
                               "if (recoveryFirmwareMode && !(fault == 4 && rebootedFromPanic)) {\n    // Skip")
    src["load.rs"] = replace(src["load.rs"], "&& !save(ctx)", "&& !fault_is(2) && !save(ctx)")
    app = replace(src["app.rs"], "drop(guard);\n            if let Some(parent)",
                  "if !crate::fault_is(5) || parent.is_none() { drop(guard); }\n            if let Some(parent)")
    app = replace(app, "services.failed_push_dropped();",
                  "if !crate::fault_is(10) { services.failed_push_dropped(); }")
    src["app.rs"] = replace(app, "drop(superseded);",
                            "if crate::fault_is(7) { core::mem::forget(superseded); } else { drop(superseded); }")
    src["ActivityManager.cpp"] = replace(src["ActivityManager.cpp"], "if (waiter) xTaskNotify",
                                         "if (waiter && fault != 6) xTaskNotify")
    src["ActivityManager.cpp"] = replace(src["ActivityManager.cpp"], "xSemaphoreTake(mutex, 0)",
                                         "xSemaphoreTake(mutex, fault == 11 ? portMAX_DELAY : 0)")
    src["ActivityManager.cpp"] = replace(src["ActivityManager.cpp"], "RenderLock lock(RenderLock::Mode::Try);",
                                         "RenderLock lock(fault == 12 ? RenderLock::Mode::Blocking : RenderLock::Mode::Try);")
    src["copy.inc"] = replace(src["copy.inc"], "if (!success) Storage.remove",
                              "if (!success && fault != 8) Storage.remove")
    src["RustActivityAdapter.cpp"] = replace(src["RustActivityAdapter.cpp"],
                                             "if (failed) cancelRejectedInput",
                                             "if (failed && fault != 9) cancelRejectedInput")


def prepare(kind, out):
    if kind == "live":
        src = dict(slices(lambda name: (ROOT / name).read_text()))
    elif kind in ("reference", "planted"):
        src = dict(reference())
    else:
        raise ValueError("Unknown oracle target " + kind)
    out.mkdir(parents=True, exist_ok=True)
    if kind == "live":
        sys.path.insert(0, str(HERE.parent / "viewer_cover"))
        import live
        live.prepare(out)
        src["copy.inc"] = ('extern "C" bool copyCover(const char*, const char*, const char*, bool*);\n'
                           + (out / "loans.inc").read_text())
    if kind == "planted":
        plant(src)
    split = "locks.inc" in src
    for name, body in src.items():
        if name == "app.rs":
            body = body.replace("pub mod input;", "").replace("pub mod power;", "").replace("#[optimize(speed)]", "")
        if name == "remote.rs":
            body = "impl App {\n" + body + "}\n"
        if name == "store.inc":
            body = f"#define SPLIT_LOAD {int(split)}\n" + body.replace("std::mutex", "StoreLock")
        if not name.endswith(".rs"):
            body = "".join(line for line in body.splitlines(True) if not line.startswith(("#include", "#pragma once")))
        (out / name).write_text(body)
    lib = '#![allow(dead_code)]\nmod app;\nmod model;\nmod runtime;\nmod runtime_ffi;\n'
    if kind == "live":
        lib += (HERE / "Copy.rs").read_text()
    if split:
        lib += (HERE / "Split.rs").read_text() + src["credentials.rs"]
    (out / "lib.rs").write_text(lib + (HERE / "Navigation.rs").read_text())


if __name__ == "__main__":
    prepare(sys.argv[1], Path(sys.argv[2]))
