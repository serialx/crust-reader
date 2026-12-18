"""Compare complete reader turns including upload bytes and band admission."""
import argparse
import io
import json
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

from run import HERE, identity, media_hashes, records, sha, validate_steps
from reference import wire
from fixtures import bitmap, cover_png, mono_bitmap, prepare

TESTS = HERE.parent
# Positive counts are observed reader-task band callbacks, including panel repeats.
# The text-only middle page seeds the normal refresh counter before the warm return.
SYNTHETIC = {
    "inline": (63, 49, 28),
    "jpeg": (63, 49, 28),
    "gif": (63, 49, 28),
    "large-mixed": (63, 49, 28),
    "mixed-aa": (63, 49, 28),
    "mixed-bw": (63, 35, 28),
    "no-cache": (14, 49, 14),
    "multi": (63, 49, 28),
    "mixed-periodic": (63, 49, 49),
    "mixed-periodic-no-battery": (63, 49, 49),
    "dither-aa": (49, 28, 28),
    "dither-bw": (35, 14, 14),
}
# Use original public books, including the two different XHTML cover wrappers.
PUBLIC = {
    "display-none": ("test_display_none", 9, 63),
    "jpeg-inline": ("test_jpeg_images", 1, 63),
    "jpeg-validation": ("test_jpeg_images", 6, 63),
    "mixed-images": ("test_mixed_images", 1, 63),
    "png-inline": ("test_png_images", 1, 63),
    "png-inline-no-battery": ("test_png_images", 1, 63),
    "jpeg-scale-intro": ("test_jpeg_images", 5, 49),
    "jpeg-scale-image": ("test_jpeg_images", 5, 63),
    "cover": ("test_kerning_ligature", 0, 63),
    "long-cover": ("test_tables", 0, 63),
    "long-cover-no-battery": ("test_tables", 0, 63),
}
CASES = (*SYNTHETIC, *PUBLIC)
TEXT = {"txt": (49, 28)}
XTC = {
    "xtc-chapters": (1, 117, 171),
    "xtc-mono": (1, 117, 171),
    "xtc-mono-full": (1, 528, 792),
    "xtc-gray": (2, 117, 171),
    "xtc-gray-full": (2, 528, 792),
}
DICTIONARY = {
    "dictionary-lookup": (14, 14),
    "dictionary-lookup-image": (14, 14),
    "dictionary-words-image": (14, 0, 0, 0),
    "dictionary-words": (14, 14, 14, 14),
    "dictionary-result": (14,),
    "dictionary-result-clock": (14,),
    "dictionary-result-styled": (14,),
}
VIEWER = {"viewer-mono": 14, "viewer-bmp": 56, "viewer-png": 14, "viewer-jpeg": 56, "viewer-exit": 35,
          "viewer-invalid-bmp": 35, "viewer-invalid-png": 35, "viewer-scaled-bmp": 0}


