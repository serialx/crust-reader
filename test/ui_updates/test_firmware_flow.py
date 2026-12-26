"""Follow one screen across service callbacks, publication and the next input."""
from pathlib import Path
import os
import argparse
import difflib
import subprocess
import tempfile

from candidate_effects import HERE, ROOT, input_host, run

parser = argparse.ArgumentParser()
parser.add_argument("library", type=Path)
parser.add_argument("--source", type=Path, default=ROOT / "src/activities/settings")
args = parser.parse_args()

# Give the render task a turn at each immediate wake. Build and publish the
# scene without touching the busy fake panel. Deferred requests stay queued.
host = input_host(args.source, r"""
 void frame() {
   const auto keep = xp_ui_updates_keeps_frame(&model);
   uint32_t text = 0;
   const auto refresh = buildFrame(&text);
   assert(refresh == (keep ? XP_UI_NONE : XP_UI_FAST));
   record("frame %x %u %u %d %d %d", text, model.processed, model.total, refresh,
          preventAutoSleep(), skipLoopDelay());
 }
 void requestUpdate(bool immediate = false) {
   Activity::requestUpdate(immediate);
   if (immediate) frame();
 }
 void requestUpdateAndWait() {
   Activity::requestUpdateAndWait();
   frame();
 }
 void dispatch(XpUiInput input) {
   const auto interest = xp_ui_updates_interest(&model, input.now_ms);
   assert(xp_ui_input_due(&interest, &input));
   applyRustEffect(updateRust(input));
 }
""")
helpers = (HERE / "effects_cases.inc").read_text().split("int main(){")[0]
cases = helpers.replace("static void seed(", "[[maybe_unused]] static void seed(") + r"""
// SCRIPTED_IMAGE
int main() {
  GfxRenderer renderer;
  MappedInputManager input;
  for (auto result : {FixtureUpdater::NO_UPDATE, FixtureUpdater::FAIL}) {
    reset(result == FixtureUpdater::NO_UPDATE ? "ota-current" : "ota-offline");
    cfg.otaCheck = result;
    OtaUpdateActivity screen(renderer, input);
    screen.onEnter();
    screen.onWifiSelectionComplete(true);
    screen.frame();
    screen.dispatch({.pressed = XP_UI_BACK});
    assert(screen.finished);
    screen.onExit();
  }
  for (bool cancel : {true, false}) {
    reset(cancel ? "ota-cancel" : "ota-install");
    OtaUpdateActivity screen(renderer, input);
    screen.onEnter();
    screen.onWifiSelectionComplete(true);
    screen.frame();
    const auto interest = xp_ui_updates_interest(&screen.model, 0);
    assert(interest.released == (XP_UI_BACK | XP_UI_CONFIRM));
    assert(interest.pressed == (XP_UI_NAV_NEXT | XP_UI_NAV_PREVIOUS));
    screen.dispatch({.released = cancel ? XP_UI_BACK : XP_UI_CONFIRM});
    // Dismissal and successful installation both schedule a loop without a key.
    screen.dispatch({.now_ms = 42});
    assert(screen.finished == cancel);
    if (cancel) screen.onExit();
  }
  {
    reset("sd-cancel");
    SdFirmwareUpdateActivity screen(renderer, input);
    screen.onEnter();
    screen.onPickerResult(pathResult());
    screen.onConfirmationResult(cancelled());
    assert(screen.finished);
  }
  for (auto result : {firmware_flash::Result::OK, firmware_flash::Result::WRITE}) {
    reset(result == firmware_flash::Result::OK ? "sd-install" : "sd-failure");
    SdFirmwareUpdateActivity screen(renderer, input);
    screen.onEnter();
    screen.onPickerResult(pathResult());
    cfg.flash = int(result);
    screen.onConfirmationResult({});
    if (result != firmware_flash::Result::OK) {
      assert(screen.errorMessage == STR_FIRMWARE_WRITE_FAILED);
      screen.frame();
      screen.dispatch({.pressed = XP_UI_BACK});
      assert(screen.finished);
    }
  }
}
"""
actual = run(args.source, args.library, cases, expected=False, host=host)
print(actual)

