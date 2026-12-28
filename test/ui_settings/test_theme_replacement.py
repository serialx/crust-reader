"""Exercise the firmware's theme handoff at render and navigation lock boundaries."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "test"))
from reader_lifecycle.extract import definition
from theme_oracle import parent


def exercise(source, historical=False):
    test = Path(__file__).resolve().parent
    manager = source("activities/ActivityManager.cpp")
    theme = source("components/UITheme.cpp")
    header = source("components/UITheme.h")
    chrome = source("components/SimpleScreenPresentation.cpp")
    buttons = source("components/OptionPopup.h")
    with TemporaryDirectory() as temp:
        work = Path(temp)
        def write(name, value):
            (work / name).write_text(value + "\n")

        write("paint.inc", definition(chrome, "void SimpleScreenPresentation::paintChrome("))
        if historical:
            settings = source("activities/settings/SettingsActivity.cpp")
            write("section.inc", definition(settings, "void SettingsActivity::render(") + "\n" +
                  definition(settings, "void SettingsActivity::applyUiSettingChange("))
            callback = definition(settings, "[this, valuePtr, sleepScreenChanged, quickResumeTimeoutChanged](int idx)")
            write("confirm.inc", "optionPopup.onSelectCallback = " + callback + ";")
        else:
            # The Rust visit owns confirmation and the entry gate. Exercise the
            # native writer it calls against the actual queued render loop.
            shell = source("activities/settings/RustSettingsDrawing.cpp")
            write("section.inc", definition(shell, "void xp_settings_shell_theme_reload(") + """
void SettingsActivity::render(RenderLock&& lock) {
  if (entryReady.load()) SettingsUiActivity::render(std::move(lock));
}
void SettingsActivity::applyUiSettingChange(uint8_t CrossPointSettings::*) {
  xp_settings_shell_theme_reload(true);
}""")
            write("confirm.inc", """optionPopup.onSelectCallback = [this, valuePtr](int idx) {
  SETTINGS.*valuePtr = idx;
  applyUiSettingChange(valuePtr);
};""")
        handle = definition(buttons, "bool handleButtons(")
        if "confirmSelection(" in handle:
            handle += "\n" + definition(buttons, "void confirmSelection(")
        if "MAX_OPTIONS" in handle:
            # The pre-scroll widget bounded its inline confirmation list.
            limit = next(line for line in buttons.splitlines() if "static constexpr int MAX_OPTIONS =" in line)
            handle = limit + "\n" + handle
        write("buttons.inc", handle)
        if "void* xp_platform_render_lock(" in manager:
            write("lock_function.inc", definition(manager, 'extern "C" void* xp_platform_render_lock('))
            begin = definition(manager, "void ActivityManager::begin(")
            write("lock.inc", next(line for line in begin.splitlines() if "runtime.render_lock =" in line))
        else:
            # Historical snapshots installed the blocking acquisition inline.
            write("lock_function.inc", "")
            write("lock.inc", definition(manager, "runtime.render_lock = []() -> void*") + ";")
        write("frame.inc", definition(manager, "void ActivityManager::renderTaskLoop("))
        if "void UITheme::changeTheme(" in theme:
            write("pending.inc", definition(header, "bool themeChangePending("))
            write("request.inc", definition(theme, "void UITheme::changeTheme("))
        else:
            # The pre-fix writer never announces a pending change.
            write("pending.inc", "bool themeChangePending() const { return false; }")
            write("request.inc", "")
        # Exercise the actual push transition and its lock, publication and enter callbacks.
        rust = (test / "theme_push.rs").read_text().replace("APPLICATION_SOURCE",
                  str(ROOT / "rust/crates/xp-ui/src/app/mod.rs"))
        write("push.rs", rust)
        subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", work / "push.rs",
                        "-o", work / "libpush.a"], check=True)
        exe = work / "theme"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-pthread", "-I", work,
                        test / "ThemeReplacement.cpp", work / "libpush.a", "-o", exe], check=True)
        subprocess.run([exe], check=True, timeout=10)


def main():
    # Preserve the pre-fix revision probe, including its original C++ confirmation path.
    if len(sys.argv) > 1:
        def revision(path):
            return subprocess.check_output(["git", "show", f"{sys.argv[1]}:src/{path}"], cwd=ROOT, text=True)
        settings = revision("activities/settings/SettingsActivity.cpp")
        exercise(revision, historical="void SettingsActivity::applyUiSettingChange(" in settings)
        return

    exercise(parent)
    # Keep exercising the live writer until publication moves to Rust. A retired
    # footer still needs a borrowed object to expose an early theme replacement.
    writer = ROOT / "src/components/UITheme.cpp"
    if writer.exists() and "void UITheme::changeTheme(" in writer.read_text():
        def current(path):
            text = (ROOT / "src" / path).read_text()
            if path == "components/SimpleScreenPresentation.cpp" and "footerTheme" not in text:
                return parent(path)
            return text
        exercise(current)


if __name__ == "__main__":
    main()
