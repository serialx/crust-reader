"""Paired X3 sleep selections. Real calls/tails, callback-table witnesses, and physical-tail closures."""

import hashlib
import json
import re
import struct
import sys
from pathlib import Path

from graph_inventory import graph, png_read_thunk

gh_release = sys.argv[4:] == ["--gh-release"]
work, physical, out = map(Path, sys.argv[1:4] if gh_release else sys.argv[1:])
f, g, indirect, body = graph(work)
phys = json.loads(physical.read_text())
rows = {}
compiled_out = {}
ev = {}
dyn = {}
site_filter = {}


def match(s):
    if s in f:
        return s
    hits = [n for n in f if s in n and "non-virtual thunk" not in n]
    assert len(hits) == 1, (s, hits)
    return hits[0]


def maybe(s):
    return next((n for n in f if n.startswith(s) and "::{lambda" not in n), None)


def oneprefix(prefix):
    return match(prefix)


symbols = (work / "symbols.txt").read_text().splitlines()
elf = (work / "firmware.elf").read_bytes()
assert hashlib.sha256(elf).hexdigest() == phys["elf_sha256"]
phoff = struct.unpack_from("<I", elf, 28)[0]
size, count = struct.unpack_from("<HH", elf, 42)
segments = [struct.unpack_from("<8I", elf, phoff + i * size) for i in range(count)]


def ptr(symbol, offset):
    (a,) = [int(s.split()[0], 16) + offset for s in symbols if s.endswith(" " + symbol)]
    for kind, i, v, _, length, *_ in segments:
        if kind == 1 and v <= a <= v + length - 4:
            target = struct.unpack_from("<I", elf, i + a - v)[0]
            return next(n for n, r in f.items() if int(r["address"], 16) == target)
    raise ValueError(symbol)


sleep = ptr("(anonymous namespace)::appRuntime()::runtime", 0x60)
rust_sleep = "xp_sleep_replay" in f
if not rust_sleep:
    legacy = ptr("ActivityManager::begin(XpAppRuntime const&)::legacy", 8)
    on = ptr("vtable for SleepActivity", 20)
enter = match("Services<xp_ffi::app::Owner>>::enter")


def binding(a, b, why):
    assert indirect[a] or re.search(r"\bjr\s+a[0-7]", body[a]), a
    dyn[a, b] = why


# S1 can inline the sleep helper. Four entry calls here, plus the optional join in sleep_events.
driver = "xp_ffi::app::driver::sleep"
if driver not in f:
    driver = "xp_app_loop"
binding(driver, sleep, "Runtime.sleep_enter +0x60")
if not rust_sleep:
    binding(enter, legacy, "legacy enter +8")
    binding(legacy, on, "Sleep vtable +12 after address point")
entry = [
    "loopTask(void*)",
    "loop()",
    "ActivityManager::loop()",
    "xp_app_loop",
    *([driver] if driver != "xp_app_loop" else []),
    sleep,
    "ActivityManager::goToSleep(bool)",
    match("::send(XpAppEvent const&)"),
    "xp_app_event",
    match(">>::drain::<xp_ffi::app::App>"),
    *([match(">>::install::<xp_ffi::app::App>")] if any(">>::install::<xp_ffi::app::App>" in name for name in f) else []),
    enter,
    *([match("<xp_ffi::app::sleep_device::Screen>::enter")] if rust_sleep else [
        legacy, on, match("SleepActivity::renderSleepRoute(unsigned char")]),
]
# Qualified dispatch prefixes use each caller's nominal frame. A tail call that has already
# restored SP consumes no frame; use its DWARF CFA at that instruction.
cfa = {}
for block in (work / "frames-interp.txt").read_text().split("\n\n"):
    m = re.search(r" pc=([0-9a-f]+)\.\.", block)
    if m:
        cfa[int(m[1], 16)] = [
            (int(a, 16), int(n)) for a, n in re.findall(r"^([0-9a-f]{8})\s+sp\+(\d+)\b", block, re.M)
        ]


