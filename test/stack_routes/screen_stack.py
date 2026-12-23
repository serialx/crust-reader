"""Audit the extra X3 simple-screen paths on an already inspected ELF."""

import argparse
from collections import defaultdict
from functools import cache
import gzip
import hashlib
import json
from pathlib import Path
import re
import struct

from widget_selectors import prove as prove_widget_selectors
import settings_rows
import settings_theme
import settings_section

BASE = "fd35edb216f6c273ff389b08f9da49eb13f72794c2e99f7e883424cafae734e4"
SIMPLE = "xp_ffi::app::scene::simple::try_paint"
RENDER = "xp_ui::ffi::render"
WALK = "xp_ui::draw::walk"
RASTER = "<xp_ui::ffi::Raster as xp_ui::draw::Sink>::paint"
RESOURCE = "xp_ffi::app::scene::simple::resource"
VALID = "xp_ffi::app::scene::simple::valid"
NATIVE = "SettingsUiActivity::render(RenderLock&&)"
ADAPTER = "RustActivityAdapter::render(RenderLock&&)"
LIST_LOAN = ("xp_native_simple_band_prepare", "replayReaderList(XpUiScene const&, void*)")
SHELF = tuple(f"prepare{name}(ListBandPresentation&, XpUiScene const&, XpUiPaint const&, XpReaderListResources const&)"
              for name in ("ReaderList", "Shelf"))
DRAW = "GfxRenderer::drawUiScene(XpUiScene const&, XpUiPaint const*) const"
PAINT = "RustActivityAdapter::paintRustScene(XpUiScene const&, bool)"
OBSERVE = "xp_ffi::font_runtime::screen::observe"
P = "SimpleScreenPresentation::"
HEADER_PAINTER = "header_paint::"
SDK_HEADER = "void freeink::ui::header<1u>("
LIMITS = {"loop": 8192, "render": 6656}


def read(path):
    return json.loads(path.read_bytes())


class Image:
    def __init__(self, work, tool_prefix="riscv32-esp-elf-"):
        self.elf = work / "firmware.elf"
        self.addr2line = tool_prefix + "addr2line"
        self.blob = self.elf.read_bytes()
        self.digest = hashlib.sha256(self.blob).hexdigest()
        rows = read(work / "inspection.json")
        assert rows["elf_sha256"] == self.digest
        self.frame = {}
        self.address = {}
        for r in rows["frames"]:
            n = r["name"]
            self.frame[n] = max(self.frame.get(n, 0), r["fixed_frame"])
            self.address[int(r["address"], 16)] = n
        self.tables = {}
        self.objects = {}
        for line in (work / "symbols.txt").read_text().splitlines():
            symbol = re.match(r"(\w+) (\w+) \w (.+)$", line)
            if symbol:
                self.objects[symbol[3]] = (int(symbol[1], 16), int(symbol[2], 16))
            m = re.match(r"(\w+) (\w+) \w vtable for (.+)$", line)
            if m:
                self.tables[m[3]] = (int(m[1], 16), int(m[2], 16))
        self.blocks = {
            m[2]: m[0]
            for m in re.finditer(
                r"^([0-9a-f]+) <(.+)>:\n(?:[^\n]+\n)+", (work / "all-disassembly.txt").read_text(), re.M
            )
        }
        self.proof = {}
        self.cfi = {}
        for fde in re.split(r"(?m)^(?=[0-9a-f]+ .* FDE )", (work / "frames-interp.txt").read_text()):
            span = re.search(r"pc=(\w+)\.\.(\w+)", fde)
            if span:
                self.cfi[int(span[1], 16)] = [
                    (int(pc, 16), cfa)
                    for pc, cfa in re.findall(r"(?m)^([0-9a-f]+) (\S+)", fde)
                    if int(span[1], 16) <= int(pc, 16) < int(span[2], 16)
                ]
        self.restored = {}

    def prove_restored(self, a, b):
        jumps = [l for l in self.proof[a, b] if re.search(r"\s(?:jalr?|jr|j)\s+", l)]
        entry = int(self.blocks[a].split(" ", 1)[0], 16)
        result = []
        for line in jumps:
            pc = int(line.split(":")[0], 16)
            cfa = next((cfa for at, cfa in reversed(self.cfi.get(entry, [])) if at <= pc), None)
            result.append([line, cfa])
        if result and all(cfa == "sp+0" for _, cfa in result):
            self.restored[a, b] = result

    def one(self, prefix):
        (name,) = (n for n in self.frame if n.startswith(prefix))
        return name

    @cache
    def outgoing(self, n):
        return {
            m[1]
            for m in re.finditer(r"\s(?:jalr?|jr|j)\s+[^\n]*? <(.+)>$", self.blocks[n], re.M)
            if m[1] in self.frame and m[1] != n
        }

    def lines(self, n, pattern):
        lines = [l.strip() for l in self.blocks[n].splitlines()[1:] if re.search(pattern, l)]
        assert lines, (n, pattern)
        return lines

    def edge(self, a, b):
        assert b in self.outgoing(a), (a, b)
        self.proof[a, b] = self.lines(a, r"\s(?:jalr?|jr|j)\s+.*<" + re.escape(b) + ">$")
        return b

    def indirect(self, a, b, register, binding):
        self.proof[a, b] = list(
            dict.fromkeys([*self.proof.get((a, b), []), *self.lines(a, r"\s(?:jalr|jr)\s+" + register + "$"), *binding])
        )
        return b

    def raster_resource(self, callback, initializer):
        (load,) = self.lines(RASTER, r"lw\s+t1,16\(a0\)")
        tail = self.blocks[RASTER].split(load, 1)[1]
        jump = next(line.strip() for line in tail.splitlines() if re.search(r"\s(?:jalr?|jr|j)\s+", line))
        assert re.search(r"\sjr\s+t1$", jump), (RASTER, jump)
        self.proof[RASTER, callback] = [load, jump, *initializer]
        self.prove_restored(RASTER, callback)

    def virtual(self, caller, offset, table):
        target, fact = self.slot(table, offset)
        (load,) = self.lines(caller, rf"lw\s+(\w+),{offset}\(a5\)")
        reg = re.search(r"lw\s+(\w+),", load)[1]
        after = self.blocks[caller].split(load, 1)[1]
        site = next(line.strip() for line in after.splitlines() if re.search(r"\s(?:jr|jalr)\s+" + reg + "$", line))
        self.proof[caller, target] = list(dict.fromkeys([*self.proof.get((caller, target), []), load, site, fact]))
        return target

    def initializer(self, n, callback):
        return self.lines(n, r"\s(?:addi|la)\s+.*<" + re.escape(callback) + ">$")

    def slot(self, table, slot):
        addr, size = self.tables[table]
        assert 8 + slot < size
        pc = addr + 8 + slot
        (value,) = struct.unpack("<I", self.bytes_at(pc, 4))
        return self.address[value], f"{table} vptr+{slot} at {pc:#x} = {value:#x}"

    def bytes_at(self, pc, size):
        offset = struct.unpack_from("<I", self.blob, 28)[0]
        step, count = struct.unpack_from("<HH", self.blob, 42)
        for i in range(count):
            typ, off, va, _, length = struct.unpack_from("<5I", self.blob, offset + i * step)
            if typ == 1 and va <= pc and pc + size <= va + length:
                return self.blob[off + pc - va : off + pc - va + size]
        raise ValueError((pc, size))


# Reduced from the linked 5caf54ee9 base; keep only the totals used in comparisons.
PIN = Path(__file__).with_name("data") / "simple-screen-base.json.gz"
PIN_SHA256 = "f09cfdf444a2dfbb920c56cffce67925fb4508f443b5d9d307ca009e16fe8b45"


def base_totals(folder):
    chains = read(folder / "stack/candidate/default/selected-production-chains.json")
    sleep = read(folder / "sleep-continuations.json")
    assert chains["elf_sha256"] == sleep["elf"] == BASE
    return dict(elf=BASE, routes={key: row["total"] for key, row in chains["routes"].items()},
                sleep={key: {kind: row["total"] for kind, row in variants.items()}
                       for key, variants in sleep["rows"].items()})


def derive_reference(folder):
    totals = base_totals(folder)
    rows = audit(folder, folder, "base")["routes"]
    totals["matched"] = {key: row["total"] for key, row in rows.items() if key.startswith(("paired/", "legacy/"))}
    return totals


def reference_bytes(totals):
    return json.dumps(totals, sort_keys=True, separators=(",", ":")).encode()


def reference_totals(folder=None):
    data = reference_bytes(derive_reference(folder)) if folder else gzip.decompress(PIN.read_bytes())
    if hashlib.sha256(data).hexdigest() != PIN_SHA256:
        raise ValueError("simple-screen base totals differ from the pinned audit")
    totals = json.loads(data)
    if totals["elf"] != BASE:
        raise ValueError("wrong base ELF for simple-screen totals")
    return totals


