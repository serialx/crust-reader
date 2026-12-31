"""Check X3 Files and Reader cases against independent chip recordings."""
import argparse
import hashlib
from itertools import groupby
import subprocess
from pathlib import Path
import struct
import tempfile

import ledger
import reader_inputs
import settings_run
import wire
from ledger import recording

STOCK = [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in ("empty-files", "files-sort")]
CASES = STOCK + [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in (
    "files-folder", "files-delete", "files", "files-t0", "files-t2", "files-t3",
)]
LISTS = [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in ("firmware-error", "indic-list")]
CASES.extend(LISTS)
BROKEN = [f"x3-o0-d{dark}-broken-book{suffix}" for dark in (0, 1)
          for suffix in ("", "-t0", "-t2", "-t3", "-t4")]
PAGES = [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in ("reader-stylesheets", "reader-indexing")]
# A group's configured theme has the bare name in the stock suite.
READER_THEMES = {
    "draw-reader-overlay": 1, "percent": 1, "percent-keypad": 1, "qr": 1,
    "draw-sd-status": 1, "reader": 1, "reader-popups": 1, "reader-status-book": 0,
    "reader-status-chapter": 1, "reader-status-cjk": 3, "reader-status-hidden": 0,
}
READER = [f"x3-o{orientation}-d{dark}-{group}" + ("" if theme == default else f"-t{theme}")
          for group, default in READER_THEMES.items() for orientation in range(4)
          for dark in (0, 1) for theme in range(4)]
OPEN = [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in (
    "files-open", "files-open-sd-ui-font", "files-open-t0", "files-open-t2", "files-open-t3", "reader-link-exit",
    "indic-deep", "indic-font", "indic-nested",
)]
READER.extend(OPEN)
READER.extend(f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in (
    "sd-font-reader", "chapters-sd-ui-font", "reader-index-failed",
    "indic-builtin", "indic-large-font", "table-book", "xtc-damaged",
))
RENAME = [f"x3-o0-d{dark}-files-t{theme}" for dark in (0, 1) for theme in range(4)]
GRID_RENAME = [f"x3-o0-d{dark}-files-t4" for dark in (0, 1)]
CANCEL = [f"x3-o0-d{dark}-file-cancel" for dark in (0, 1)]


def rename_contracts(names):
    # lane_kit/rename.py samples the heap before the mark after each shot.
    suite = recording.core_set.suite()
    for name, selection in recording.receipts.selections(names):
        contract = recording.contracts.expected_contract(suite, *selection)
        steps = []
        for step in contract["steps"]:
            steps.append(step)
            if step.startswith("shot:"):
                steps.append("heap:" + step[5:])
        contract["steps"] = steps
        yield name, contract


def cancel_contracts(names):
    # lane_kit/launch.py:spec adds one Back and uses the ordinary short start.
    suite = recording.core_set.suite()
    files = next(g for g in suite["groups"] if g["id"] == "files")
    screen = dict(id="return", activity="FileBrowser", steps=["press:back"])
    group = dict(files, id="file-cancel", screens=files["screens"] + [screen])
    for name in names:
        contract = recording.contracts.expected_contract(suite, group, "x3", 0, CANCEL.index(name))
        contract["steps"] = list(recording.receipts.marked_steps(group, "x3"))
        # The launch script puts assets on the card before the two configs.
        contract["staged"].sort(key=lambda f: f["source"].startswith("config/"))
        yield name, contract


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def free_clusters(path):
    """Count unallocated entries in the first FAT of the one-partition FAT32 fixture."""
    with path.open("rb") as image:
        image.seek(454)
        start = 512 * int.from_bytes(image.read(4), "little")
        image.seek(start)
        boot = image.read(512)
        size, per_cluster, reserved, copies = struct.unpack_from("<HBHB", boot, 11)
        total, sectors = struct.unpack_from("<II", boot, 32)
        if size != 512 or not per_cluster or not copies or not sectors:
            raise ValueError(f"invalid FAT32 fixture {path}")
        count = (total - reserved - copies * sectors) // per_cluster
        if count <= 0 or count + 2 > sectors * size // 4:
            raise ValueError(f"invalid cluster count in {path}")
        image.seek(start + reserved * size + 8)
        fat = image.read(count * 4)
        if len(fat) != count * 4:
            raise ValueError(f"short FAT in {path}")
        return sum((entry & 0x0fffffff) == 0 for entry, in struct.iter_unpack("<I", fat))


