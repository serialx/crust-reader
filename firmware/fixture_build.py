#!/usr/bin/env python3
"""Build the clock and sleep-exit oracle from a private copy of the committed tree."""

import argparse
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def export(src, dst):
    archive = subprocess.Popen(["git", "-C", src, "archive", "HEAD"], stdout=subprocess.PIPE)
    subprocess.run(["tar", "xf", "-", "-C", dst], stdin=archive.stdout, check=True)
    if archive.wait():
        raise ValueError("git archive failed")


def instrument(root):
    def edit(name, before, after):
        path = root / name
        text = path.read_text()
        if text.count(before) != 1:
            raise ValueError(f"changed fixture input {path.name}")
        path.write_text(text.replace(before, after))

    # The clock oracle supplies a fixed RTC sample, one local UDP exchange
    # and no fallback host. The application still owns the timeout.
    net = "firmware/board/src/device/radio/time_service.rs"
    edit(net, "struct Net<'a>(Stack<'a>);", "struct Net<'a>(Stack<'a>, bool);")
    edit(net, "ntp::sample(&Net(stack), host)", "ntp::sample(&Net(stack, rtc), host)")
    edit(
        net,
        "let target = socket::resolve(self.0, host).await.ok()?;",
        """
        let (host, port) = if self.1 { ("10.0.2.2", 18123) } else { (host, port) };
        let target = socket::resolve(self.0, host).await.ok()?;""",
    )
    edit(net, ".take(if rtc { 2 } else { 1 })", ".take(1)")
    edit(
        net,
        "        if sampled {",
        """
        if rtc { core::future::pending::<()>().await; }
        if sampled {""",
    )
    edit(
        "firmware/guest/Services.cpp",
        "board_ntp_start(true, true);",
        "board_ntp_start(true, true); board_delay(1200);",
    )
    edit("firmware/guest/Devices.cpp", "if (!board_calendar(out)) return false;", "*out = {2026,1,1,9,0,17};")

    # Match the popup injected by lane_kit/B/E/instrument.py between
    # freezing the background and painting the sleep screen.
    app = root / "rust/crates/xp-ffi/src/app/mod.rs"
    text = app.read_text()
    pos = text.index("\n    }", text.index("    fn freeze_sleep_background("))
    app.write_text(
        text[:pos]
        + """
        unsafe { extern "C" { fn sl3_exit(); } sl3_exit(); }
"""
        + text[pos:]
    )
    with (root / "firmware/guest/include/Application.h").open("a") as header:
        header.write("""
extern "C" void sl3_exit() {
  if (Storage.exists("/.crosspoint/sl3-exit.json")) {
    GUI.drawPopup(renderer, "SL3 replay");
    LOG_INF("SL3", "exit popup delivered");
  }
}
""")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    dest = parser.parse_args().output.resolve()
    if dest.exists():
        parser.error("use a new output folder")
    dest.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as work:
        root = Path(work)
        for sub in (".", "freeink-sdk", "freeink-sdk/libs/assets/Icons/lucide"):
            export(ROOT / sub, root / sub)
        instrument(root)
        subprocess.run([sys.executable, root / "firmware/build.py", "ui_oracle"], check=True, cwd=root)
        (root / "firmware/target/ui_oracle").rename(dest)


if __name__ == "__main__":
    main()