def indirect_proof(a, b):
    lines = body[a].splitlines()
    allpcs = {c["pc"] for c in indirect[a]}
    sites = []
    for i, line in enumerate(lines):
        pc = line.split(":")[0]
        if pc not in allpcs and not re.search(r"\bjr\s+a[0-7]\s*$", line):
            continue
        reg = line.split()[-1]
        window = lines[max(0, i - (64 if rust_sleep and (a, b) in site_filter else 10)) : i]
        if (a, b) in site_filter and not site_filter[a, b](reg, window):
            continue
        if a == "xp_store_load" and pc != sorted(allpcs)[0]:
            continue
        slot = (
            96
            if a == driver
            else 8
            if not rust_sleep and a == enter
            else 12
            if not rust_sleep and a == legacy
            else 12
            if b == "HalFile::write(unsigned char const*, unsigned int)"
            else 8
            if b == "HalFile::write(unsigned char)"
            else None
        )
        if slot is not None:
            writes = [l for l in window if re.search(r"\b(?:lw|li|mv|addi|lui|add)\s+" + reg + r",", l)]
            if not writes or not re.search(r"\blw\s+" + reg + "," + str(slot) + r"\(", writes[-1]):
                continue
        sites.append(dict(pc=pc, instructions=window + [line]))
    assert sites, (a, b)
    if (a, b) == (driver, sleep):
        assert len(sites) == 4, sites
    return dict(target=f[b]["address"], callee_frame=f[b]["frame"], sites=sites)


def witness(a, b):
    key = a + " -> " + b
    if key in ev:
        return ev[key]["frame"]
    nominal = f[a]["frame"]
    direct = [c["pc"] for c in f[a]["calls"] if c["name"] == b]
    tail = [l for l in body[a].splitlines() if re.search(r"\b(?:j|jr)\s", l) and "<" + b + ">" in l]
    assert direct or tail or (a, b) in dyn, (a, b)
    frame = nominal
    if tail and not direct and (a, b) not in dyn and a not in entry[:-1]:

        def live(line):
            pc = int(line.split(":")[0], 16)
            known = [v for addr, v in cfa.get(int(f[a]["address"], 16), []) if addr <= pc]
            return known[-1] if known else nominal

        frame = max(map(live, tail))
    ev[key] = dict(
        frame=frame,
        direct=direct,
        tail=tail,
        callee=f[b]["address"],
        callee_frame=f[b]["frame"],
        binding=dyn.get((a, b)),
    )
    if (a, b) in dyn:
        ev[key]["indirect"] = indirect_proof(a, b)
    return frame


def report(label, chain):
    # Keep the cross-image presentation labels stable. The chain retains the linked function signatures.
    label = label.replace("renderScreenReadyBmp(HalFile&, char const*, bool&)", "renderScreenReadyBmp(HalFile&)")
    label = label.replace("renderScreenReadyBmp(HalFile&, char const*)", "renderScreenReadyBmp(HalFile&)")
    label = label.replace("renderBmpFile(HalFile&, char const*, SleepActivity::BmpSource", "renderBmpFile(HalFile&, SleepActivity::BmpSource")
    chain = [n for n in chain if n]
    prefix = sum(witness(a, b) for a, b in zip(chain, chain[1:]))
    last = chain[-1]
    tails = phys["roots"].get(last, {"entry": {"bytes": f[last]["frame"]}})
    rows[label] = {
        k: dict(total=prefix + v["bytes"], margin=8192 - prefix - v["bytes"], root=last, chain=chain)
        for k, v in tails.items()
        if v["bytes"] >= 0
    }


def paths(a, b, via=()):
    allowed = set(via) | {b}

    def recurse(n, seen):
        if n == b:
            return [n]
        for t in sorted((g[n] | {y for x, y in dyn if x == n}) & allowed - set(seen)):
            p = recurse(t, seen + [t])
            if p:
                return [n] + p
        return []

    path = recurse(a, [a])
    assert path, (a, b, via)
    return path[1:]


def connect(chain, end, via=()):
    return chain + paths(chain[-1], end, via)


if "xp_store_begin_load" in f:
    # The typed record conversion now follows the read in the caller. Only
    # admit direct linked edges, including when setup inlines the adapter.
    caller = ["loopTask(void*)", "setup()"]
    adapter = maybe("CrossPointState::loadFromFile(") if "xp_state_persist" in f else maybe("PersistableStore<CrossPointState>::loadFromFile(")
    if adapter:
        caller = connect(caller, adapter)
    boot = connect(caller, "xp_store_begin_load")
    if "xp_state_persist" in f:
        load = connect(caller, "xp_state_persist")
    else:
        load = connect(caller, "xp_store_state_load", [match("CrossPointState::fromJson(")])
    read_document = [name for name in f if name.startswith("xp_ffi::settings::read_document")]
    write_document = ["xp_store_write_document"]