def stage(case, out, hide_battery=False, orientation=0):
    settings = json.loads((TESTS / "ui_screens/screens.json").read_text())["settings"]
    settings.update(orientation=orientation, screenInverted=0, readerMenuStyle=0)
    if case in ("mixed-bw", "dither-bw"):
        settings["textAntiAliasing"] = 0
    if case.startswith("dither-"):
        settings["imageRendering"] = 3
    if case.startswith("mixed-periodic"):
        settings["refreshFrequency"] = 0
    if case.endswith("-no-battery") or hide_battery:
        settings["statusBarBattery"] = 0
    if case in DICTIONARY:
        settings.update(dictionaryName="Oracle", xtcStatusBarMode=0)
    if case == "dictionary-result-clock":
        settings.update(clockShowHeader=1, clockFormat=1)
    files = []
    for name, value in (("settings", settings), ("state", {"showBootScreen": True})):
        path = out / (name + ".json")
        path.write_text(json.dumps(value))
        files.append((path, "/.crosspoint"))
    if case in DICTIONARY:
        script = "dictionary-words" if case.startswith("dictionary-words") else "dictionary-lookup"
        shutil.copyfile(HERE / "scenarios" / (script + ".txt"), out / "script.txt")
        assets = prepare(out, "reader")
        if case in ("dictionary-lookup-image", "dictionary-words-image"):
            book = assets[0][0]
            image = out / "picture.png"
            cover_png(image)
            original = book.read_bytes()
            with zipfile.ZipFile(io.BytesIO(original)) as src, zipfile.ZipFile(book, "w") as dest:
                for entry in src.infolist():
                    data = src.read(entry)
                    if entry.filename == "book.opf":
                        data = data.replace(b"</manifest>", b'<item id="picture" href="picture.png" media-type="image/png"/></manifest>')
                    if entry.filename == "one.xhtml":
                        data = data.replace(b"</h1>", b'</h1><p><img src="picture.png" alt="pattern"/></p>')
                    dest.writestr(entry, data)
                dest.writestr(zipfile.ZipInfo("picture.png", (2026, 1, 1, 0, 0, 0)), image.read_bytes())
        if case == "dictionary-result-styled":
            directory = assets[1][0]
            index = (directory / "Oracle.idx").read_bytes()
            entries, definitions = bytearray(), bytearray()
            at = 0
            while at < len(index):
                end = index.index(0, at)
                word = index[at:end]
                record = b"<p><b>" + word + b"</b> has a public <i>styled</i> definition.</p>"
                entries.extend(word + b"\0" + struct.pack(">II", len(definitions), len(record)))
                definitions.extend(record)
                at = end + 9
            (directory / "Oracle.idx").write_bytes(entries)
            (directory / "Oracle.dict").write_bytes(definitions)
            info = directory / "Oracle.ifo"
            info.write_text(info.read_text().replace("sametypesequence=m", "sametypesequence=h"))
        return files + assets
    if case in VIEWER:
        suffix = {"viewer-mono": "bmp", "viewer-bmp": "bmp", "viewer-png": "png", "viewer-jpeg": "jpg", "viewer-exit": "png",
                  "viewer-invalid-png": "png", "viewer-invalid-bmp": "bmp", "viewer-scaled-bmp": "bmp"}[case]
        book = out / ("Image." + suffix)
        if case.startswith("viewer-invalid-"):
            book.write_bytes(b"Invalid image header")
        elif case == "viewer-scaled-bmp":
            mono_bitmap(book, 700, 850)
        elif case == "viewer-jpeg":
            with tarfile.open(TESTS / "image_golden/corpus.tar.gz") as archive:
                book.write_bytes(archive.extractfile("rgb-37x29-0-0.jpg").read())
        else:
            {"viewer-mono": mono_bitmap, "viewer-bmp": bitmap, "viewer-png": cover_png, "viewer-exit": cover_png}[case](book)
        (out / "script.txt").write_text(
            "timeout:90\nready\npress:confirm\nwait-log:Entering activity: FileBrowser\n"
            "press:confirm\nwait-log:Entering activity: BmpViewer\nwait-quiet:2\nshot:image\n"
        )
        if case == "viewer-scaled-bmp":
            script = out / "script.txt"
            script.write_text(script.read_text().replace("wait-quiet:2", "wait-quiet:12"))
        if case == "viewer-exit":
            with (out / "script.txt").open("a") as script:
                script.write("press:back\nwait-quiet:1\nshot:back\n")
        return files + [(book, "/")]
    if case in XTC:
        sys.path.insert(0, str(TESTS / "xtc_diff"))
        from generate import book as xtc_book
        depth, width, height = XTC[case]
        book = out / "Oracle.xtc"
        book.write_bytes(xtc_book(depth, width, height))
        (out / "script.txt").write_text(
            "timeout:90\nready\npress:confirm\nwait-log:Entering activity: FileBrowser\n"
            "press:confirm\nwait-log:Rendered page\nwait-quiet:1\npress:right\n"
            "wait-log:Rendered page\nwait-quiet:1\nshot:turn\n"
        )
        if case == "xtc-chapters":
            (out / "script.txt").write_text(
                "timeout:90\nready\npress:confirm\nwait-log:Entering activity: FileBrowser\n"
                "press:confirm\nwait-log:Rendered page\nwait-quiet:1\npress:confirm\n"
                "wait-log:Entering activity: XtcReaderChapterSelection\nwait-quiet:1\nshot:chapters\n"
                "press:down\nwait-quiet:1\nshot:move\n"
            )
        return files + [(book, "/")]
    if case in TEXT:
        book = out / "Oracle.txt"
        book.write_text("".join(
            f"Paragraph {n}. This public reader fixture has ordinary words and numbers.\n\n"
            for n in range(100)
        ))
        (out / "script.txt").write_text(
            "timeout:90\nready\npress:confirm\nwait-log:Entering activity: FileBrowser\n"
            "press:confirm\nwait-log:Page render\nwait-quiet:1\npress:right\n"
            "wait-log:Page render\nwait-quiet:1\nshot:turn\n"
        )
        return files + [(book, "/")]
    assets = prepare(out, "reader")
    book = assets[0][0]
    script = (HERE / "scenarios/image.txt").read_text()
    if case in PUBLIC:
        name, spine, _ = PUBLIC[case]
        shutil.copyfile(TESTS / "epubs" / (name + ".epub"), book)
        progress = out / "progress.bin"
        progress.write_bytes(struct.pack("<HH", spine, int(case == "jpeg-scale-image")))
        files.append((progress, "/.crosspoint/epub_3902228356"))
    else:
        jpeg = case in ("jpeg", "no-cache", "large-mixed")
        image = "test.jpg" if jpeg else "test.gif" if case == "gif" else "test.png"
        if jpeg or case == "gif":
            fixture = "rgb-37x29-0-0.jpg" if case == "no-cache" else "epub-0c85c13d85425f37.jpg"
            if case == "gif":
                fixture = "gif-37x29-0-0.gif"
            with tarfile.open(TESTS / "image_golden/corpus.tar.gz") as archive:
                pixels = archive.extractfile(fixture).read()
        else:
            cover_png(out / image)
            pixels = (out / image).read_bytes()
        with zipfile.ZipFile(book) as z:
            entries = [(i, z.read(i)) for i in z.infolist()]
        with zipfile.ZipFile(book, "w") as z:
            for info, data in entries:
                if info.filename == "one.xhtml":
                    tag = f'<img src="{image}" alt="pattern"/>'
                    if jpeg:
                        tag = tag.replace("<img ", '<img style="width:496px;height:744px" ')
                    if case == "large-mixed":
                        tag = f'<img style="width:456px;height:570px" src="{image}" alt="pattern"/>'
                    if case == "gif":
                        tag = f'<img style="width:96px;height:128px" src="{image}" alt="pattern"/>'
                    if case.startswith("mixed-") or case == "large-mixed":
                        tag = "<p>Before the image.</p>" + tag + "<p>After the image.</p>"
                    if case == "multi":
                        tag = tag + "<p>Between the images.</p>" + tag
                    data = data.split(b"<body>")[0] + ("<body>" + tag + "</body></html>").encode()
                if info.filename == "book.opf":
                    mime = "jpeg" if jpeg else image.rsplit(".", 1)[1]
                    item = f'<item id="image" href="{image}" media-type="image/{mime}"/>'
                    data = data.replace(b"</manifest>", item.encode() + b"</manifest>")
                z.writestr(info, data)
            z.writestr(zipfile.ZipInfo(image, (2026, 1, 1, 0, 0, 0)), pixels)
        script += "press:right\nwait-log:Page render\nwait-quiet:1\npress:left\nwait-log:Page render\nwait-quiet:1\nshot:warm\n"
    (out / "script.txt").write_text(script)
    return files + assets