def audit(out, reference, mode, tool_prefix="riscv32-esp-elf-"):
    from json_routes import baseline_kind
    work = out / "stack/candidate/default"
    image = Image(work, tool_prefix)
    measured = read(work / "selected-production-chains.json")
    base = base_totals(reference) if mode == "base" else reference_totals(reference)
    assert measured["elf_sha256"] == image.digest and base["elf"] == BASE
    assert (image.digest == BASE) == (mode == "base")
    routes = measured["routes"]
    if mode != "base":
        # The pinned image predates the Files, Library and OPDS session routes. Require every
        # new chain and charge it as growth with the full 800-byte reserve.
        for name in read(PIN.with_name("totals.json"))["routes"]:
            if name.startswith(("files-", "library-create-", "library-popup-", "library-split-", "library-replay-",
                                "opds-list-", "opds-keyboard-", "opds-browser-")):
                base["routes"][name] = 0
                base["matched"]["paired/" + name] = 0
    assert routes.keys() == base["routes"].keys()
    result = {}
    sleep = read(out / "sleep-continuations.json")
    base_sleep = base["sleep"]
    assert sleep["elf"] == image.digest
    from budgets import sleep_reference, KEYBOARD, SLEEP
    sleep_reference(sleep, base_sleep)
    for family, variants in sleep["rows"].items():
        for kind, row in variants.items():
            reference_kind = baseline_kind(variants, base_sleep[family], kind)
            key = "sleep/" + family + "/" + kind
            result[key] = dict(
                task="loop",
                total=row["total"],
                margin=LIMITS["loop"] - row["total"],
                base=SLEEP.get(family + "/" + kind, base_sleep[family][reference_kind]),
                base_route="sleep/" + family + "/" + reference_kind,
                chain=row["chain"],
            )
    frame = image.frame
    suffix = defaultdict(list)
    physical = read(out / "sleep/RESULT.json")
    assert physical["elf_sha256"] == image.digest

    def names(r):
        return [x["name"] for x in r["frames"]]

    direct_checked = set()

    def live_frame(a, b):
        if (a, b) not in direct_checked and b in image.outgoing(a):
            direct_checked.add((a, b))
            sites = image.lines(a, r"\s(?:jalr?|jr|j)\s+.*<" + re.escape(b) + ">$")
            if all(re.search(r"\s(?:j|jr)\s", l) for l in sites):
                image.proof[a, b] = sites
                image.prove_restored(a, b)
        return 0 if (a, b) in image.restored else frame[a]

    def peak(chain, extra, full):
        active = 0
        high = 0
        for a, b in zip(chain, chain[1:]):
            high = max(high, active + frame[a])
            active += frame[a] if full and (a, b) not in (LIST_LOAN, SHELF) else live_frame(a, b)
        return max(high, active + frame[chain[-1]] + extra)

    def record(label, task, chain, original=None, extra=0):
        full = label.startswith("inherited/")
        total = peak(chain, extra, full)
        restored = [(a, b) for a, b in zip(chain, chain[1:]) if not full and (a, b) in image.restored]
        old = KEYBOARD.get(original, base["routes"][original]) if original else 0
        row = dict(
            task=task,
            total=total,
            margin=LIMITS[task] - total,
            base_route=original,
            base=old,
            chain=chain,
            terminal_extra=extra,
            restored=restored,
        )
        result[label] = row

    for label, row in routes.items():
        task = row["task"]
        if task not in LIMITS:
            continue
        ns = names(row)
        record("inherited/" + label, task, ns, label)
        for i, n in enumerate(ns):
            if "drawUiScene" not in n and n.startswith(
                (
                    "GfxRenderer::",
                    "freeink::ui::GfxRendererTarget::",
                    "xp_ffi::font_sd::",
                    "xp_sd_font_",
                    "xp_native_sd_",
                    "<xp_core::sdfont::",
                    "xp_ffi::font::",
                    "refreshSharedUiThemeTokens",
                    "malloc",
                )
            ):
                tail = ns[i:]
                creator = next((j for j, node in enumerate(tail) if node.startswith("FatFile::createLFN(")), None)
                if creator is not None and "xp_native_sd_file_open" in tail[:creator]:
                    # O_RDONLY skips the create-file arm after the directory scan.
                    reader = tail.index("FatFile::readDirCache()", creator)
                    image.edge(tail[creator - 1], tail[reader])
                    tail = tail[:creator] + tail[reader:]
                suffix[n].append(tail)

    def size(path):
        chain, extra = path
        return peak(chain, extra, False)

    # Follow new presentation code down to the qualified shared drawing, SD,
    # allocation and logging continuations. Keep only the largest shared suffix.
    extend = (
        "paintHeader(",
        "configureHeader(",
        "SimpleScreen",
        "BootSplashPresentation",
        "Prepared",
        "BaseTheme::",
        "LyraTheme::",
        "RoundedRaffTheme::",
        "GfxRenderer::",
        "freeink::ui::",
        "void freeink::ui::",
        "xp_font_screen_",
        "xp_ffi::font_runtime::screen::",
        "xp_ffi::font_sd::",
        "xp_native_simple_",
        "xp_sd_font_",
        "std::unique_ptr<",
        "(anonymous namespace)::Sequence<",
        "operator new",
        "operator delete",
        "<xp_core::font::runtime::",
        "<xp_ffi::font_runtime::Compat",
        "xp_ffi::font_registry::",
    )
    indirect = defaultdict(set)
    excluded = set()

    logger = "logPrintf(char const*, char const*, char const*, ...)"
    functions = {r["name"]: r for r in physical["functions"]}

    # Both named tasks register their log scratch before painting. These
    # integer-only GFX diagnostics are accepted by loglite::supports.
    @cache
    def log_bound(n):
        r = functions[n]
        if r["shared_capsule"] is not None:
            return r["shared_capsule"]
        if n in ("__assert_func", "__stack_chk_fail", "std::terminate()"):
            return 0
        children = r["callees"]
        if n == logger:
            children = [v for v in children if "::immediateLog(" not in v and "::legacyFormat(" not in v]
        return r["frame"] + max((log_bound(c) for c in children), default=0)

    log_cost = log_bound(logger)
    formats = {
        "GfxRenderer::drawPixel(int, int, bool) const": "!! Outside range (%d, %d) -> (%d, %d)",
        "GfxRenderer::getLineHeight(int) const": "Font %d not found",
        "GfxRenderer::getFontAscenderSize(int) const": "Font %d not found",
    }
    for prefix, fmt in (
        ("PreparedScreenText::next(", "Cannot allocate %zu label block bytes"),
        ("PreparedUiLabel::allocateLines(", "Cannot allocate %zu label bytes"),
        ("PreparedScreenText::keyboardTarget(", "Cannot allocate %zu keyboard text target bytes"),
    ):
        for name in frame:
            if name.startswith(prefix) and logger in image.outgoing(name):
                formats[name] = fmt
    for caller, fmt in formats.items():
        for addr in re.findall(r"# ([0-9a-f]{8}) <", image.blocks[caller]):
            try:
                if image.bytes_at(int(addr, 16), len(fmt) + 2) == fmt.encode() + b"\n\0":
                    break
            except ValueError:
                pass
        else:
            raise AssertionError((caller, fmt))

    replay_skips = set()
    widget_targets = {}
    target_bindings = {}

    @cache
    def best(n, clipped=False, fixed=False, ascii_only=False, sealed=False, phase="buffered", keyboard=False):
        paths = [([n], 0)]
        pixel = "GfxRenderer::drawPixel(int, int, bool) const"
        logger = "logPrintf(char const*, char const*, char const*, ...)"
        fixed |= n.startswith(("PreparedHeader::paint(", "BaseTheme::drawHeader("))
        ascii_only |= n.startswith(("void freeink::ui::batteryIndicator", "header_paint::paintBattery("))

        def possible(a, b):
            targets = widget_targets.get(a)
            if targets and b in targets["all"] and b not in targets[target_bindings["phases"][phase]]:
                return False
            if phase == "preparation" and a == "PreparedScreenText::next()" and b.startswith("PreparedUiLabel::draw("):
                return False
            if phase == "replay":
                if (a, b) in replay_skips:
                    return False
                # next() draws the retained label and returns null on replay.
                if a.startswith("PreparedScreenText::paint(") and b.startswith("PreparedUiLabel::prepare("):
                    return False
                if a == "PreparedScreenText::next()" and b.startswith(("operator new", "logPrintf(")):
                    return False
            if sealed:
                if b.startswith("xp_ffi::font_sd::open") or b == "xp_native_sd_file_open":
                    return False
                if a.startswith("GfxRenderer::drawUiText(") and b.startswith("freeink::ui::GfxRendererTarget::text("):
                    return False

            if clipped and (a, b) == (pixel, logger):
                return False
            if (fixed or keyboard) and b.startswith("GfxRenderer::wrappedText"):
                return False  # Single-line header fields and SDK keyboard key labels.
            if (
                fixed
                and b == logger
                and a.startswith(
                    ("GfxRenderer::getLineHeight(", "GfxRenderer::getTextHeight(", "GfxRenderer::getFontAscenderSize(")
                )
            ):
                return False
            if ascii_only and (b.startswith("xp_ffi::font_sd::") or b in ("xp_sd_font_prewarm", "xp_font_glyph_miss")):
                # ASCII percentage is resolved by the built-in bitmap family.
                # Leave built-in glyph decode and diagnostics in the envelope.
                return not (b.startswith("xp_ffi::font_sd::") or b == "xp_sd_font_prewarm")
            return True

        paths.extend((s, 0) for s in suffix.get(n, []) if all(possible(a, b) for a, b in zip(s, s[1:])))
        if n in physical["roots"]:
            entry = physical["roots"][n]["returning"]["bytes"]
            paths.append(([n], entry - frame[n]))
        if (
            n.startswith(extend)
            or indirect[n]
            or n.endswith(
                ("::footerLabels() const", "::rowAt(int) const", "::headerTitle() const", "::headerTrailing() const")
            )
        ):
            for c in sorted(image.outgoing(n) | indirect[n]):
                # Shared font and renderer operations already have qualified
                # continuations. Independently follow observation below.
                assert c not in visiting, ("recursive presentation suffix", n, c)
                if (n, c) in excluded or not possible(n, c):
                    continue
                if c == logger and n in formats:
                    paths.append(([n, c], log_cost - frame[c]))
                    continue
                visiting.add(c)
                child, extra = best(c, clipped, fixed, ascii_only, sealed, phase, keyboard)
                visiting.remove(c)
                paths.append(([n, *child], extra))
        return max(paths, key=size)

    visiting = set()

    def continuation(label, task, prefix, root, original=None, sealed=False, phase="buffered"):
        chain, extra = best(root, label.startswith(("crash/", "legacy/crash")), sealed=sealed or phase != "buffered",
                            phase=phase, keyboard=root.startswith("void freeink::ui::keyboard<0u>"))
        record(label, task, [*prefix, *chain], original, extra)
        if root.startswith(("PreparedHeader::paint(", "void freeink::ui::keyboard<0u>")):
            result[label]["phase"] = phase
            result[label]["widget_target"] = target_bindings["phases"][phase]

    def linked(*chain):
        for a, b in zip(chain, chain[1:]):
            image.edge(a, b)
        return list(chain)

    legacy = image.one("BaseTheme::drawHeader(")
    sdk = header_painter(image) or legacy
    bind_header(image, sdk, linked, indirect, excluded)
    if (
        sdk != legacy
        and not any(n.startswith("paintHeader(") for n in image.outgoing(legacy))
        and sdk not in image.outgoing(legacy)
    ):
        bind_header(image, legacy, linked, indirect, excluded)
    # The dictionary title (DefinitionBand.cpp) still calls the SDK header. No
    # route of this report does, so measure what lies below it separately.
    title = next((n for n in frame if n.startswith(SDK_HEADER)), None) if sdk.startswith(HEADER_PAINTER) else None
    if title:
        bind_header(image, title, linked, indirect, excluded)
    if mode != "base":
        # Both scene owners install Rust callbacks. Prepared labels no longer call drawUiText.
        app_paint = "xp_ffi::app::text_paint::paint"
        scene = "xp_ffi::app::scene::"
        linked(scene + "text", app_paint, "xp_native_render_target")
        prepared = "xp_ffi::app::text_paint::prepared::paint"
        linked(app_paint, prepared)
        linked("<xp_ffi::app::hints::Canvas>::label", prepared)
        for callback in ("clear", "text"):
            image.initializer(scene + "paint", scene + callback)
        obs_parents = [n for n in ("xp_sd_font_prewarm", "xp_ffi::font_sd::resident") if OBSERVE in image.outgoing(n)]
        assert len(obs_parents) == 2
        for n in obs_parents:
            image.edge(n, OBSERVE)
            for label, row in routes.items():
                ns = names(row)
                if n in ns and row["task"] in LIMITS:
                    continuation("observe/" + label + "/" + n, row["task"], ns[: ns.index(n) + 1], OBSERVE, label)

        draw = "xp_ffi::textm::draw_pixels"
        run = next(n for n in frame if n.startswith("GfxRenderer::drawGlyphRun(") and n.endswith(" const"))
        positioned = next((n for n in image.outgoing(run) if n.startswith("GfxRenderer::drawPositionedGlyphRun(")), run)
        if positioned != run:
            image.edge(run, positioned)
            for label, row in routes.items():
                ns = names(row)
                if run in ns and "xp_native_draw_pixels" in ns:
                    assert ns[ns.index(run) + 1] == positioned, ("missing positioned glyph frame", label)
        prepare = image.one(positioned + "::{lambda(void*, unsigned char const*,")
        ensure = "GfxRenderer::ensureSdGlyphsResident(int, char const*, EpdFontFamily::Style, bool) const"
        for parent, path, callback, ending in (
            (positioned, [positioned, "xp_native_draw_pixels", draw], prepare, [prepare, ensure, "xp_sd_font_prewarm", OBSERVE]),
            (
                "<xp_ffi::text_run::Run>::paint_styled",
                ["<xp_ffi::text_run::Run>::paint_styled", draw],
                "xp_ffi::text_run::prepare",
                ["xp_ffi::text_run::prepare", "xp_ffi::font_sd::resident", OBSERVE],
            ),
        ):
            linked(*path)
            linked(*ending)
            # textm.rs:477 passes the shaped visual run to prepare.
            shaping, = [n for n in image.outgoing(draw)
                        if "::with_shaping::" in n or
                        (n.startswith("<xp_ffi::textm::native_draw<true, ") and
                         " as core::ops::function::FnOnce<" in n)]
            path.append(image.edge(draw, shaping))
            # The compiler can keep both with_shaping and its FnOnce body.
            # In that case the latter holds the indirect call to prepare.
            bodies = [n for n in image.outgoing(shaping)
                      if n.startswith("<xp_ffi::textm::native_draw<true, " + draw + "::{closure#0}>")
                      and " as core::ops::function::FnOnce<" in n]
            if bodies:
                body, = bodies
                path.append(image.edge(shaping, body))
            image.indirect(path[-1], callback, "a3", image.initializer(parent, callback))
            observation, extra = best(OBSERVE)
            observed = path + ending[:-1] + observation
            assert extra == 0
            suffix[parent].append(observed)
            for label, row in routes.items():
                ns = names(row)
                if parent in ns and row["task"] in LIMITS:
                    record("native-text-observe/" + label, row["task"], ns[: ns.index(parent)] + observed, label)
        best.cache_clear()
    if mode != "base":
        assert "registerLogRenderTask()" in image.outgoing("ActivityManager::renderTaskLoop()")
    if NATIVE in frame:
        shared_callback = image.one("SettingsUiActivity::rustResources()::{lambda(void*, XpGlyphTarget")
        image.raster_resource(shared_callback, image.initializer("SettingsUiActivity::rustResources()", shared_callback))
    if mode == "release":
        for n in (
            SIMPLE,
            RESOURCE,
            "xp_native_simple_screen",
            "xp_native_simple_release",
            "xp_native_simple_next_band",
            "BootActivity::paintSplash()",
            P + "paintBuffered()",
        ):
            assert n not in frame, ("release capture reachable", n)
        # The reader's list loan leaves this frame before native delivery. Inherited
        # routes may only rely on it while every jump restores the stack pointer.
        image.edge(*LIST_LOAN)
        image.prove_restored(*LIST_LOAN)
        assert LIST_LOAN in image.restored, "charge the retained preparation frame"
        # Files and Library leave the reader's preparation before it opens a frame.
        image.edge(*SHELF)
        image.prove_restored(*SHELF)
        assert SHELF in image.restored, "charge the reader's preparation frame"
        if NATIVE in frame:
            band_render = image.one("RustActivityAdapter::renderBandList(")
            image.edge(NATIVE, band_render)
            if ADAPTER in image.outgoing(NATIVE) and frame[NATIVE]:
                # On the combined X3 image the controller check returns its frame before either renderer.
                band_render = image.one("RustActivityAdapter::renderBandList(")
                for target in (ADAPTER, band_render):
                    image.edge(NATIVE, target)
                    image.prove_restored(NATIVE, target)
                    assert (NATIVE, target) in image.restored
        else:
            image.edge("<xp_ffi::app::settings::painted::Frame>::prepare", "xp_native_simple_band_prepare")
    elif mode == "compare":
        target_bindings = bind_prepared(image, indirect, widget_targets, replay_skips)
        best.cache_clear()
        capture(out, image, routes, names, record, continuation, linked, indirect, excluded)
    row_guard = {}
    theme_guard = {}
    section_build = settings_rows.SCENE
    if any(n.startswith("SettingsRowsLock::") for n in frame):
        assert section_build in frame, ("missing guarded Settings scene", section_build)
    if section_build in frame:
        build = "SettingsUiActivity::buildRustScene(XpUiScene&)"
        section = "SettingsActivity::render(RenderLock&&)"
        caller = band_render if mode == "release" else NATIVE
        assert image.virtual(caller, 80, "SettingsActivity") == section_build
        image.edge(section, NATIVE)
        image.edge(section_build, build)
        render_prefixes = set()
        for label, route in routes.items():
            chain = names(route)
            if label.startswith("native-settingsui-") and build in chain:
                prefix = chain[:chain.index(NATIVE)]
                image.indirect(prefix[-1], section, r"\w+", [image.slot("SettingsActivity", 28)[1]])
                prefix += [section, NATIVE]
                if mode == "release":
                    prefix.append(image.edge(NATIVE, band_render))
                render_prefixes.add(tuple(prefix + [section_build]))
                record("settings-section/" + label, "render", prefix + [section_build] + chain[chain.index(build):], label)
        render_prefix, = render_prefixes
        row_guard = settings_rows.qualify(image, physical, routes, linked, list(render_prefix), record, peak)
        settings_rows.check_coverage(result)
        theme_guard = settings_theme.qualify(
            image, physical, result["settings-rows/render/acquire"]["chain"], row_guard["input_prefixes"], log_cost, LIMITS
        )
    elif "xp_ffi::app::settings::section::create" in frame:
        render, inputs = settings_section.qualify(image, work, routes, names, linked, record)
        theme_guard = settings_theme.qualify(image, physical, render, inputs, log_cost, LIMITS)
    historical_headers(image, routes, names, linked, continuation, record, mode)
    if mode == "base":
        for label, row in routes.items():
            if row["task"] not in LIMITS:
                continue
            ns = names(row)
            if RASTER in ns and ns.index(RASTER) + 1 < len(ns):
                cb = ns[ns.index(RASTER) + 1]
                for owner in ns[: ns.index(RASTER)]:
                    if "::NativeHost as " in owner and "::paint::paint" in cb and "<" + cb + ">" in image.blocks[owner]:
                        image.raster_resource(cb, image.initializer(owner, cb))
            record("paired/" + label, row["task"], ns, label)
    if mode != "base":
        for key, row in result.items():
            counterpart = None
            if key.startswith("legacy/"):
                counterpart = key
            elif "PreparedHeader::paint(" in key:
                if key.startswith(("settings/", "crash/")):
                    counterpart = "legacy/" + key.split("/")[0]
            elif row.get("base_route") in routes and not key.startswith("inherited/"):
                counterpart = "paired/" + row["base_route"]
            if counterpart:
                row["base_route"] = counterpart
                row["base"] = base["matched"][counterpart]
    # Ruling 206. BootUiActivity.cpp resident header recording now holds
    # the scene planner across the SDK title callback.
    if mode == "release":
        result["resident/crash/header"]["base"] = 5984
    failures = [
        k for k, r in result.items()
        if r["total"] > r["base"] and r["margin"] < (0 if k.removeprefix("inherited/") in KEYBOARD else 800)
    ]
    inherited_excess = [k for k, r in result.items() if r["margin"] < 0 and r["total"] <= r["base"]]
    sdk_header = dict(zip(("chain", "terminal_extra"), best(title))) if title else None
    return dict(
        title_coverage=fallback_title_evidence(image),
        sdk_header=sdk_header,
        elf=image.digest,
        reference=BASE,
        mode=mode,
        task_logger_bytes=log_cost,
        widget_bindings=target_bindings,
        settings_row_guard=row_guard,
        settings_theme_guard=theme_guard,
        maxima={task: max((r["total"], k) for k, r in result.items() if r["task"] == task) for task in LIMITS},
        minimum_growing_margin=min(r["margin"] for r in result.values() if r["total"] > r["base"]),
        inherited_excess=inherited_excess,
        growing=sum(r["total"] > r["base"] for r in result.values()),
        failures=failures,
        restored=[dict(caller=a, callee=b, sites=e) for (a, b), e in sorted(image.restored.items())],
        frame_bytes={n: frame[n] for n in sorted({v for row in result.values() for v in row["chain"] if v in frame})},
        edges=[
            dict(caller=a, callee=b, caller_frame=frame[a], callee_frame=frame[b], evidence=e)
            for (a, b), e in sorted(image.proof.items())
        ],
        routes=result,
    )