def gray_uploads(panel):
    """Find complete pairs of X3 overlay masks in the verified wire order."""
    rows = panel["cs"]
    commands = [row.split()[0] for row in rows]
    pulses = [i for i, cmd in enumerate(commands) if cmd == "12"]
    for start, end in zip(pulses, pulses[1:]):
        # Only windowed writes (90) carry strips. Exclude the full baseline
        # write and smaller windows that just move a menu highlight.
        planes = {"10": [], "13": []}
        for i in range(start + 1, end):
            cmd = commands[i]
            if cmd in planes and commands[i - 1] == "90":
                planes[cmd].append(i + 1)
        if all(sum(int(rows[i].split()[1]) for i in strips) == 99 * 528 for strips in planes.values()):
            yield planes


def page_shades(tools, events, shot, panel, upload=None):
    """Compare the two overlay masks of one X3 text page with its picture."""
    from PIL import Image

    with Image.open(shot) as image:
        if image.mode != "L":
            raise ValueError("expected an X3 luminance image")
        pixels = image.transpose(Image.Transpose.ROTATE_90)
    # The X3 emulator shows ink and paper at 16 and 239. Its two overlay
    # shades are 81 (both masks) and 118 (MSB only). The existing published
    # source comparison checks the mono base, including inverted pages.
    gray = "grayscale" in panel["requests"]
    palette = {16, 239, 81, 118} if gray else {16, 239}
    if set(pixels.tobytes()) - palette:
        raise ValueError("unexpected X3 text shade")
    if not gray:
        return
    _, data = subprocess.check_output([tools / "recorder", events]).split(b"\n", 1)
    # Every closed interval has already matched the wire. Between the
    # conditioning pulse and the gray refresh, each strip is sent bottom up.
    if upload is None:
        upload, = gray_uploads(panel)
    for command, shades in (("10", {81}), ("13", {81, 118})):
        mask = bytearray()
        for i in upload[command]:
            start, end = wire.interval(data, i + 1)
            strip = data[start + 1:end:2]
            if not strip or len(strip) % 99:
                raise ValueError("invalid X3 gray strip")
            for y in reversed(range(0, len(strip), 99)):
                mask.extend(strip[y:y + 99])
        expected = pixels.point(lambda value: 255 if value in shades else 0, "1")
        ledger.first_difference(f"gray mask {command}", expected.tobytes(), mask)


def sleep_shades(events, run, parts):
    """A direct X3 image encodes absolute shades, including the borrowed list background."""
    from PIL import Image

    panel = parts["panel"]
    if panel["requests"][-1:] != ["grayscale"]:
        raise ValueError("missing sleep grayscale request")
    number = panel["refreshes"]
    with Image.open(run / "shots/indic-list-sleep.png") as image:
        if image.mode != "L" or set(image.tobytes()) - {16, 81, 157, 239}:
            raise ValueError("unexpected X3 sleep shade")
        pixels = image.transpose(Image.Transpose.ROTATE_90)
    # The ordinary marked-shot comparison also checks the high bit.
    for suffix, shades in ((".lsb", {81, 239}), ("", {157, 239})):
        expected = pixels.point(lambda value: 255 if value in shades else 0, "1")
        plane = events.with_suffix(f".replay.{number}{suffix}").read_bytes()
        ledger.first_difference("sleep plane" + suffix, expected.tobytes(), plane)


def qr_modules(shot, panel):
    """The QR refresh writes the full monochrome picture to both X3 planes."""
    from PIL import Image

    with Image.open(shot) as image:
        if image.size != (528, 792) or set(image.tobytes()) != {16, 239}:
            raise ValueError("expected a monochrome X3 QR picture")
        pixels = image.transpose(Image.Transpose.TRANSPOSE).convert("1", dither=0).tobytes()
    # Each data byte is preceded by its D/C bit. The second plane is the
    # baseline after the pulse. Both must contain the complete QR modules.
    tagged = bytearray(b"\x01" * (2 * len(pixels)))
    tagged[1::2] = pixels
    plane = recording.panel.transaction(tagged)
    rows = panel["cs"][-6:]
    ledger.first_difference("QR commands", ["13", "-", "12", "10", "-", "11"],
                            [row.split()[0] for row in rows])
    ledger.first_difference("QR modules", [plane, plane], [rows[1], rows[4]])