else:
    get = match("PersistableStoreBase::readDocFromFile(")
    if "xp_store_read_document" in f:
        read_document = ["xp_store_read_document"]
        write_document = ["xp_store_write_document"]
    else:
        ops = match("::DocumentIo::ops()::{lambda")
        binding("xp_store_document", ops, "DocumentIo::ops single persist callback for op 0..5")
        read_document = write_document = ["xp_store_document", ops]
    bootstrap = match("PersistableStore<CrossPointState>::loadFromFile()::{lambda(void*)#1}")
    binding(
        "xp_store_load",
        bootstrap,
        "setup instantiates PersistableStore<CrossPointState>::loadFromFile load callback",
    )
    boot = ["loopTask(void*)", "setup()", "xp_store_load", bootstrap]
    read_document = [get, *read_document]
    load = boot + [match("CrossPointState::fromJson("), "xp_store_state_load"]
for label, r in [
    ("exists", "HalStorage::exists(char const*)"),
    ("read", "HalStorage::readFile(char const*)"),
]:
    if gh_release and label == "exists":
        # The two zero-frame shims tail to the 96 B storage entry.
        via = ["xp_store_exists", "xp_native_sd_path_exists", r]
        assert [f[n]["frame"] for n in via] == [0, 0, 96]
        report("boot/shuffle state " + label, connect(boot, via[0], read_document) + via[1:])
    else:
        report("boot/shuffle state " + label, connect(boot, r, [*read_document, "xp_store_exists", "xp_store_read"]))
report("boot/decode state fields", load)
rootnum = match("<xp_ffi::settings::JsonOps>::root_num")
rootput = match("<xp_ffi::settings::JsonOps>::root_put")
if "xp_store_input" in f:
    jsonget = match("xp_ffi::settings::wire::get_number")
    jsonput = match("xp_ffi::settings::wire::put")
    parse = match("xp_store_input")
    serialize = match("xp_store_output_finish")
    binding(rootnum, jsonget, "xp_store_input installs wire::get_number in JsonOps.number")
    binding(rootput, jsonput, "xp_store_output installs wire::put in JsonOps.put")
else:
    jsonget = match(
        "store_bridge::JsonInput::ops()::{lambda(void*, XpStoreJsonPath const*, unsigned long, unsigned long long)#1}"
    )
    jsonput = match(
        "store_bridge::Json::ops()::{lambda(void*, XpStoreJsonPath const*, unsigned long, unsigned long long, XpStoreBytes)"
    )
    binding(rootnum, jsonget, "root_num -> JsonInput::ops.query for U32 / prior scalar fields")
    binding(rootput, jsonput, "root_put -> Json::ops.put for numbers")
    parse = next(n for n in g[ops] if "::parseVariant<" in n)
    serialize = next(n for n in g[ops] if "::JsonSerializer<" in n)
report("boot/JSON scalar or missing field", load + [rootnum, jsonget])
report("boot/parse state document", connect(boot, parse, read_document))
log = "logPrintf(char const*, char const*, char const*, ...)"
save = match("xp_ffi::settings::save::save_sleep_state")
pre = entry[: entry.index(sleep)] + [save]
sf = pre + [match("<xp_ffi::settings::State>::write") if "xp_state_persist" in f else "xp_store_state_save"]
report("pre-dispatch/state fields", sf)
report("pre-dispatch/JSON scalar write", sf + [rootput, jsonput])
report("pre-dispatch/serialize flat state document", pre + [serialize])
if "xp_state_save_end" in f:
    state_end = "xp_state_save_end"
else:
    state_end = ptr("XP_STATE_STORAGE", 4)
    binding(save, state_end, "XP_STATE_STORAGE.end logs a failed save before unlocking")
    site_filter[save, state_end] = lambda reg, lines: any(
        re.search(r"\blw\s+" + reg + r",.*<XP_STATE_STORAGE\+0x4>", line) for line in lines
    )
report("pre-dispatch/state write failure log", pre + [state_end, log])
state_io = match("PersistableStoreBase::beginReaderSave(char const*, void*, XpStoreSink*, XpStorePersistOps*) const::{lambda")
binding(save, state_io, "CrossPointState.cpp installs beginReaderSave file operations")
site_filter[save, state_io] = lambda reg, lines: any(
    re.search(r"\bli\s+a1,[35]$", line) for line in lines[-3:]
)
store = pre + [state_io]
for op in ["HalStorage::mkdir(char const*, bool)", "HalStorage::writeFile(char const*, String const&)"]:
    report("pre-dispatch/state save " + op, store + [op])