def fallback_title_evidence(im):
    """Read strings and the primary face's logical intervals from loadable ELF data."""
    keys = (Path(__file__).resolve().parents[2] / "lib/I18n/I18nKeys.h").read_text()
    ids = re.findall(r"^\s*(STR_\w+)(?:\s*=\s*0)?\s*,", keys, re.M)
    getter = im.blocks["xp_core::i18n::get"]
    tables = [int(v, 16) for v in re.findall(r"addi\s+a[345],a[345],-?\d+ # ([0-9a-f]{8}) <", getter)[:3]]
    assert len(tables) == 3
    # EpdFontData.h:162-167,204-205. The interval array can be folded.
    table, count = struct.unpack_from("<II", im.bytes_at(*im.objects["ubuntu_12_bold"]), 8)
    assert table and count
    intervals = tuple(struct.iter_unpack("<III", im.bytes_at(table, count * 12)))
    proof = {}
    for lang in ("AR", "FA"):
        offset_table, _ = im.objects["xp_core::i18n::OFFSETS_" + lang]
        languages = [r[0] for r in struct.iter_unpack("<I", im.bytes_at(tables[2], 34 * 4))]
        index = languages.index(offset_table)
        (address,) = struct.unpack("<I", im.bytes_at(tables[0] + 4 * index, 4))
        for key in ("STR_CRASH_TITLE", "STR_REMAP_FRONT_BUTTONS"):
            (offset,) = struct.unpack("<H", im.bytes_at(offset_table + 2 * ids.index(key), 2))
            assert offset < 0x8000
            value = im.bytes_at(address + offset, 128).split(b"\0", 1)[0].decode()
            missing = sorted({ord(c) for c in value if not any(a <= ord(c) <= b for a, b, _ in intervals)})
            assert missing and any(0x600 <= cp <= 0x6FF for cp in missing), (key, value, missing)
            proof[lang + "/" + key] = dict(text=value, missing=missing, address=hex(address + offset))
    return proof