def counters(elf, prefix, case=None):
    symbols = subprocess.check_output([prefix + "nm", "-SC", elf], text=True)

    def pc(pattern):
        value, = re.findall(r"^([0-9a-f]+) (?:[0-9a-f]+ )?\w " + pattern + "$", symbols, re.M)
        return value

    dis = subprocess.check_output([prefix + "objdump", "-dC", "--disassemble=_interrupt_handler", elf], text=True)
    ret, = re.findall(r"^\s*([a-f\d]+):.*\bmret\b", dis, re.M)
    if case in DICTIONARY:
        if case.startswith("dictionary-result"):
            entry = pc(r"<xp_ffi::app::App>::definition_render")
        elif case.startswith("dictionary-words"):
            native = r"ClipSelectionActivity::render\(RenderLock&&\)"
            entry = pc(native if "ClipSelectionActivity::render(" in symbols else "xp_ffi::app::epub::children::selection_render::render")
        else:
            entry = pc(r"<xp_ffi::app::epub::children::selection_owned::LookupData>::activity_render")
        name = "<xp_ffi::app::epub::children::lookup_bands::Frame>::feed"
        band = pc(re.escape(name)) if name in symbols else "0"
        return [entry, "0", "0", "0", pc("_interrupt_handler"), ret, pc("pxCurrentTCBs"), *["0"] * 6, band, "0"]
    if case == "xtc-chapters":
        name = "<xp_ffi::app::epub::xtc::chapters::Chapters>::render"
        if name not in symbols:
            name = ("XtcReaderChapterSelectionActivity::render(RenderLock&&)"
                    if "XtcReaderChapterSelectionActivity::render(" in symbols
                    else "RustActivityAdapter::render(RenderLock&&)")
        entry = pc(re.escape(name))
        band = pc(r"ListBandPresentation::feed\(.*\)") if "ListBandPresentation::feed(" in symbols else "0"
        return [entry, "0", "0", "0", pc("_interrupt_handler"), ret, pc("pxCurrentTCBs"), *["0"] * 6, band, "0"]
    if case in XTC or case in VIEWER:
        if case in XTC:
            name = "<xp_ffi::app::epub::xtc::Session>::render_page"
            entry = pc(re.escape(name) if name in symbols else r"XtcReaderActivity::renderPage\(.*\)")
        elif "BmpViewerActivity::onExit(" in symbols:
            entry = pc(r"BmpViewerActivity::onExit\(\)" if case == "viewer-exit"
                       else r"BmpViewerActivity::paintImageView\(.*\)")
        else:
            entry = pc(r"<xp_ffi::app::viewer::device::Screen as xp_ffi::app::Session>::exit"
                       if case == "viewer-exit" else r"<xp_ffi::app::viewer::device::Screen>::paint")
        band = pc(r"ResidentImageFrame::feed\(.*\)") if "ResidentImageFrame::feed(" in symbols else "0"
        if case.startswith("viewer-invalid-"):
            band = pc(r"ListBandPresentation::feed\(.*\)") if "ListBandPresentation::feed(" in symbols else "0"
        return [entry, "0", "0", "0", pc("_interrupt_handler"), ret, pc("pxCurrentTCBs"), *["0"] * 6, band, "0"]
    entry = pc(r"<xp_ffi::app::epub::EpubSession>::render")
    band = pc(r"xp_ffi::app::epub::render_resources::renderer::bands::paint::<.*>")
    return [entry, "0", "0", "0", pc("_interrupt_handler"), ret, pc("pxCurrentTCBs"), *["0"] * 6, band, "0"]