if rust_sleep:
    from rust_sleep import measure
    measure(work, f, g, body, indirect, phys, entry, binding, site_filter, ptr, report, rows, ev, out,
            witness=witness, gh_release=gh_release)
    sys.exit(0)


native = lambda name: match("SleepActivity::" + name + "(")
custom = native("renderCustomSleepScreen")
overlay = native("renderTransparentCustomSleepScreen")
cover = match("SleepActivity::renderCoverSleepScreen(")
clone = maybe(cover + " [clone")
bmap = maybe("(anonymous namespace)::showSleepBitmapBands(")
default = native("renderDefaultSleepScreen")
for tag, method in [
    ("default", default),
    ("blank", native("renderBlankSleepScreen")),
    ("quick", native("renderLastScreenSleepScreen")),
]:
    report(tag + "/display", entry + [method])
coverDispatch = entry + [cover]
book = coverDispatch + ([clone] if clone else [])
bookfile = maybe("SleepActivity::renderBookCoverFile(")
coverdraw = connect(
    coverDispatch, bookfile, [n for n in [clone] if n]
)
# Failed XTC/EPUB attempt: the base calls back from the cover body, candidate returns to route switch.
old = bool(clone and entry[-1] in g[clone])
fallback = book + [entry[-1]] if old else entry
customBmp = maybe("SleepActivity::renderCustomSleepBmp(")
select = match("::selectRandomSleepFile(")
scan = match("::findNextSleepCandidate(")
read = "HalStorage::openFileForRead(char const*, char const*, HalFile&)"
write = read.replace("ForRead", "ForWrite")
readOver = match("HalStorage::openFileForRead(char const*, std::__cxx11")
overlayPath = native("renderSleepOverlayPath")
overlayFile = match("SleepActivity::renderSleepOverlayFile(HalFile&, char const*")
overlayClone = maybe("SleepActivity::renderRegularSleepOverlay(") or maybe(overlayFile + " [clone")
png = native("renderTransparentOverlayPng")
draw = maybe("ViewerImagePresentation::readPlacedBitmap(")
placed = maybe("PlacedSleepBitmap::read(Bitmap&")
mono = maybe("ViewerImagePresentation::readBitmap(")
regular_overlay = maybe("(anonymous namespace)::showSleepOverlayBitmap(")
overlay_read = maybe("PlacedSleepBitmap::readOverlay(")
readrow = match("Bitmap::readNextRow(unsigned char*, unsigned char*) const")
put = match("PersistableStoreBase::writeDocToFile(")
png_file_read = match("(anonymous namespace)::readFile(void*, unsigned long, unsigned char*, unsigned int)")
png_read_name = "(anonymous namespace)::read(void*, unsigned long, unsigned char*, unsigned int)"
png_thunk = "PNG Context input callback from PngToFramebufferConverter.cpp"
png_thunk_body = png_read_thunk(body[png_read_name], png_file_read)
png_thunk_address = png_thunk_body.split()[0]
(png_thunk_symbol,) = [
    r
    for line in (work / "resolved-calls.jsonl").open()
    if (r := json.loads(line))["address"] == png_thunk_address
]
assert png_thunk_symbol["name"] == png_read_name and png_thunk_symbol["frame"] == 0
f[png_thunk] = png_thunk_symbol
g[png_thunk] = {png_file_read}
body[png_thunk] = png_thunk_body
png_info = match("xp_core::png::info::<xp_ffi::png::Services>")
png_input = match("<xp_core::png::Decoder>::input::<xp_ffi::png::Services>")
for caller in (png_info, png_input):
    binding(
        caller,
        png_thunk,
        "XpPngServices.read +4, the Context read thunk installed by PngToFramebufferConverter::decodeOverlay",
    )
    site_filter[caller, png_thunk] = lambda reg, lines: any(
        re.search(r"\blw\s+" + reg + r",4\(\w+\)", line) for line in lines
    )
dimensions = ["xp_png_dimensions"]
if "xp_core::png::info::<xp_ffi::png::Input>" in f:
    dimensions.append("xp_core::png::info::<xp_ffi::png::Input>")