def boot_view_into(image):
    signature = "BootUiActivity::paintBootViewInto(XpUiBootView, XpUiRefresh, BootUiActivity::ViewData const&, unsigned short, XpUiBuffer const&"
    (implementation,) = (n for n in (signature + ")", signature + ", bool)") if n in image.frame)
    return implementation


def resident_headers(im, routes, names, linked, continuation, record):
    # Both views record a ListBandPresentation header. Only their paths
    # into prepare and their selected freeze callback differ.
    settings = names(routes["native-settingsui-header"])
    plan = settings.index("xp_ui_plan_scene")
    callback = settings[plan+1]
    header = next(n for n in settings[plan+2:] if n.startswith("ListBandPresentation::screenHeader("))
    assert header.startswith("ListBandPresentation::screenHeader(")
    prepare = next(n for n in settings if n.startswith("ListBandPresentation::prepare("))
    assert prepare.startswith("ListBandPresentation::prepare(")
    crash = "CrashActivity::render(RenderLock&&)"
    if crash in im.frame:
        band = next(n for n in settings if n.startswith("RustActivityAdapter::tryBandList("))
        source = settings.index(NATIVE)
        view = "BootUiActivity::paintBootView(XpUiBootView, XpUiRefresh, BootUiActivity::ViewData const&, unsigned short)"
        into = boot_view_into(im)
        assert im.slot("CrashActivity", 28)[0] == crash
        im.indirect(settings[source-1], crash, r"\w+", [im.slot("CrashActivity", 28)[1]])
        freeze, = [n for n in im.frame if n.startswith(into + "::{lambda") and
                   any(t.startswith("ListBandPresentation::screenHeader(") for t in im.outgoing(n))]
        start = settings[:source] + linked(crash, *([view] if view in im.outgoing(crash) else []),
                                           im.one("BootUiActivity::paintCrashView("), into, band, prepare)
    else:
        into = im.one("(anonymous namespace)::prepareStartupBands(")
        freeze = "(anonymous namespace)::StartupLabels::freeze(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"
        start = settings[:settings.index("xp_app_render")] + linked(
            "xp_app_render", "<xp_ffi::app::startup::Startup>::render", "xp_ffi::app::startup::present",
            "xp_native_simple_band_prepare", into, prepare)
    im.indirect(callback, freeze, r"\w+", im.initializer(into, freeze))
    im.edge(freeze, header)
    crash_path = start + settings[settings.index(prepare)+1:plan+2] + [freeze, header]
    stamp = im.one("ListBandPresentation::stamp(")
    paint = im.one(header + "::{lambda(void*, XpGlyphTarget")
    prepared = [im.one(n) for n in ("PreparedHeader::paint(", "paintRecorded(")
                if any(f.startswith(n) for f in im.frame)]
    sdk = header_painter(im)
    im.indirect(stamp, paint, r"\w+", im.initializer(header, paint))
    im.edge(header, stamp)
    widget = linked(paint, *prepared, sdk)
    text = im.one("(anonymous namespace)::HomeHeaderTarget::text(")
    target, slot = im.slot("(anonymous namespace)::HomeHeaderTarget", 44)
    assert target == text
    if sdk.startswith(HEADER_PAINTER):
        # The title goes straight to the target. Name the call that loads this slot.
        lines = im.blocks[sdk].splitlines()
        calls = [table_call(lines, i, m[1]) for i, l in enumerate(lines)
                 if (m := re.search(r"\s(?:jalr|jr)\s+(\w+)$", l))]
        im.proof[sdk, text] = [slot, *[e for at, evidence in calls if at == 44 for e in evidence]]
        assert len(im.proof[sdk, text]) > 1, "missing title call"
    else:
        im.indirect(sdk, text, r"\w+", [slot])
    # The title uses the file metric scope, as on keyboard labels.
    font = names(routes["rust-keyboard-sdk-key-truncate-sd-open"])
    width = im.one("GfxRenderer::getTextWidth(")
    truncate, = (n for n in im.outgoing(text) if n.startswith("GfxRenderer::truncatedText"))
    engine = "<xp_core::textm::native::Engine>::width"
    linked(text, truncate, width, "xp_native_width", engine)
    first_width = [width, "xp_native_width"] + font[font.index(engine):]
    for screen, path in (("crash", crash_path), ("settings", settings[:settings.index(header)+1])):
        root = path + [stamp] + widget
        continuation("resident/" + screen + "/header", "render", root[:-1], sdk)
        record("resident/" + screen + "/title-SD", "render", root + [text, truncate] + first_width)


def historical_headers(im, routes, names, linked, continuation, record, mode):
    legacy = im.one("BaseTheme::drawHeader(")
    selected = names(routes["native-settingsui-header"])
    if "xp_ui_plan_scene" in selected and ADAPTER not in selected:
        return resident_headers(im, routes, names, linked, continuation, record)
    i = selected.index(ADAPTER)
    render_prefix = selected[:i]
    crash = "CrashActivity::render(RenderLock&&)"
    view = "BootUiActivity::paintBootView(XpUiBootView, XpUiRefresh, BootUiActivity::ViewData const&, unsigned short)"
    into = boot_view_into(im)
    cap = im.one("bool BootUiActivity::paintBootViewWithCapacity<(unsigned short)19>")
    callback = im.one("BootUiActivity::rustResources()::{lambda(void*, XpGlyphTarget")
    assert im.slot("CrashActivity", 28)[0] == crash
    im.indirect(render_prefix[-1], crash, r"\w+", [im.slot("CrashActivity", 28)[1]])
    fact = im.initializer("BootUiActivity::rustResources()", callback)
    im.raster_resource(callback, fact)
    im.prove_restored(RASTER, callback)
    header, slot = im.slot("BaseTheme", 24)
    assert header == legacy
    im.indirect(callback, legacy, r"\w+", [slot])
    route = (
        render_prefix + linked(crash, view, cap, into, PAINT, DRAW, "xp_ui_render", RENDER, WALK, RASTER) + [callback]
    )
    continuation("legacy/crash", "render", route, legacy)
    # A direct first measurement of a title with a missing logical glyph:
    # no truncation, writeback, or FAT long-name creation. Follow the clean
    # read-only directory path all the way to the linked SPI transfer.
    inherited = names(routes["rust-keyboard-sdk-key-truncate-sd-open"])
    text = next(n for n in inherited if n.startswith("freeink::ui::GfxRendererTarget::text("))
    width = im.one("GfxRenderer::getTextWidth(")
    sdk = header_painter(im) or legacy
    member = next((n for n in im.outgoing(legacy) if n.startswith("paintHeader(")), None)
    prefix = linked(legacy, member, sdk) if member else linked(legacy, sdk) if sdk in im.outgoing(legacy) else [legacy]
    sdk = prefix[-1]
    im.edge(text, width)
    assert (sdk, text) in im.proof
    reader = inherited[
        inherited.index(width) : inherited.index(next(n for n in inherited if n.startswith("FatFile::createLFN(")))
    ]
    cache = inherited[inherited.index("FatFile::readDirCache()") : inherited.index("FsCache::sync()")]
    im.edge(reader[-1], cache[0])
    physical = linked(
        cache[-1],
        im.one("SdSpiCard::readSector("),
        im.one("SdSpiCard::readSectors("),
        "SdSpiCard::readData(unsigned char*)",
        "SdSpiCard::readData(unsigned char*, unsigned int)",
        "SPIClass::transfer(void*, unsigned long)",
        inherited[-2],
        inherited[-1],
    )
    first_measure = prefix + [text] + reader + cache[:-1] + physical
    record("legacy/crash-first-width-clean-SD", "render", route + first_measure)
    chain = selected[: selected.index(legacy)]
    if mode == "compare":
        chain[i] = NATIVE
        im.edge(NATIVE, PAINT)
    settings_resource = im.one("SettingsUiActivity::rustResources()::{lambda(void*, XpGlyphTarget")
    for screen, root, painter in (("crash", route, callback), ("settings", chain, settings_resource)):
        for table in ("BaseTheme", "LyraTheme", "Lyra3CoversTheme", "RoundedRaffTheme"):
            target = im.virtual(painter, 24, table)
            if target != legacy:
                im.edge(target, legacy)
                continuation("legacy/" + screen + "-rounded", "render", root + [target], legacy)
                record("legacy/" + screen + "-rounded-first-width-clean-SD", "render", root + [target] + first_measure)
    continuation("legacy/settings", "render", chain, legacy)
    record("legacy/settings-first-width-clean-SD", "render", chain + first_measure)