def capture(a):
    firmware = a.firmware.resolve()
    prefix = str(a.tool_prefix)
    expected = identity(firmware, a.source, False, Path(prefix + "addr2line"))
    for case in a.cases:
        pcs = counters(firmware / "firmware.elf", prefix, case)
        out = (a.out / case).resolve()
        out.mkdir(parents=True)
        staged = stage(case, out, a.hide_battery, getattr(a, "orientation", 0))
        cmd = [a.cli, "run", firmware, "--machine", "x3", "--qemu", a.qemu, "--sleep", "off", "--timeout", "900",
               "--rtc", "2026-01-01T09:00:00"]
        for path, dest in staged:
            cmd.extend(["--put", f"{path}={dest}"])
        cmd.extend(["--script", out / "script.txt", "--out", out / "emu", "--qemu-arg=-snapshot",
                    "--qemu-arg=-plugin", f"--qemu-arg={a.wire_plugin},out={out}/wire.txt",
                    "--qemu-arg=-plugin", f"--qemu-arg={a.count_plugin},out={out}/counts.txt," +
                    ",".join("pc=" + v for v in pcs)])
        with (out / "run.log").open("w") as log:
            subprocess.run(cmd, check=True, stdout=log)
        validate_steps(records(out / "emu/run.jsonl"), out / "script.txt", out / "emu")
        (out / "input.json").write_text(json.dumps({
            **expected, "script": sha(out / "script.txt"),
            "media": media_hashes(staged),
            "wire": sha(out / "wire.txt"), "counts": sha(out / "counts.txt"),
        }, indent=2))


def read_turns(out):
    spans = []
    calls = None
    for line in (out / "counts.txt").read_text().splitlines():
        if " update " in line:
            assert calls is None
            calls = 0
        elif " band_call " in line:
            assert calls is not None
            calls += 1
        elif " return " in line:
            assert calls is not None
            spans.append({"callbacks": calls, "instructions": int(line.split()[-1])})
            calls = None
    assert calls is None and line == "END" and spans
    return spans