binding(
    dimensions[-1],
    png_file_read,
    "xp_png_dimensions second native argument: readFile, preserved in s0",
)
site_filter[dimensions[-1], png_file_read] = lambda reg, lines: reg == "s0"
decode_step = "xp_ffi::png::decode_rows" if "xp_ffi::png::decode_rows" in f else match(
    "<xp_core::png::Decoder>::decode::<xp_ffi::png::Services, xp_ffi::png::xp_png_render::{closure#0}>"
)
png_refill = match("<xp_core::png::Decoder>::refill::<xp_ffi::png::Services>")
png_byte = match("<xp_core::png::Decoder>::byte::<xp_ffi::png::Services>")
png_stream = [decode_step, png_refill, png_byte, png_input, png_thunk, png_file_read]
for tag, chain in [("cover", book)]:
    lookup = [n for n in [clone, maybe("(anonymous namespace)::findBookCover(")] if n]
    for s in ["Xtc::load()", "Xtc::generateCoverBmp() const"]:
        report(tag + "/" + s, connect(coverDispatch, s, lookup))

    # Preserve the reference labels for the two branches of the shared transaction.
    load = connect(coverDispatch, "xp_app_sleep_book_load", lookup)
    report("cover/Epub::load(bool, bool)", load + [match("HomeCover>::load_cover")])
    report("cover/Epub::generateCoverBmp(bool, bool) const", load + [match("HomeCover>::generate")])
    report(
        "cover/open rendered book",
        connect(coverDispatch, read, [v for v in [clone, bookfile, readOver] if v]),
    )
    report(
        "cover/parse header",
        connect(coverDispatch, "Bitmap::parseHeaders()", [v for v in [clone, bookfile] if v]),
    )
    report("cover/image rows", coverdraw + [bmap, draw, placed, readrow, "HalFile::read(void*, unsigned int)"])
    report("cover/missing default", fallback + [default])


def selector(label, chain):
    for target in [
        "HalStorage::open(char const*, int)",
        "HalFile::openNextFile()",
        "HalFile::getName(char*, unsigned int)",
        "Bitmap::parseHeaders()",
        "HalFile::read(void*, unsigned int)",
    ]:
        report(label + "/scan " + target, connect(chain + [select], target, [scan] + [n for n in f if "::isValidSleepCandidate(" in n]))
    report(
        label + "/state fields", chain + [select, match("CrossPointState::toJson("), "xp_store_state_save"]
    )
    sf = chain + [select, match("CrossPointState::toJson("), "xp_store_state_save"]
    report(label + "/JSON scalar write", sf + [rootput, jsonput])
    report(
        label + "/serialize flat state document", connect(chain + [select, put], serialize, write_document)
    )
    for op in ["HalStorage::mkdir(char const*, bool)", "HalStorage::writeFile(char const*, String const&)"]:
        report(label + "/state save " + op, connect(chain + [select, put], op, [*write_document, "xp_store_mkdir", "xp_store_write"]))
    cycle = "SleepImageCycle::next(unsigned short)"
    if cycle in f:
        report(label + "/shuffle next", chain + [select, cycle])
    report(label + "/no selection", chain + [default])


