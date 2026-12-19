"""Exercise the firmware's theme handoff at render and navigation lock boundaries."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from extract import definition

# A revision argument lets the same executable exercise the pre-fix sources.
def source(path):
    if len(sys.argv) > 1:
        return subprocess.check_output(["git", "show", f"{sys.argv[1]}:{path}"], cwd=ROOT, text=True)
    return (ROOT / path).read_text()


def main():
    test = Path(__file__).resolve().parent
    manager = source("src/activities/ActivityManager.cpp")
    settings = source("src/activities/settings/SettingsActivity.cpp")
    theme = source("src/components/UITheme.cpp")
    header = source("src/components/UITheme.h")
    chrome = source("src/components/SimpleScreenPresentation.cpp")
    with TemporaryDirectory() as temp:
        work = Path(temp)
        def write(name, value):
            (work / name).write_text(value + "\n")

        write("paint.inc", definition(chrome, "void SimpleScreenPresentation::paintChrome("))
        if len(sys.argv) > 1:
            write("section.inc", definition(settings, "void SettingsActivity::render(") + "\n" +
                  definition(settings, "void SettingsActivity::applyUiSettingChange("))
            callback = definition(settings, "[this, valuePtr, sleepScreenChanged, quickResumeTimeoutChanged](int idx)")
            write("confirm.inc", "optionPopup.onSelectCallback = " + callback + ";")
        else:
            # The Rust visit owns confirmation and the entry gate. Exercise the
            # native writer it calls against the actual queued render loop.
            shell = source("src/activities/settings/RustSettingsDrawing.cpp")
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
        write("buttons.inc", definition(source("src/components/OptionPopup.h"), "bool handleButtons(") + definition(source("src/components/OptionPopup.h"), "void confirmSelection("))
        write("lock.inc", definition(manager, "runtime.render_lock = []() -> void*") + ";")
        write("frame.inc", definition(manager, "void ActivityManager::renderTaskLoop("))
        if "void UITheme::changeTheme(" in theme:
            write("pending.inc", definition(header, "bool themeChangePending("))
            write("request.inc", definition(theme, "void UITheme::changeTheme("))
        else:
            write("pending.inc", "")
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


if __name__ == "__main__":
    main()