def header_painter(im):
    """HeaderPaint.h paints the header without the SDK frame. Older images call the SDK."""
    for prefix in (HEADER_PAINTER + "paint(", "void freeink::ui::header<1u>"):
        found = [n for n in im.frame if n.startswith(prefix)]
        if found:
            painter, = found
            return painter
    return None


def header_widgets(im, painter):
    """The painter and each of its helpers that calls the DrawTarget table."""
    found, todo = [], [painter]
    while todo:
        n = todo.pop()
        if n not in found:
            found.append(n)
            todo.extend(c for c in im.outgoing(n) if c.startswith((HEADER_PAINTER, "void freeink::ui::")) or
                        painter.startswith(HEADER_PAINTER) and c.startswith("freeink::ui::drawText("))
    return found


TARGET_SLOTS = range(8, 52, 4)  # DrawTarget calls after the two destructors.


def table_call(lines, site, reg):
    """Follow a call register back to the load from a vtable: moves, spills, then 0(object)."""
    evidence, i = [], site
    while True:
        i = next((j for j in reversed(range(i))
                  if re.search(r"\s(?!s[bhw]\b|b\w+\b)\w+\s+" + reg + r"(?:,|$)", lines[j])), None)
        assert i is not None, ("unresolved table call", lines[site])
        evidence.insert(0, lines[i].strip())
        move = re.search(r"\smv\s+\w+,(\w+)$", lines[i])
        load = re.search(r"\slw\s+\w+,(-?\d+)\((\w+)\)$", lines[i])
        if move:
            reg = move[1]
        elif load and load[2] == "sp":
            spill = r"\ssw\s+(\w+)," + load[1] + r"\(sp\)$"
            i = next((j for j in reversed(range(i)) if re.search(spill, lines[j])), None)
            assert i is not None, ("unresolved table spill", lines[site])
            evidence.insert(0, lines[i].strip())
            reg = re.search(spill, lines[i])[1]
        else:
            assert load and int(load[1]) in TARGET_SLOTS, ("unresolved table call", lines[site], lines[i])
            table = next((l for l in reversed(lines[:i]) if re.search(r"\slw\s+" + load[2] + ",", l)), "")
            assert re.search(r",0\(\w+\)$", table), ("no table below the call", lines[site], table)
            return int(load[1]), [table.strip(), *evidence, lines[site].strip()]


def bind_header(im, sdk, linked, indirect, excluded):
    # The prepared header uses the GfxRendererTarget vtable for its frame.
    own = sdk.startswith(HEADER_PAINTER)
    sdk_widgets = header_widgets(im, sdk) if own else [
        sdk, *[n for n in im.outgoing(sdk) if n.startswith("void freeink::ui::")]]
    for widget in sdk_widgets:
        lines = im.blocks[widget].splitlines()
        for i, line in enumerate(lines):
            jump = re.search(r"\s(?:jalr|jr)\s+(\w+)$", line)
            if not jump:
                continue
            reg = jump[1]
            if own:
                slot, evidence = table_call(lines, i, reg)
                target, entry = im.slot(SDK_TARGET, slot)
                im.proof[widget, target] = [*im.proof.get((widget, target), []), *evidence, entry]
                indirect[widget].add(target)
                continue
            load = next(
                (
                    re.search(r"lw\s+" + reg + r",(\d+)\(\w+\)", x)
                    for x in reversed(lines[:i])
                    if re.search(r"lw\s+" + reg + ",", x)
                ),
                None,
            )
            assert load, (widget, line)
            slot = int(load[1])
            target, entry = im.slot("freeink::ui::GfxRendererTarget", slot)
            im.proof[widget, target] = [line, load[0], entry]
            indirect[widget].add(target)
    # configureHeader only sets a leading action on touch devices. It
    # initializes no trailing action. InputManager is a constant on this X3.
    touch = "InputManager::hasTouch() const"
    if touch in im.blocks:
        linked("HalGPIO::hasTouch() const", touch)
    else:
        touch = "HalGPIO::hasTouch() const"
        assert len(im.blocks[touch].strip().splitlines()) == 3
    assert re.findall(r"\t(li|ret)\b", im.blocks[touch]) == ["li", "ret"]
    im.lines(touch, r"li\s+a0,0$")
    if own:
        # The own painter has no button. bind_header charges all of its helpers.
        assert not any("::button<" in n for w in sdk_widgets for n in im.outgoing(w)), sdk
    else:
        excluded.add((sdk, im.one("void freeink::ui::button<1u>")))
    for prefix in ("measureText", "text", "inkBounds"):
        assert any("GfxRendererTarget::" + prefix + "(" in n for w in (sdk_widgets if own else [sdk])
                   for n in indirect[w]), ("missing header call", prefix)


ARCHIVED_UNCACHED_ELF = "fb6b90be7035195b4898b867138cde432a1143290c3a2d41f2bee1110f8c7647"
SDK_TARGET = "freeink::ui::GfxRendererTarget"
PREPARED_TARGET = "PreparedGfxTarget"


def prepared_header(im):
    """The function that selects the target. Older images select it in PreparedHeader::paint."""
    return next((n for n in im.frame if n.startswith("paintPrepared(")), None) or im.one("PreparedHeader::paint(")


def metric_phase(im, lookup):
    # Both pass transitions store their enum in the same member. widgetMetric
    # writes the bool& in a2 from that member before choosing append or take.
    stores = {}
    for func, value in (("beginPreparation", 1), ("beginBand", 3)):
        block = im.blocks[f"PreparedScreenText::{func}()"]
        store = re.search(rf"li\s+(\w+),{value}\n[^\n]*?sw\s+\1,(\d+)\(a0\)", block)
        assert store, (func, value)
        stores[func] = store
    offset = stores["beginPreparation"][2]
    assert offset == stores["beginBand"][2]
    code = im.blocks[lookup]
    check = re.search(rf"lw\s+(\w+),{offset}\(\w+\)\n[^\n]*?li\s+(\w+),1\n"
                      r"(?:[^\n]*?mv\s+[^\n]+\n)?[^\n]*?bne\s+\1,\2,([0-9a-f]+) <[^\n]+\n"
                      r"[^\n]*?sb\s+\1,0\(a2\)", code)
    assert check and re.search(rf"^{check[3]}:[^\n]*?sb\s+zero,0\(a2\)", code, re.M), lookup
    return {**{n: m[0] for n, m in stores.items()}, "lookup": check[0], "false_site": check[3]}


def metric_guard(im, caller, cache_lookup, native):
    """Show that measure=false bypasses every native metric site after the cache lookup."""
    im.edge(caller, native)
    im.edge(caller, cache_lookup)
    rows = [m.groups() for m in re.finditer(
        r"^\s*([0-9a-f]+):\s+[0-9a-f]+\s+(\w+)[ \t]*([^\n]*)$", im.blocks[caller], re.M
    )]
    (lookup,) = [i for i, (_, _, args) in enumerate(rows) if args.endswith("<" + cache_lookup + ">")]
    native_sites = {pc for pc, _, args in rows if args.endswith("<" + native + ">")}
    assert native_sites and all(i > lookup for i, (pc, _, _) in enumerate(rows) if pc in native_sites), caller
    # widgetMetric(renderer, kind, bool&) receives the flag address in a2.
    _, op, args = next(r for r in reversed(rows[:lookup]) if r[2].startswith("a2,"))
    flag = re.fullmatch(r"a2,sp,(\d+)", args)
    assert op == "addi" and flag, (caller, args)
    loads = [i for i in range(lookup + 1, len(rows)) if rows[i][1] == "lbu" and
             rows[i][2].endswith("," + flag[1] + "(sp)")]
    (load,) = loads
    # The phase flag must still be the byte written by widgetMetric.
    for _, op, args in rows[lookup + 1:load]:
        assert op not in ("jal", "jalr") and not (op in ("sb", "sh", "sw") and
               args.endswith("," + flag[1] + "(sp)")), (caller, "unguarded metric flag", op, args)
    reg = rows[load][2].split(",")[0]
    guard = load + 1
    while rows[guard][1] == "mv" and not rows[guard][2].startswith(reg + ","):
        guard += 1
    pc, branch, operands = rows[guard]
    assert branch in ("beqz", "bnez") and operands.startswith(reg + ","), (caller, rows[guard])
    at = {address: i for i, (address, _, _) in enumerate(rows)}

    def reached(measure):
        todo = [lookup + 1]
        seen = set()
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            address, op, args = rows[i]
            if address in native_sites or op == "ret":
                continue
            if op.startswith("b") or op == "j":
                dest = re.search(r"(?:^|,)([0-9a-f]+) <", args)
                assert dest and dest[1] in at and not load < at[dest[1]] <= guard, (caller, rows[i])
                take = (branch == "bnez") == measure
                if address != pc or take:
                    todo.append(at[dest[1]])
                if op == "j" or (address == pc and take):
                    continue
            assert op != "jr" and i + 1 < len(rows), (caller, rows[i])
            todo.append(i + 1)
        return {rows[i][0] for i in seen} & native_sites

    assert reached(True) == native_sites and not reached(False), (caller, native, "unguarded metric call")
    return dict(lookup=rows[lookup], read=rows[load], branch=rows[guard], native_calls=sorted(native_sites))