for lbl, prefix in [("custom", entry), ("cover -> custom", fallback)]:
    chain = prefix + [custom]
    selector(lbl, chain)
    c = chain + ([customBmp] if customBmp else [])
    report(lbl + "/source open", connect(c, read, [readOver]))
    helpers = [
        n
        for n in f
        if n.startswith(("SleepActivity::renderScreenReadyBmp(", "SleepActivity::renderBmpFile("))
    ]
    for n in helpers or [None]:
        h = c + ([n] if n else [])
        report(lbl + "/parse " + (n or "source"), h + ["Bitmap::parseHeaders()"])
        extent = "Bitmap::hasCompletePixelData() const"
        if extent in g[h[-1]]:
            report(lbl + "/cached pixel extent", h + [extent, "HalFile::fileSize64()"])
        report(
            lbl + "/image rows " + (n or "source"),
            h + [bmap, draw, placed, readrow, "HalFile::read(void*, unsigned int)"],
        )
    if customBmp:
        key = maybe("SleepCoverCache::makePaths(")
        if key or "snprintf" in g[customBmp]:
            kpath = c + ([key] if key else [])
            for target in ["snprintf", "std::_Hash_bytes(void const*, unsigned int, unsigned int)"] + (
                ["operator new[](unsigned int, std::nothrow_t const&)"]
                if "operator new[](unsigned int, std::nothrow_t const&)" in g[kpath[-1]]
                else []
            ):
                report(
                    lbl + "/cache key " + target,
                    connect(
                        kpath, target, [n for n in f if n.startswith("std::hash<std::basic_string_view")]
                    ),
                )
            for target in ["HalFile::modificationTime()", "HalFile::size()"]:
                report(lbl + "/cache source " + target, c + [target])
        for target in [
            read,
            write,
            "HalStorage::exists(char const*)",
            "HalStorage::rename(char const*, char const*)",
            "HalStorage::remove(char const*)",
            "HalFile::close()",
        ]:
            report(
                lbl + "/cache " + target,
                connect(
                    c, target, [readOver, match("HalStorage::openFileForWrite(char const*, std::__cxx11")]
                ),
            )
        conv = next(
            n for n in f if n.startswith("BmpToBmpConverter::bmpFileToBmpStream") and "lambda" not in n
        )
        cc = c + [conv]
        if "Bitmap::hasCompletePixelData() const" in g[conv]:
            report(
                lbl + "/converter pixel extent",
                cc + ["Bitmap::hasCompletePixelData() const", "HalFile::fileSize64()"],
            )
        row = match("Bitmap::readRowGray(")
        via = [n for n in f if n.startswith(conv + "::{lambda")]
        for t in [
            (
                "HalFile::seek64(unsigned long long)"
                if "HalFile::seek64(unsigned long long)" in g[row]
                else "HalFile::seek(unsigned int)"
            ),
            "HalFile::read(void*, unsigned int)",
        ]:
            report(lbl + "/convert " + t, connect(cc, row, via) + [t])
        report(lbl + "/conversion failure", cc + [log])
        if via:
            report(lbl + "/row failure", cc + [via[0], log])
        for helper, target in [
            (match("::writeLE(Print&"), "HalFile::write(unsigned char)"),
            (None, "HalFile::write(unsigned char const*, unsigned int)"),
        ]:
            root = cc + ([helper] if helper else [])
            binding(
                root[-1],
                target,
                "converter output is HalFile; single-byte or buffer Print virtual overload",
            )
            report(lbl + "/convert " + target, root + [target])
for lbl, start in [
    ("overlay", entry + [overlay]),
    ("cover fails -> overlay", fallback + [overlay]),
    ("cover drawn + overlay", coverdraw + [overlay]),
]:
    selector(lbl, start)
    path = start + [overlayPath]
    report(lbl + "/root or selected BMP open", connect(path, read, [readOver]))
    report(lbl + "/PNG exists", path + ["HalStorage::exists(char const*)"])
    report(lbl + "/PNG dimensions", path + [png, match("PngToFramebufferConverter::getDimensionsStatic(")])
    report(lbl + "/PNG decode", path + [png, maybe("SleepOverlayPixels::readPng(std::"), match("PngToFramebufferConverter::decodeOverlay(")])
    alpha = path + [overlayFile]
    report(
        lbl + "/alpha row",
        alpha + [ "HalFile::read(void*, unsigned int)"],
    )
    regular = alpha + ([overlayClone] if overlayClone else [])
    report(lbl + "/regular BMP row", regular + [regular_overlay, overlay_read, placed, readrow, "HalFile::read(void*, unsigned int)"])
    if lbl == "cover drawn + overlay":
        report(
            lbl + "/plain book if overlay missing",
            start + [bmap, draw, placed, readrow, "HalFile::read(void*, unsigned int)"],
        )
        # SleepActivity.cpp:1081-1100,1251-1290. A prepared cover is
        # read once and supplied to the gray band source for both planes.
        cover_rows = maybe("ViewerImagePresentation::readCoverRows(")
        preparations = [n for n in f if n.startswith("(anonymous namespace)::prepareCover(")]
        for mode, gray_prefix in [
            ("PNG", path + [png, maybe("(anonymous namespace)::showPngCoverBands(")]),
            ("alpha BMP", alpha + [maybe("(anonymous namespace)::showAlphaCoverBands(")]),
            ("regular BMP", regular + [regular_overlay, maybe("(anonymous namespace)::showRegularCoverBands(")]),
        ]:
            label = lbl + "/gray cover " + mode + " LSB and MSB"
            gray_prefix = connect(gray_prefix, cover_rows, preparations)
            report(label + " rewind", gray_prefix + ["Bitmap::seekUnditheredRow(int) const", "HalFile::seek(unsigned int)"])
            report(label + " image rows", gray_prefix + [placed, readrow, "HalFile::read(void*, unsigned int)"])
