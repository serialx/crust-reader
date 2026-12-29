"""Compile the device-only Files methods unchanged with host leaves in probe.rs."""
from pathlib import Path


def methods(work: Path, app: Path, probe: str):
    def method(path, signature):
        # Complete four-space-indented method, including any nested blocks.
        source = (app / path).read_text()
        start = "    " + signature
        assert source.count(start) == 1, (path, signature)
        i = source.index(start)
        return source[i:source.index("\n    }", i) + 6] + "\n"

    device = "files/device.rs"
    paint = "files/device/paint.rs"
    for name, path, signature in (
        ("raw", device, "fn raw(&self) -> *mut Visit"),
        ("refused", device, "fn failed_push(&self)"),
        ("clear", "files/mod.rs", "pub fn failed_push(&mut self)"),
        ("icons", paint, "fn icons(&self)"),
        ("split", paint, "fn split(&mut self, v:"),
        ("requeue", paint, "fn requeue(&mut self)"),
        ("wrap", "home_text.rs", "pub(super) fn wrap(&self, mut rest:"),
        ("cuts", "row_presenter/cuts.rs", "pub fn split(text:"),
    ):
        marker = f"// @device {name}"
        assert probe.count(marker) == 1
        probe = probe.replace(marker, method(path, signature))

    # Only the two production arms are in scope. The app-test feature
    # substitutes a different factory or omits the event altogether.
    source = (app / "mod.rs").read_text()
    begin = source.index("Destination::Files(root) =>", source.index("pub(super) fn open_path("))
    end = source.index("Destination::Bitmap(", begin)
    (work / "destination.rs").write_text(
        "match Destination::for_path(path) {\n" + source[begin:end] + '_ => panic!("not Files"),\n}')
    begin = source.index("abi::PICK_FIRMWARE =>", source.index("fn xp_app_event("))
    end = source.index("abi::POP =>", begin)
    (work / "event.rs").write_text(
        "match kind {\n" + source[begin:end] + '_ => panic!("not picker"),\n}')
    book_path = app.parents[2] / "crust-app/src/book_path.rs"
    return probe.replace("../../rust/crates/crust-app/src/book_path.rs", book_path.as_posix())