def bind_prepared(im, indirect, widget_targets, replay_skips):
    # Both vtables use DrawTarget's ABI. Resolve the prepared-only continuation
    # separately from the original buffered call, which may still open an SD font.
    header = prepared_header(im)
    key = im.one("KeyboardEntryActivity::paintKey(")
    selector = im.one("PreparedScreenText::keyboardTarget(")
    header_selector = im.one("PreparedScreenText::preparingOrReplaying(")
    owners = prove_widget_selectors(im, header, key, header_selector, selector, SDK_TARGET, PREPARED_TARGET)
    bindings = {"owners": owners, "phases": {phase: row["table"] for phase, row in owners[header].items()}}
    assert all(row == owners[key][phase]["table"] for phase, row in bindings["phases"].items())
    for owner, select, widget in ((header, header_selector, header_painter(im)),
                                  (key, selector, "void freeink::ui::keyboard<0u>")):
        im.edge(owner, select)
        im.edge(owner, im.one(widget))
    metrics = {}
    cache_lookup = next((n for n in im.frame if n.startswith("PreparedScreenText::widgetMetric(")), None)
    if cache_lookup is None and im.digest != ARCHIVED_UNCACHED_ELF:
        raise ValueError("prepared metric cache lookup missing from comparison ELF")
    if cache_lookup:
        label_draw = im.one("PreparedUiLabel::draw(")
        (positioned,) = (n for n in im.outgoing(label_draw) if n.startswith("GfxRenderer::drawPositionedGlyphRun("))
        bindings["replay_glyphs"] = im.edge(label_draw, positioned)
        assert not any(n.startswith(("GfxRenderer::drawGlyphRun(", "GfxRenderer::glyphBaseline(",
                                     "GfxRenderer::resolveTextFontId(")) for n in im.outgoing(label_draw)), label_draw
        bindings["metric_phase"] = metric_phase(im, cache_lookup)
    for slot, method in ((16, "measureText"), (20, "lineHeight"), (24, "inkBounds")):
        caller, prepared_fact = im.slot(PREPARED_TARGET, slot)
        native, native_fact = im.slot(SDK_TARGET, slot)
        assert caller.startswith(f"{PREPARED_TARGET}::{method}(") and native.startswith(f"{SDK_TARGET}::{method}(")
        if cache_lookup:
            guard = metric_guard(im, caller, cache_lookup, native)
            replay_skips.add((caller, native))
        else:
            im.edge(caller, native)
            guard = None  # Archived pre-fix image forwarded all three queries even on replay.
        metrics[method] = dict(prepared_slot=prepared_fact, buffered_slot=native_fact, cache_guard=guard)
    bindings["metrics"] = metrics
    widgets = set()
    text = im.one("PreparedGfxTarget::text(")
    for name in im.blocks:
        if name.startswith((HEADER_PAINTER, "void freeink::ui::header<1u>", "void freeink::ui::keyboard<0u>",
                            "freeink::ui::keyboard<0u>", "void freeink::ui::batteryIndicator<1u>",
                            "freeink::ui::batteryIndicator<1u>", "void freeink::ui::button<0u>",
                            "freeink::ui::drawText(")):
            widgets.add(name)
    for name in sorted(widgets):
        lines = im.blocks[name].splitlines()
        for i, line in enumerate(lines):
            jump = re.search(r"\s(?:jalr|jr)\s+(\w+)$", line)
            if not jump:
                continue
            reg = jump[1]
            def load_before(reg, limit):
                return next((m for row in reversed(lines[:limit])
                             if (m := re.search(r"lw\s+" + reg + r",(-?\d+)\((\w+)\)", row))), None)
            load = load_before(reg, i)
            assert load, (name, line)
            evidence = [load[0], line]
            if load[2] == "sp":
                # GCC spills a resolved fill/line slot across geometry calls.
                spill = next((j for j in reversed(range(i)) if re.search(r"sw\s+\w+," + load[1] + r"\(sp\)", lines[j])), None)
                assert spill is not None, (name, line, load[0])
                reg = re.search(r"sw\s+(\w+),", lines[spill])[1]
                load = load_before(reg, spill)
                assert load and load[2] != "sp", (name, line, lines[spill])
                evidence.extend([lines[spill], load[0]])
            slot = int(load[1])
            assert slot in (16,20,24,28,32,36,40,44,48), (name, line, load[0])
            targets = widget_targets.setdefault(name, {"all": set(), SDK_TARGET: set(), PREPARED_TARGET: set()})
            for table in (SDK_TARGET, PREPARED_TARGET):
                target, fact = im.slot(table, slot)
                targets[table].add(target)
                targets["all"].add(target)
                im.proof[name, target] = list(dict.fromkeys([*im.proof.get((name, target), []), *evidence, fact]))
                indirect[name].add(target)
    assert any(text in indirect[n] for n in widgets)
    width = im.one("(anonymous namespace)::Measurement::width(")
    layout = im.one("PreparedUiLabel::layout(")
    emitter = im.one("PreparedTextLines::emit(")
    truncate = next(n for n in im.blocks if n.startswith("(anonymous namespace)::truncate(char*") and "::operator()" not in n)
    for caller, register in ((emitter, "s6"), (truncate, "s3")):
        im.indirect(caller, width, register, im.initializer(layout,width))
        indirect[caller].add(width)
    im.edge(width, im.one("GfxRenderer::getTextWidth("))
    return bindings