# Report the branch after a failed leaf as well as the successful row I/O.
# Each selected log format in these rows uses integers, strings or literal text.
for label, chain in [(k, next(iter(v.values()))["chain"]) for k, v in list(rows.items())]:
    if "/scan HalFile::openNextFile()" in label:
        cursor = chain[:-1]
        if log in g[cursor[-1]]:
            report(label.split("/scan ")[0] + "/scan skipped or invalid entry log", cursor + [log])
        else:
            # SleepActivity.cpp:539 is LOG_DBG. Release must have the
            # empty Activity::onEnter too (Activity.cpp:10, platformio.ini:344).
            assert any(" 00000002 T Activity::onEnter()" in text for text in symbols)
            compiled_out[label.split("/scan ")[0] + "/scan skipped or invalid entry log"] = cursor[-1]
    if "/state save HalStorage::writeFile(" in label and put in chain:
        w = chain[: chain.index(put) + 1]
        report(label.split("/state save ")[0] + "/state write failure log", w + [log])
    if label.endswith("/source open"):
        origin = label.rsplit("/", 1)[0]
        worker = chain[: chain.index(customBmp) + 1] if customBmp else chain[: chain.index(custom) + 1]
        if log in g[worker[-1]]:
            report(origin + "/source or cache failure log", worker + [log])
    if readrow in chain:
        # Bitmap.cpp now reports row errors directly, including monochrome.
        prefix = chain[:chain.index(readrow)]
        report(label + " draw failure log", prefix + [readrow, log])
        if draw in chain:
            prefix = chain[:chain.index(draw)] + [mono]
        report(label + " 1-bit row", prefix + [readrow, "HalFile::read(void*, unsigned int)"])
        report(label + " 1-bit allocation or read failure log", prefix + [readrow, log])
    if label.endswith("/PNG dimensions") or label.endswith("/PNG decode"):
        report(label + " input open", connect(chain, read, [readOver]))
        if log in g[chain[-1]]:
            report(label + " error log", chain + [log])
        if label.endswith("/PNG dimensions"):
            stages = {"header": chain + dimensions + [png_file_read]}
        else:
            render = chain + ["xp_png_overlay"]
            stages = {"info": render + [png_info, png_thunk, png_file_read], "IDAT": render + png_stream}
        for stage, prefix in stages.items():
            for action in [
                "HalFile::position() const",
                "HalFile::seek(unsigned int)",
                "HalFile::read(void*, unsigned int)",
            ]:
                report(label + " " + stage + " -> " + action, prefix + [action])
    if label.endswith("/root or selected BMP open"):
        screen = chain[: chain.index(overlay) + 1]
        if log in g[overlay]:
            report(label.split("/root or")[0] + "/overlay unavailable", screen + [log])
    if label.endswith("/alpha row"):
        af = chain[: chain.index(overlayFile) + 1]
        if log in g[overlayFile]:
            report(label + " header or buffer failure log", af + [log])
    if label.endswith("/regular BMP row"):
        rf = chain[: chain.index(regular_overlay)]
        if log in g[rf[-1]]:
            report(label + " invalid header log", rf + [log])
    if label == "cover/Xtc::load()":
        report("cover/XTC load error log", chain + [log])
        if log in g[chain[-2]]:
            report("cover/book unavailable or generation failed log", chain[:-1] + [log])
    if chain[-1] == "Bitmap::parseHeaders()":
        parser = chain[-1]
        for target in sorted(g[parser] & phys["roots"].keys()):
            report(label + " -> " + target, chain + [target])
        dither = "Bitmap::setDithering(bool)"
        if dither in g[parser]:
            for target in sorted(g[dither] & phys["roots"].keys()):
                report(label + " -> " + target, chain + [dither, target])
        for helper in sorted(n for n in g[parser] if n.startswith("Bitmap::readLE")):
            for target in sorted(g[helper] & phys["roots"].keys()):
                report(label + " -> " + helper + " -> " + target, chain + [helper, target])
out.write_text(json.dumps(dict(elf=phys["elf_sha256"], rows=rows, compiled_out=compiled_out, edges=ev), indent=2))
print(len(rows), "branches")