def compare(a):
    result = {}
    for case in a.cases:
        base, candidate = a.base / case, a.candidate / case
        old, new = [json.loads((p / "input.json").read_text()) for p in (base, candidate)]
        assert all(old[k] == new[k] for k in ("script", "media")), case
        for p, receipt in ((base, old), (candidate, new)):
            validate_steps(records(p / "emu/run.jsonl"), p / "script.txt", p / "emu")
            assert receipt["wire"] == sha(p / "wire.txt") and receipt["counts"] == sha(p / "counts.txt")
        left, _, refreshes = wire(base / "wire.txt")
        right, _, actual = wire(candidate / "wire.txt")
        assert (left, refreshes) == (right, actual), f"{case}: controller stream differs"
        turns = read_turns(candidate)
        if case in VIEWER:
            expected = [VIEWER[case]]
        elif case == "xtc-chapters":
            expected = [14, 14]
        elif case in XTC:
            expected = [35, 14] if XTC[case][0] == 1 else [63, 42]
        elif case in DICTIONARY:
            expected = list(DICTIONARY[case])
        elif case in TEXT:
            expected = list(TEXT[case])
        elif case in SYNTHETIC:
            expected = list(SYNTHETIC[case])
        else:
            expected = [PUBLIC[case][2]]
        log = (candidate / "emu/log.txt").read_text()
        if case == "dictionary-words" and json.loads((base / "settings.json").read_text())["orientation"] & 1:
            # The stock landscape delta leaves ink outside the absolute selection.
            assert log.count("[DIC] Band refusal: word selection history") == 1
            expected = [14, 0, 0, 0]
        admissions = sum(bool(n) for n in expected)
        if a.stage == "warm":
            assert case == "inline"
            expected[0] = 0
        elif a.stage == "cold":
            assert case == "inline"
        elif a.stage == "full":
            assert case in ("jpeg", "cover", "long-cover", "long-cover-no-battery", "no-cache")
        elif a.stage == "refused":
            expected = [0] * len(expected) if case in (*TEXT, *XTC, *VIEWER, *DICTIONARY) else [t["callbacks"] for t in read_turns(base)]
        if case in (*TEXT, *XTC, *VIEWER, *DICTIONARY) and a.stage == "refused":
            if case == "viewer-exit":
                assert log.count("[BMP] Band refusal: source-install (exit)") == 1
            elif case.startswith("viewer-invalid-"):
                assert log.count("[BMP] Band refusal: source-install (image error)") == 1
            elif case == "viewer-scaled-bmp":
                assert "[BMP] Band refusal: source-install" not in log
            elif case == "xtc-chapters":
                assert "XtcReaderChapterSelection bands=" not in log
            elif case in DICTIONARY:
                role = "result" if case.startswith("dictionary-result") else case.split("-")[1]
                assert log.count(f"[DIC] Band refusal: source-install ({role})") == admissions, (case, "source-install")
            else:
                assert log.count("Band refusal: source-install") == len(expected), (case, "source-install")
        samples = []
        expired = 0
        for line in log.splitlines():
            if "Band refusal: status-sample" in line:
                expired += 1
            if "[ERS] Page render" in line or (case in XTC and "[XTR] Rendered page" in line):
                samples.append(expired)
                expired = 0
        if case == "xtc-chapters" or case in VIEWER or case in DICTIONARY:
            samples = [0] * len(turns)
        assert len(samples) == len(turns) and expired == 0, (case, samples, turns)
        assert not any(samples), (case, "status-sample refusal by turn", samples)
        assert [t["callbacks"] for t in turns] == expected, (case, turns, expected)
        refusals = sum(samples)
        result[case] = dict(intervals=len(left) - left.count("RESET"), refreshes=refreshes,
                            base=read_turns(base), candidate=turns, status_sample=refusals,
                            status_sample_by_turn=samples)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    cap = sub.add_parser("capture")
    for key in ("firmware", "out", "cli", "qemu", "wire-plugin", "count-plugin", "tool-prefix"):
        cap.add_argument("--" + key, type=Path, required=True)
    cap.add_argument("--source", required=True)
    cap.add_argument("--orientation", type=int, choices=range(4), default=0)
    comp = sub.add_parser("compare")
    comp.add_argument("--stage", choices=("warm", "cold", "full", "mixed", "refused"), default="mixed")
    for key in ("base", "candidate"):
        comp.add_argument("--" + key, type=Path, required=True)
    for cmd in (cap, comp):
        cmd.add_argument("--hide-battery", action="store_true", help="require full admission with the gauge hidden")
        cmd.add_argument("--cases", nargs="+", choices=(*CASES, *TEXT, *XTC, *VIEWER, *DICTIONARY), default=CASES)
    args = parser.parse_args()
    (capture if args.action == "capture" else compare)(args)