def capture(out, im, routes, names, record, continuation, linked, indirect, excluded):
    one = im.one
    chrome = one(P + "paintChrome(")
    header = one("PreparedHeader::paint(")
    prepared = one("PreparedHeader::capture(")
    sdk = header_painter(im)
    stage = one(P + "paintResource(")
    buf = P + "paintBuffered()"
    band = next((n for n in im.frame if n.startswith(P + "paintBand(")), None)
    strip = one("GfxRenderer::drawUiScene(XpUiScene const&, XpGlyphTarget")
    next_band = P + "nextComparisonBand()"
    rust_render = "<xp_ffi::app::scene::simple::Chrome>::render"
    cpp_render = linked(DRAW, "xp_ui_render", RENDER)
    raster = linked(RENDER, WALK, RASTER)
    themes = []
    for table in ("BaseTheme", "LyraTheme", "Lyra3CoversTheme", "RoundedRaffTheme"):
        n, fact = im.slot(table, 16)
        assert "::drawButtonHints(" in n
        im.indirect(chrome, n, "a6", [*im.lines(chrome, r"lw\s+a6,16\(a5\)"), fact])
        themes.append(n)
    assert len(set(themes)) == 3
    for slot in (8, 48):
        caller = chrome if slot == 8 else one("PreparedStatusPreview::paint(")
        for table in ("BaseTheme", "LyraTheme", "Lyra3CoversTheme", "RoundedRaffTheme"):
            target, fact = im.slot(table, slot)
            reg = "a5"
            im.indirect(caller, target, reg, [fact, *im.lines(caller, rf"lw\s+{reg},{slot}\(\w+\)")])
            indirect[caller].add(target)
    into = boot_view_into(im)
    settings_capture = next((n for n in im.outgoing(NATIVE) if "::{lambda()#" in n), NATIVE)
    crash_capture = next((n for n in im.outgoing(into) if "::{lambda()#" in n), into)
    settings_step = [] if settings_capture == NATIVE else [im.edge(NATIVE, settings_capture)]
    crash_step = [] if crash_capture == into else [im.edge(into, crash_capture)]
    labels = [
        n
        for n in im.frame
        if n.startswith("xp_native_simple_screen::{lambda")
        or n.startswith(settings_capture + "::{lambda(void const*)")
        or n.startswith("BootUiActivity::paintBootViewInto(")
        and "::{lambda(void const*)" in n
    ]
    assert len(labels) == 4, labels
    native_labels = next(n for n in labels if n.startswith(settings_capture))
    settings_wrappers = {n for n in im.frame if n.endswith("::render(RenderLock&&)") and NATIVE in im.outgoing(n)}
    settings_tables = [
        t
        for t in im.tables
        if t.endswith("Activity") and im.tables[t][1] >= 156 and im.slot(t, 28)[0] in settings_wrappers | {NATIVE}
    ]
    for table in settings_tables:
        fn, fact = im.slot(table, 144)
        assert fn.endswith("::footerLabels() const")
        im.indirect(native_labels, fn, "a5", [*im.lines(native_labels, r"lw\s+a5,144\(a5\)"), fact])
        indirect[native_labels].add(fn)
    for fn in labels:
        owner = fn.rsplit("::{lambda", 1)[0]
        im.indirect(chrome, fn, "a5", im.initializer(owner, fn))
        indirect[chrome].add(fn)
    linked(chrome, prepared)
    linked(chrome, header, *[n for n in [prepared_header(im)] if n != header], sdk)

    def qualify_chrome(label, prefix, task="render"):
        for n in sorted({header, prepared, *themes, *indirect[chrome]}):
            if n == header:
                if not label.endswith("/band"):
                    continuation(label + "/" + n, task, prefix + [chrome], n)
                if not label.endswith("/buffered"):
                    for segment, phase in (("preparation", "preparation"), ("sealed", "replay")):
                        continuation(f"{label}/{segment}/{n}", task, prefix + [chrome], n, phase=phase)
            else:
                continuation(label + "/" + n, task, prefix + [chrome], n)
                if n in themes:
                    continuation(label + "/sealed/" + n, task, prefix + [chrome], n, sealed=True)

    constructor = one(P + "SimpleScreenPresentation(")
    destructor = one(P + "~SimpleScreenPresentation(")
    linked("xp_native_simple_screen", constructor, "xp_font_screen_begin")
    linked("xp_native_simple_release", destructor, "xp_font_screen_end")
    owners = {n for n in im.blocks if "::NativeHost as " in n and SIMPLE in im.outgoing(n)}
    assert len(owners) == 5
    validate = "xp_ui::draw::validate"
    valid_sink = "<xp_ui::ffi::Raster as xp_ui::draw::Sink>::resource_valid"
    valid_path = linked(RENDER, validate, valid_sink)
    im.indirect(valid_sink, VALID, "a3", im.initializer(SIMPLE, VALID))
    app_paint = "xp_ffi::app::text_paint::paint"
    text_draw = "xp_ffi::app::scene::text"
    im.edge(text_draw, app_paint)
    im.initializer(rust_render, text_draw)
    im.raster_resource(RESOURCE, im.initializer(SIMPLE, RESOURCE))
    im.edge(RESOURCE, "xp_native_simple_chrome")
    im.edge("xp_native_simple_chrome", chrome)
    im.initializer(SIMPLE, VALID)
    renderer = linked(SIMPLE, rust_render, RENDER)
    for a, b in ((rust_render, RENDER), (RASTER, RESOURCE), ("xp_native_simple_chrome", chrome), (chrome, header)):
        im.prove_restored(a, b)
    for owner in sorted(owners):
        # Both dialog instantiations have distinct paint and validation callbacks.
        for role, dispatcher, slot in (("paint", RESOURCE, 16), ("valid", VALID, 12)):
            (callback,) = [
                n
                for n in im.blocks
                if n.startswith(owner.split(">::paint")[0] + ">" + "::paint::" + role)
                and "<" + n + ">" in im.blocks[owner]
            ]
            im.indirect(
                dispatcher,
                callback,
                "a5",
                [*im.lines(dispatcher, rf"lw\s+a5,{slot}\(a0\)"), *im.initializer(owner, callback)],
            )
            if role == "paint":
                paint_callback = callback
        valid_callback = callback
        source_roots = []
        if "settings::NativeHost" in owner:
            # The settings callback releases its header frame before entering the four-label footer.
            footer = owner.split(">::paint")[0] + ">::footer"
            im.edge(paint_callback, footer)
            im.prove_restored(paint_callback, footer)
            assert (paint_callback, footer) in im.restored
            draw_footer = "<xp_ffi::app::abi::Resources>::draw_footer"
            im.edge(footer, draw_footer)
            im.raster_resource(paint_callback, im.initializer(owner, paint_callback))
            for label, row in routes.items():
                chain = names(row)
                if label.startswith("s1-render-footer-") and draw_footer in chain:
                    start = chain[:chain.index(RASTER) + 1]
                    record("settings/root-footer/" + label, row["task"],
                           start + [paint_callback, footer] + chain[chain.index(draw_footer):], label)
        if "message::Empty" not in owner:
            im.edge(paint_callback, app_paint)
            source_roots.append(([], app_paint))
        if "keyboard::NativeHost" in owner:
            im.edge(paint_callback, "xp_keyboard_draw_key")
        im.edge(owner, SIMPLE)
        candidates = [(label, names(r)) for label, r in routes.items() if r["task"] in LIMITS and owner in names(r)]
        assert candidates, owner
        for label, chain in candidates:
            if RENDER not in chain or chain.index(owner) > chain.index(RENDER):
                continue
            prefix = chain[: chain.index(owner) + 1]
            converted = prefix + renderer[:-1] + raster
            if RASTER in chain:
                cb = chain[chain.index(RASTER) + 1 :][:1]
                if cb == [text_draw]:
                    record(
                        "direct-text/" + label,
                        routes[label]["task"],
                        converted + chain[chain.index(RASTER) + 1 :],
                        label,
                    )
            if paint_callback in chain and "header" not in label and "footer" not in label:
                record(
                    "source/" + label,
                    routes[label]["task"],
                    converted + [RESOURCE] + chain[chain.index(paint_callback) :],
                    label,
                )
        for task in sorted({routes[k]["task"] for k, _ in candidates}):
            prefix = max(
                (c[: c.index(owner) + 1] for k, c in candidates if routes[k]["task"] == task),
                key=lambda p: sum(im.frame[n] for n in p),
            )
            owner_key = task + "/" + owner.split("::")[2] + "/" + ("empty" if "message::Empty" in owner else "view")
            converted = prefix + renderer[:-1] + raster
            qualify_chrome(owner_key, converted + [RESOURCE, "xp_native_simple_chrome"], task)
            continuation(owner_key + "/source-entry", task, converted + [RESOURCE], paint_callback)
            if "keyboard::NativeHost" in owner:
                key = one("KeyboardEntryActivity::paintKey(")
                linked("xp_keyboard_draw_key", key)
                for segment, phase in (("buffered-key", "buffered"), ("preparation-key", "preparation"),
                                       ("sealed-key", "replay")):
                    continuation(owner_key + "/" + segment, task,
                                 converted + [RESOURCE, paint_callback, "xp_keyboard_draw_key", key],
                                 one("void freeink::ui::keyboard<0u>"),
                                 original="rust-keyboard-sdk-key-truncate-sd-open" if phase == "buffered" else None,
                                 phase=phase)
            for path, root in source_roots:
                continuation(owner_key + "/sealed/" + root, task, converted + [RESOURCE, paint_callback] + path, root,
                             sealed=True)
                continuation(owner_key + "/forward/" + root, task, converted + [RESOURCE, paint_callback] + path, root)
            continuation(owner_key + "/validate", task, prefix + renderer[:-1] + valid_path + [VALID], valid_callback)
            for n in ("xp_native_simple_screen", "xp_native_simple_release", "xp_native_simple_next_band"):
                im.edge(SIMPLE, n)
                continuation(owner_key + "/" + n, task, prefix + [SIMPLE], n)
    for a, b in (
        ("xp_native_simple_next_band", next_band),
        ("xp_native_simple_release", P + "endComparison()"),
        ("xp_native_simple_screen", one(P + "prepareHeader(")),
        ("xp_native_simple_next_band", P + "beginComparison()"),
        (P + "beginComparison()", P + "prepareBands()"),
        (next_band, "PreparedScreenText::finishPass()"),
        (next_band, "PreparedScreenText::beginBand()"),
        (P + "prepareBands()", "xp_font_screen_seal"),
        (buf, DRAW),
        (strip, DRAW),
    ):
        im.edge(a, b)

    # Physical rendering entry is virtual. Bind its slot for each native
    # Settings implementation that uses the shared renderer in this image.
    row = names(routes["native-settingsui-header"])
    prefix = row[: row.index(ADAPTER)]
    entry = prefix[-1]
    tables = [t for t in im.tables if t.endswith("Activity") and im.tables[t][1] >= 152 and im.slot(t, 28)[0] == NATIVE]
    wrappers = [n for n in im.frame if n.endswith("::render(RenderLock&&)") and NATIVE in im.outgoing(n)]
    expected = {
        "StatusBarSettingsActivity",
        "HomeButtonSettingsActivity",
    }
    if "SettingsActivity::buildRustScene(XpUiScene&)" in im.frame:
        expected.add("SettingsActivity")
    assert {n.split("::")[0] for n in wrappers} == expected
    for wrapper in wrappers:
        cls = wrapper.split("::")[0]
        slot = im.slot(cls, 28)
        assert slot[0] == wrapper
        im.indirect(entry, wrapper, r"\w+", [slot[1]])
        im.edge(wrapper, NATIVE)
        im.prove_restored(wrapper, NATIVE)
        assert (wrapper, NATIVE) in im.restored, ("charge the retained Settings wrapper", wrapper)
    assert {"AboutActivity", "LanguageSelectActivity"} <= set(tables)
    assert not {"ClockSettingsActivity", "ClockSyncActivity", "TimezonePickerActivity",
                "ButtonRemapActivity", "KeyboardLayoutsActivity"} & set(im.tables)
    im.indirect(entry, NATIVE, r"\w+", [im.slot(t, 28)[1] for t in sorted(tables)])
    prefix += [NATIVE]
    for offset, title in ((96, "resources"), (132, "title"), (136, "trailing")):
        for table in settings_tables:
            fn = im.virtual(settings_capture, offset, table)
            continuation("settings/admission/" + title + "/" + table, "render", prefix + settings_step, fn)
    for label, r in routes.items():
        chain = names(r)
        if label.startswith("native-settingsui-") and ADAPTER in chain:
            after = chain[chain.index(ADAPTER) + 1 :]
            if after[0] in im.outgoing(NATIVE):
                im.edge(NATIVE, after[0])
                record("settings-direct/" + label, "render", prefix + after, label)
            elif after[0].startswith("SettingsUiActivity::buildRustScene"):
                im.indirect(NATIVE, after[0], "a5", [im.slot(t, 80)[1] for t in tables])
                record("settings-direct/" + label, "render", prefix + after, label)
    native_source = one("SettingsUiActivity::rustResources()::{lambda(void*, XpGlyphTarget")
    im.indirect(stage, native_source, "a6", im.initializer("SettingsUiActivity::rustResources()", native_source))
    for edge in (
        (settings_capture, buf),
        (NATIVE, PAINT),
        (settings_capture, one(P + "prepareHeader(")),
        (settings_capture, one(P + "~SimpleScreenPresentation(")),
        (stage, chrome),
        (stage, one("PreparedStatusPreview::paint(")),
    ):
        im.edge(*edge)
    if band:
        linked(buf, band, strip, DRAW)
        band_wrapper = [buf, band, strip]
    else:
        sites = im.lines(buf, r"\sjalr?\s+.*<" + re.escape(DRAW) + ">$")
        assert len(sites) == 2, sites
        im.edge(buf, P + "beginComparison()")
        im.edge(buf, next_band)
        band_wrapper = [buf]
    for mode, wrapper in (("buffered", [buf]), ("band", band_wrapper)):
        route = prefix + settings_step + wrapper + cpp_render[:-1] + raster
        im.raster_resource(stage, im.initializer(buf if mode == "buffered" or not band else band, stage))
        im.prove_restored(RASTER, stage)
        qualify_chrome("settings/" + mode, route + [stage])
        continuation("settings/" + mode + "/preview", "render", route + [stage], one("PreparedStatusPreview::paint("))
        for label, r in routes.items():
            chain = names(r)
            if (
                label.startswith("native-settingsui-")
                and native_source in chain
                and not ("header" in label or "footer" in label)
            ):
                record(
                    "settings/" + mode + "/ordinary/" + label,
                    "render",
                    route + [stage] + chain[chain.index(native_source) :],
                    label,
                )
    for n in (one(P + "prepareHeader("), one(P + "~SimpleScreenPresentation("), buf):
        continuation("settings/lifecycle/" + n, "render", prefix + settings_step, n)
    crash = "CrashActivity::render(RenderLock&&)"
    crash_view = (
        "BootUiActivity::paintBootView(XpUiBootView, XpUiRefresh, BootUiActivity::ViewData const&, unsigned short)"
    )
    into = boot_view_into(im)
    crash_source = one("BootUiActivity::rustResources()::{lambda(void*, XpGlyphTarget")
    im.indirect(entry, crash, r"\w+", [im.slot("CrashActivity", 28)[1]])
    assert im.slot("CrashActivity", 28)[0] == crash
    crash_prefix = prefix[:-1] + linked(
        crash, crash_view, one("bool BootUiActivity::paintBootViewWithCapacity<(unsigned short)19>"), into
    )
    finish = one("RustActivityAdapter::finishPaintedScene(")
    publish = one("RustActivityAdapter::publishRustScene(")
    linked(finish, publish, "xp_ui_scene_gate_publish")
    reject = "RustActivityAdapter::rejectRustScene()"
    for title, initial in (("settings", prefix), ("crash", crash_prefix)):
        linked(initial[-1], finish)
        record(title + "/publish", "render", initial + [finish, publish, "xp_ui_scene_gate_publish"])
        if reject in im.outgoing(initial[-1]):
            linked(initial[-1], reject)
            continuation(title + "/reject", "render", initial, reject)
    linked(crash_capture, buf)
    linked(into, PAINT, DRAW)
    im.indirect(stage, crash_source, "a6", im.initializer("BootUiActivity::rustResources()", crash_source))
    for mode, wrapper in (("buffered", [buf]), ("band", band_wrapper)):
        paint_prefix = crash_prefix + crash_step + wrapper + cpp_render[:-1] + raster
        qualify_chrome("crash/" + mode, paint_prefix + [stage])
        text = one("GfxRenderer::drawUiText(")
        linked(crash_source, text)
        continuation("crash/" + mode + "/source-text", "render", paint_prefix + [stage, crash_source], text)
    for n in [one(P + "prepareHeader("), one(P + "~SimpleScreenPresentation("), next_band]:
        if n == next_band:
            linked(buf, n)
            continuation("crash/" + n, "render", crash_prefix + crash_step + [buf], n)
        else:
            im.edge(crash_capture, n)
            continuation("crash/" + n, "render", crash_prefix + crash_step, n)
    legacy = one("BaseTheme::drawHeader(")
    target, fact = im.slot("BaseTheme", 24)
    assert legacy == target
    im.indirect(crash_source, legacy, r"\w+", [fact])

    valid_stage = one(P + "valid(")
    native_valid = one("SettingsUiActivity::rustResources()::{lambda(void*, unsigned long")
    im.indirect(valid_sink, valid_stage, "a3", im.initializer(buf, valid_stage))
    im.indirect(valid_stage, native_valid, r"\w+", im.initializer("SettingsUiActivity::rustResources()", native_valid))
    for mode, wrapper in (("buffered", [buf]), ("band", band_wrapper)):
        continuation(
            "settings/" + mode + "/ordinary-validate",
            "render",
            prefix + settings_step + wrapper + cpp_render[:-1] + valid_path + [valid_stage],
            native_valid,
        )
    # Cold splash is entered synchronously from setup on the Arduino loop task.
    boot = "BootActivity::onEnter()"
    splash = "BootActivity::paintSplash()"
    enter = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::enter"
    thunk = one("ActivityManager::begin(XpAppRuntime const&)::{lambda(void*)#2}::_FUN")
    launch = linked(
        "loopTask(void*)",
        "setup()",
        "ActivityManager::goToBoot()",
        one("(anonymous namespace)::navigate("),
        "(anonymous namespace)::send(XpAppEvent const&)",
        "xp_app_event",
        "<xp_ui::app::Application<xp_ffi::app::Owner>>::replace::<xp_ffi::app::App>",
        enter,
    )
    legacy_table = "ActivityManager::begin(XpAppRuntime const&)::legacy"
    addr, _ = im.objects[legacy_table]
    (ptr,) = struct.unpack("<I", im.bytes_at(addr + 8, 4))
    assert im.address[ptr] == thunk
    im.indirect(enter, thunk, "a5", [*im.lines(enter, r"lw\s+a5,8\(a2\)"), f"{legacy_table}+8 = {ptr:#x}"])
    assert im.slot("BootActivity", 12)[0] == boot
    im.indirect(thunk, boot, r"\w+", [im.slot("BootActivity", 12)[1]])
    boot_prefix = ["vPortTaskWrapper", *launch, thunk, *linked(boot, splash)]
    for n in (
        one("BootSplashPresentation::prepare("),
        "xp_font_screen_begin",
        "xp_font_screen_seal",
        "SimpleScreenFonts::~SimpleScreenFonts()",
        one("GfxRenderer::compareUiBands("),
    ):
        im.edge(splash, n)
        continuation(BOOT_BANDS if n.startswith("GfxRenderer::compareUiBands(") else "boot/" + n, "loop", boot_prefix, n)
    metrics = one("BootSplashPresentation::textWidth(")
    center = "<xp_ui::boot::view::View>::centered"
    prep = one("BootSplashPresentation::prepare(")
    linked(prep, "xp_ui_boot_view", center)
    im.indirect(center, metrics, "a4", im.initializer(prep, metrics))
    continuation("boot/title-width", "loop", boot_prefix + [prep, "xp_ui_boot_view", center], metrics)
    # SD mount failure paints the message synchronously from setup().
    message = one("ActivityManager::goToFullScreenMessage(")
    early = linked("loopTask(void*)", "setup()", message, *launch[3:])
    message_route = names(routes["r3-message-enter-text"])
    dialog_enter = "<xp_ffi::app::dialog::Target>::enter"
    message_owner = message_route[message_route.index(dialog_enter) + 1]
    linked(enter, dialog_enter, message_owner, SIMPLE)
    start = ["vPortTaskWrapper", *early, dialog_enter, message_owner]
    pix = message_route[message_route.index(RASTER) + 1]
    continuation("boot/sd-error-text", "loop", start + renderer[:-1] + raster, pix)
    for n in ("xp_native_simple_screen", "xp_native_simple_release", "xp_native_simple_next_band"):
        continuation("boot/sd-error/" + n, "loop", start + [SIMPLE], n)
    callback = one("BootSplashPresentation::resources()::{lambda(void*, XpGlyphTarget")
    im.raster_resource(callback, im.initializer("BootSplashPresentation::resources()", callback))
    for mode, pre in (("buffered", []), ("band", [one("GfxRenderer::compareUiBands("), strip])):
        linked(splash, *pre, DRAW)
        continuation("boot/" + mode, "loop", boot_prefix + pre + cpp_render[:-1] + raster, callback)