def reader_shades(tools, events, run, parts):
    """Match each light text page in order, including the page before the menu."""
    from PIL import Image

    panel = parts["panel"]
    gray = panel["requests"].count("grayscale")
    pages = []
    for screen in parts["refresh"]:
        name = screen["id"]
        if name == "qr":
            qr_modules(run / "shots/qr.png", panel)
        if name in ("open-file-page", "open-file-sd-font-page", "reader-page", "indic-deep-page",
                    "indic-nested-page", "indic-font-page", "indic-font-next") or name.startswith(
                ("reader-status-", "draw-sd-status-", "sd-font-")):
            pages.append(run / "shots" / (name + ".png"))
    if not gray:
        for page in pages:
            page_shades(tools, events, page, panel)
        return

    uploads = list(gray_uploads(panel))
    if len(uploads) != gray:
        raise ValueError(f"expected {gray} complete gray uploads, found {len(uploads)}")
    if len(pages) < gray:
        # Popups and chapter lists omit the initial page. SD page turns can
        # also span several draws between named shots. Check each named
        # page against its own upload, then cover all draws with the frames.
        count = 0
        for screen in parts["refresh"]:
            count += screen["refresh_requests"].count("grayscale")
            shot = run / "shots" / (screen["id"] + ".png")
            if shot in pages:
                if not 0 < count <= gray:
                    raise ValueError(f"missing gray upload for {shot.name}")
                page_shades(tools, events, shot, panel, uploads[count - 1])
        pages = []
        for frame in sorted((run / "frames").glob("*.png")):
            with Image.open(frame) as image:
                palette = image.histogram()
                if palette[81] or palette[118]:
                    pages.append(frame)
    if len(pages) != gray:
        raise ValueError(f"expected {gray} gray pages, found {len(pages)} images and {len(uploads)} uploads")
    for shot, upload in zip(pages, uploads):
        page_shades(tools, events, shot, panel, upload)


def check(args, name, parts):
    final = args.cards / name / "card.img"
    ledger.verify_card(final, parts["card"])
    # Each run compares every byte with this same card, including the FAT.
    # Its SHA-256 and free cluster count therefore describe every successful run.
    expected = digest(final)
    free = free_clusters(final)
    panel = parts["panel"]
    first = None
    for run in range(1, args.runs + 1):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            # This compares all CS intervals and request kinds in order, each marked
            # shot against its source replay, and every sector (including attributes).
            settings_run.check(args, name, parts, root)
            reader_inputs.check(name, args.batch / name / name / "run", root / "log")
            if name.endswith("-indic-list"):
                sleep_shades(root / "events", args.batch / name / name / "run", parts)
            elif name in PAGES:
                shot, = (args.batch / name / name / "run/shots").glob("*.png")
                page_shades(args.tools, root / "events", shot, panel)
            elif name in READER:
                reader_shades(args.tools, root / "events", args.batch / name / name / "run", parts)
            # Also compare the native event stream and every observed replay between runs.
            actual = {p.name: digest(p) for p in root.glob("events*")}
            if first is not None and first != actual:
                raise ValueError(f"{name}: different panel events or replays on repeat")
            first = actual
        print(name, run, len(parts["shots"]), len(panel["cs"]), panel["refreshes"],
              ",".join(panel["requests"]), len(parts["card"]), free, expected, sep="\t", flush=True)


def replay(args, recordings, names, definitions):
    args.batch = recordings / "slice-p"
    args.cards = recordings / "cards"
    args.samples = recordings
    args.replay = True
    for name, parts in ledger.records(args.batch, args.build, names, definitions):
        check(args, name, parts)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tools", "build", "recordings"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--heap", type=int, required=True, help="measured chip DRAM budget in bytes")
    parser.add_argument("--runs", type=int, choices=(1, 2), default=2)
    parser.add_argument("--lane", choices=("stock", "launch", "rename", "files79"), default="stock")
    parser.add_argument("cases", nargs="*")
    args = parser.parse_args()
    if args.lane == "files79":
        # Grid rename puts the heap before the mark. Keep its receipts and
        # contract separate, in the order supplied by the sealed roster.
        if not args.cases or not set(args.cases) <= set(LISTS + OPEN + GRID_RENAME):
            parser.error("expected Files cases")
        for grid, batch in groupby(args.cases, key=GRID_RENAME.__contains__):
            lane = "rename" if grid else "stock"
            replay(args, args.recordings / lane, list(batch), rename_contracts if grid else recording.definitions)
        return
    defaults, allowed, definitions = {
        "stock": (STOCK, CASES + BROKEN + PAGES + READER, recording.definitions),
        "rename": (RENAME, RENAME + GRID_RENAME, rename_contracts),
        "launch": (CANCEL, CANCEL, cancel_contracts),
    }[args.lane]
    names = args.cases or defaults
    if not set(names) <= set(allowed):
        parser.error(f"unexpected X3 case for {args.lane}")
    replay(args, args.recordings, names, definitions)


if __name__ == "__main__":
    main()