# First text handle from updates/view.rs, bytes, refresh, sleep veto and loop-delay bypass.
# A retained frame has no text commands.
def progress(service, refreshes):
    lines = []
    for done, refresh in zip((0, 1, 2, 99, 100), refreshes, strict=True):
        total = " 100" if service == "firmware" else ""
        lines += [f"{service}.progress {done}{total}", "render.request 1",
                  f"frame {'40000002' if refresh else '0'} {done} 100 {refresh} 1 1"]
    return lines


check = [
    "enter OtaUpdate", "wifi.mode 1", "push WifiSelection",
    "render.wait", "frame 40000001 0 0 1 1 1", "ota.check",
]
leave = ["finish", "exit OtaUpdate", "wifi.disconnect 0", "delay 30", "restart.silent"]
ota = check + [
    "ota.newer",
    "render.request 0", "frame 40000014 0 0 1 0 1",
]
sd = [
    "enter SdFirmwareUpdate", "push FileBrowser", "render.wait", "frame 40000007 0 0 1 1 0",
    "file.open FW /firmware.bin", "file.size 200", "file.close firmware",
    "partition.next", "firmware.validate /firmware.bin 1000",
    "confirm STR_FIRMWARE_UPDATE_PROMPT | firmware.bin", "push Confirmation",
]
write = sd + [
    "render.wait", "frame 40000002 0 200 1 1 1", "firmware.flash /firmware.bin revalidate",
    *progress("firmware", (0, 1, 1, 1, 1)),
]
expected = {
    "ota-current": check + ["frame 40000003 0 0 1 0 1"] + leave,
    "ota-offline": check + ["frame 40000004 0 0 1 0 1"] + leave,
    "ota-cancel": ota + ["render.request 0"] + leave,
    "ota-install": ota + [
        "render.wait", "frame 40000002 0 100 1 1 1", "ota.install", *progress("ota", (0, 0, 1, 1, 1)),
        "render.wait", "frame 40000005 100 100 1 0 1", "delay 3000", "render.request 0", "restart.normal",
    ],
    "sd-cancel": sd + ["finish"],
    "sd-install": write + ["render.wait", "frame 40000005 100 100 1 0 0", "delay 1500", "restart.normal"],
    "sd-failure": write + ["render.request 0", "frame 40000004 100 100 1 0 0", "finish"],
}
events = [line for line in actual.splitlines() if not line.startswith(("DBG ", "INF ", "ERR ", "SIM "))]
wanted = [line for name, steps in expected.items() for line in [f"CASE {name}", *steps]]
if events != wanted:
    raise SystemExit("\n".join(difflib.unified_diff(wanted, events, "expected", "actual", lineterm="")))

# Drive the production Rust owner with the same scripted leaves. Keep fake
# transport and partition operations in this comparison, including failures.
deps = args.library.resolve().parent / "deps"
with tempfile.TemporaryDirectory() as tmp:
    def harness(name, dependency):
        exe = Path(tmp) / name
        lib = max(deps.glob(f"lib{dependency}-*.rlib"), key=lambda p: p.stat().st_mtime)
        extra = []
        if name == "manifest_owner":
            ui = max(deps.glob("libxp_ui-*.rlib"), key=lambda p: p.stat().st_mtime)
            extra = ["--extern", f"xp_ui={ui}"]
        subprocess.run([
            "rustc", "--edition=2021", "-C", "panic=abort", "-C", "lto=fat", "-C", "opt-level=1",
            "-L", f"dependency={deps}", "--extern", f"{dependency}={lib}",
            *extra, HERE / (name + ".rs"), "-o", exe,
        ], env=dict(os.environ, RUSTC_BOOTSTRAP="1"), check=True)
        return subprocess.check_output([exe], text=True).splitlines()

    owner = harness("owner_flow", "xp_ui")
    harness("manifest_owner", "xp_core")
parent = [line for line in actual.splitlines() if line and not line.startswith(("DBG ", "INF ", "ERR "))]
if parent != owner:
    raise SystemExit("\n".join(difflib.unified_diff(parent, owner, "parent", "owner", lineterm="")))