BOOT_BANDS = "boot/compare-ui-bands"
BOOT_SPELLINGS = (
    BOOT_BANDS,
    "boot/GfxRenderer::compareUiBands(XpUiScene const&, XpUiPaint const*) const",
    "boot/GfxRenderer::compareUiBands(XpUiScene const&, XpUiPaint const*, PreparedScreenText&) const",
)
HEADER_PAINT = "PreparedHeader::paint(GfxRenderer const&) const"
SETTINGS_HEADER = "inherited/s1-render-header-BaseTheme--owned-list-header-bookmarks"


def boot_key(routes):
    found = routes.keys() & set(BOOT_SPELLINGS)
    if len(found) != 1:
        raise ValueError(f"expected exactly one boot band comparison route, found {sorted(found)}")
    return found.pop()


def check_parent(report, parent):
    if parent["mode"] != report["mode"] or parent["elf"] == report["elf"]:
        raise ValueError("expected a distinct parent ELF in the same build mode")
    old, new = parent["routes"], report["routes"]
    pairs = {key: [key] for key in old}
    required = {SETTINGS_HEADER}
    if report["mode"] == "compare":
        pairs[boot_key(old)] = [boot_key(new)]
        buffered_key = "render/keyboard/view/buffered-key"
        source_key = "source/rust-keyboard-sdk-key-truncate-sd-open"
        if buffered_key not in old and "widget_bindings" in report:
            pairs[source_key].append(buffered_key)
        for owner in ("settings", "crash"):
            band = f"{owner}/band/"
            previous = band + HEADER_PAINT
            replay = band + "sealed/" + HEADER_PAINT
            preparing = band + "preparation/" + HEADER_PAINT
            if replay in old:
                # A report with separate pass bounds already has the comparable replay row.
                # The superseded duplicate under 'band' used the buffered target.
                if previous in old:
                    pairs[previous] = [f"{owner}/buffered/" + HEADER_PAINT]
            else:
                if previous not in old:
                    raise ValueError(f"parent missing band header: {previous}")
                pairs[previous] = [replay]
                if "widget_bindings" in report:
                    pairs[previous].append(preparing)
            obsolete = f"{owner}/buffered/sealed/{HEADER_PAINT}"
            if obsolete in old:
                # This archived bound used the prepared target during the buffered pass.
                pairs[obsolete] = [replay]
            if owner == "crash":
                required.update((replay, f"{owner}/buffered/" + HEADER_PAINT))
        required.add(boot_key(new))
    missing = {key: [k for k in targets if k not in new] for key, targets in pairs.items()
               if any(k not in new for k in targets)}
    if missing:
        raise ValueError(f"parent routes missing from candidate: {missing}")
    totals = {}
    dispositions = {}
    for key, targets in pairs.items():
        if targets != [key]:
            dispositions[key] = {}
        for target in targets:
            before, after = old[key], new[target]
            if before["task"] != after["task"]:
                raise ValueError(f"task changed for {key} -> {target}")
            values = [before["total"], after["total"]]
            if targets != [key]:
                dispositions[key][target] = values
            # More than one historical spelling can bind a target. Enforce the tighter bound.
            if target not in totals or before["total"] < totals[target][0]:
                totals[target] = values
    if required - totals.keys():
        raise ValueError(f"missing protected parent comparisons: {sorted(required - totals.keys())}")
    growing = {k: LIMITS[new[k]["task"]] - after for k, (before, after) in totals.items() if after > before}
    failures = sorted(k for k, margin in growing.items() if margin < 800)
    report["parent"] = dict(elf=parent["elf"], matched=len(pairs), compared=len(totals), growing=len(growing),
                            minimum_growing_margin=min(growing.values(), default=None),
                            dispositions=dispositions, added=sorted(new.keys() - totals.keys()),
                            protected={k: totals[k] for k in sorted(required)}, failures=failures)
    report["failures"] = sorted(set(report["failures"]) | set(failures))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    parser.add_argument("--audit", required=True, type=Path)
    parser.add_argument("--base-audit", type=Path, help="regenerate the pinned comparison totals from this audit")
    parser.add_argument("--parent-report", type=Path, help="also enforce growth against the integration parent in this mode")
    parser.add_argument("--mode", choices=("release", "compare"), required=True)
    parser.add_argument("--output", required=True, type=Path)
    if not __debug__:
        parser.error("run the stack audit with assertions enabled")
    args = parser.parse_args()
    report = audit(args.audit, args.base_audit, args.mode, args.tool_prefix)
    if args.parent_report:
        check_parent(report, read(args.parent_report))
        print("Integration parent", {k: v for k, v in report["parent"].items() if k != "added"})
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    print({k: report[k] for k in ("mode", "elf", "maxima", "minimum_growing_margin", "growing")})
    if report["failures"]:
        raise SystemExit(f"{len(report['failures'])} routes fail the stack budget: {report['failures'][:5]}")
