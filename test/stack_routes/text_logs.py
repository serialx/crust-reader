"""Follow every linked text paint to its diagnostics and storage calls.

The recorded routes name one ending for each text painter. This walk reads all
linked calls below it. It binds each stored callback by the source statement at
the call, so a new callback without a binding stops the audit.
"""

import re
import struct
from collections import defaultdict
from functools import cache
from pathlib import Path

import flash_driver
from linked import require

ROOT = Path(__file__).resolve().parents[2]
LOG = "logPrintf(char const*, char const*, char const*, ...)"
SD, RUNTIME, REGISTRY = "xp_ffi::font_sd::", "xp_ffi::font_runtime::", "xp_ffi::font_registry::"
ANON = "(anonymous namespace)::"

# Calls that a paint cannot take. Each needs the statement that proves it.
# Kerning and ligatures stay reachable below SD + "prewarm", which takes them
# as an argument.
STYLE = "<xp_core::sdfont::pool::Cache>::prewarm_style"
RESIDENT = "<xp_core::sdfont::pool::Resident>::"
PLAN = "xp_ffi::page_render::gray::"
KERNING = ((STYLE, RESIDENT + "build_kern"), (STYLE, RESIDENT + "load_ligatures"))
# gray::prepare records a page that a scan has prepared. Its provider answers
# from memory, and its renderer refuses a text that needs more.
GRAY, SERVICES = PLAN + "prepare", "xp_ffi::page_render::direct::"
GRAY_PROVIDER = tuple((None, REGISTRY + n) for n in ("glyph", "coverage", "kern", "prewarm", "diagnostic"))
GRAY_COMPANION = (("xp_ffi::font_registry::companion", "xp_sd_font_variant"),)
GRAY_RENDERER = ((None, SERVICES + "miss"), (None, RUNTIME + "miss"), (None, SD + "resident"),
                 (None, "<xp_ffi::font_registry::Owner>::ensure"))
GRAY_EDGES = GRAY_PROVIDER + GRAY_COMPANION + GRAY_RENDERER
PREMISES = (
    ("rust/crates/xp-ffi/src/page_render/gray.rs",
     r"\|\| t\.scanning != 0\s+{\s+return;.*family,\s+glyph,\s+coverage,\s+kern,\s+prewarm,.*diagnostic: None,"
     r".*direct::record\((?:\s*[^,]+,){3}\s*super::Recording::Gray\(plan\),", None, GRAY_PROVIDER),
    ("rust/crates/xp-ffi/src/page_render/gray.rs",
     r"fn companion\((?:(?!\n}).)*?get\(r\.provider\.context, id, 0\)", None, GRAY_COMPANION),
    ("rust/crates/xp-ffi/src/page_render.rs",
     r"Some\(Recording::Gray\(plan\)\) = self\.recording\.as_mut\(\) {\s+plan\.reject_item\(\);\s+return None;\s+}"
     r"\s+self\.services\s+\.resident\(.*textm::draw::walk_pair\((?:(?!textm::draw::walk_pair).)*?plan\.add\("
     r"(?:(?!textm::draw::walk_pair).)*?\);\s+return;\s+}\s+textm::draw::walk_pair\("
     r".*requested != section && !self\.engine\.exists\(requested\) {(?:(?!}).)*return section;", None, GRAY_RENDERER),
    # A paint lends the open run to the text fitter, never the app services.
    ("rust/crates/xp-ffi/src/app/text_paint.rs", r"services: Measure::Run\(&run\)", "Measure::Resources",
     ((None, "<xp_ffi::app::abi::Resources>::text_width"),)),
    # A paint adds glyphs with resident(). It never asks for kerning or ligatures.
    ("rust/crates/xp-ffi/src/font_sd.rs",
     r"fn resident\((?:(?!\n}).)*?1 << \(style & 3\),\s+metadata,\s+false,\s+true,\s+\)", None,
     KERNING),
    ("rust/crates/xp-ffi/src/app/files/device/paint.rs",
     r"xp_sd_font_prewarm\((?:\s*[^,]+,){6}\s*0,\s*0,\s*1,\s*\)", None, KERNING),
    ("rust/crates/xp-ffi/src/app/epub/option_popup.rs",
     r"xp_sd_font_prewarm\((?:\s*[^,]+,){6}\s*0,\s*0,\s*1,\s*\)", None, KERNING),
    ("rust/crates/xp-ffi/src/app/epub/children/chapter_view.rs",
     r"xp_sd_font_prewarm\((?:\s*[^,]+,){6}\s*0,\s*0,\s*1,\s*\)", None, KERNING),
    ("lib/GfxRenderer/GfxRenderer.cpp",
     r"textCount \+ 1, styleMask, false, false, true\);.*text, 1,\s+styleMask, metadataOnly, false, true\);", None, KERNING),
)

# Functions that call themselves, with the extra levels one call can take.
REPEATS = {
    STYLE: 1,  # pool.rs: the retry finds the reserved bitmap.
    "HalFile::~HalFile()": 0,  # The deleting form of the same destructor.
    "<xp_layout::para::paragraph::Metrics>::width": 1,  # paragraph_layout.rs: the rest of a word after its focus part.
}

ALLOC = ("xp_native_sd_allocate",)
FREE = ("xp_native_sd_free",)
STYLES = (SD + "allocate_internal",)
FREE_STYLES = (SD + "free_internal",)
CALLBACK = "glyph_miss_ctx"
GPOS = "xp_shape::lookup::gpos::"
FITS = "xp_shape::service::fits::<xp_ffi::font_shape::device::Device>"

# (source file, statement at the call, possible targets). An empty target
# list needs the reason why the callback adds no logging call.
BINDINGS = (
    # sdfont::pool::Services is only built in font_sd.rs with_pool_read.
    ("sdfont/pool.rs", r"callback\(self\.context, event", (SD + "diagnostic",)),
    ("sdfont/pool.rs", r"\((?:s|io)\.open\)\(", (SD + "open",)),
    ("sdfont/pool.rs", r"\.close\)\(", (SD + "close",)),
    ("sdfont/pool.rs", r"self\.0\.read\)\(", (SD + "read", SD + "reuse_record", SD + "remember_record")),
    ("sdfont/pool.rs", r"\.alloc\)\(", ALLOC),
    ("sdfont/pool.rs", r"\.free\)\(", FREE),
    ("sdfont/pool.rs", r"\.heap\)\(", (SD + "heap",)),
    ("sdfont/pool.rs", r"\.clock\)\(", (SD + "clock",)),
    ("sdfont/pool.rs", r"\.corrupt\)\(", (SD + "corrupt",)),
    # Each getter of a prewarm returns one prepared string.
    ("sdfont/pool.rs", r"getter\(context, index\)", ()),
    ("src/font_sd.rs", r"getter\(context, index\)", ()),
    ("src/font_sd.rs", r"emit\((?:segment|text)\)", ()),  # The two local closures of prepare().
    # The one Allocator is font_sd.rs MEMORY.
    ("sdfont/load.rs", r"\(io\.alloc\)\(", (SD + "allocate_resident",)),
    ("sdfont/load.rs", r"\(io\.alloc_styles\)\(", STYLES),
    ("sdfont/load.rs", r"\.free\)\(", FREE),
    ("sdfont/parser.rs", r"\.free_resident\)\(", FREE),
    ("sdfont/parser.rs", r"\.free_styles\)\(", FREE_STYLES),
    ("sdfont/parser.rs", r"allocator\.styles\)\(", STYLES),
    ("sdfont/owner.rs", r"\(allocator\.styles\)\(", STYLES),  # Control owns &MEMORY, font_registry.rs.
    ("sdfont/owner.rs", r"\.free_styles\)\(", FREE_STYLES),
    ("sdfont/owner.rs", r"free_owner\(", FREE_STYLES),
    ("sdfont/catalog_storage.rs", r"memory\.styles\)\(", STYLES),
    ("sdfont/catalog_storage.rs", r"memory\.free_styles\)\(", FREE_STYLES),
    ("font/registry.rs", r"self\.get\)\(", ()),  # An array read in sdfont/catalog.rs.
    # The one text provider is font_registry.rs xp_font_registry_provider.
    ("textm/native.rs", r"diagnostic\(self\.context, event", (REGISTRY + "diagnostic",)),
    ("textm/native.rs", r"provider\.family\)\(", (REGISTRY + "family", PLAN + "family")),
    ("textm/native.rs", r"provider\.companion\?\)\(", (REGISTRY + "companion", PLAN + "companion")),
    ("textm/native.rs", r"provider\.prewarm\)\(", (REGISTRY + "prewarm", PLAN + "prewarm")),
    ("textm/native.rs", r"p\.glyph\)\(", (REGISTRY + "glyph", PLAN + "glyph")),
    ("textm/native.rs", r"p\.coverage\)\(", (REGISTRY + "coverage", PLAN + "coverage")),
    ("textm/native.rs", r"p\.kern\)\(", (REGISTRY + "kern", PLAN + "kern")),
    ("page_render/gray.rs", r"\(r\.provider\.family\)\(", (REGISTRY + "family",)),
    ("page_render/gray.rs", r"get\(r\.provider\.context|r\.provider \.companion", (REGISTRY + "companion",)),
    ("textm/native.rs", r"provider\.bidi_acquire\)\(", (REGISTRY + "acquire_bidi",)),
    ("textm/native.rs", r"provider\.bidi_release\)\(", ()),  # Clears one flag.
    # Glyph callbacks of the three paint contexts.
    ("src/textm.rs", r"prepare\(context,", ("xp_ffi::text_run::prepare",)),
    ("src/textm.rs", r"^miss\(", ("xp_font_glyph_miss", "xp_ffi::text_run::miss", "xp_ffi::page_render::direct::miss")),
    ("src/textm.rs", r"observe\(context,", ()),  # Null outside the host tests.
    ("src/textm.rs", r"flash\(bits\.as_ptr\(\)\)", ()),  # Compares an address.
    ("src/page_render.rs", r"^observer\(", ()),  # Null outside the host tests.
    ("src/font.rs", r"miss\(\(\*data\)\." + CALLBACK, (SD + "miss",)),
    ("src/font.rs", r"coverage\(\(\*data\)\." + CALLBACK, ()),  # Vector faces only, absent on X3.
    ("src/font.rs", r"kern\(\(\*data\)\." + CALLBACK, ()),  # Vector faces only.
    ("src/font_runtime.rs", r"load\(\(\*font\)\." + CALLBACK, (SD + "miss",)),
    ("src/font_runtime.rs", r"vector\(\(\*font\)\." + CALLBACK, ()),  # Vector faces only.
    ("src/font_runtime.rs", r"^record\(cache, font", ()),  # A local switch, not a pointer.
    ("font/runtime.rs", r"\(call\.physical\.generation\)\(", (RUNTIME + "generation",)),
    ("font/runtime.rs", r"log\(self\.context, font", (RUNTIME + "diagnostic",)),
    ("font/cache.rs", r"\(io\.alloc\)\(", (RUNTIME + "allocate",)),
    ("font/cache.rs", r"\(io\.free\)\(", (RUNTIME + "free",)),
    # font_shape/device.rs is the one Host of the shaper.
    ("xp-shape/src/heap.rs", r"fits\(", (FITS,)),
    ("xp-shape/src/lookup/gpos.rs", r"accept\(glyphs, j\)", (GPOS + "accept_base", GPOS + "accept_ligature")),
    ("FlashBlobCache.cpp", r"read\(ctx, done, chunk, n\)", (ANON + "readChunk(void*, unsigned long, unsigned char*, unsigned long)",)),
    ("SdFontPhysical.cpp", r"~HalFile\(\)", ("HalFile::~HalFile()",)),
    # Compiler switch tables inside one function.
    ("src/ui_plan.rs", r"^match Kind::from_byte", ()),
    ("bidi/algorithm.rs", r"", ()),
    ("font_shape/device.rs", r"^let kind = match event", ()),
    ("xp-shape/src/shaper/mod.rs", r"^match pause", ()),
    ("xp-shape/src/shaper/use_shaper.rs", r"^matches!\(glyph\.category,", ()),
    ("inflate/core.rs", r"^match state", ()),
    ("section/mod.rs", r"^let failure = match", ()),
)

# Every painter, measurement and font call that can reach the shaper or a face.
TEXT = ("xp_ffi::page_render::direct::record", "xp_ffi::app::text_paint::draw", "<xp_ffi::text_run::Run>::",
        "<xp_core::textm::native::Engine>::", "xp_core::textm::", "<xp_core::textm::", "xp_shape_visual",
        "xp_ui_plan_text", "xp_ffi::textm::", REGISTRY, RUNTIME, SD,
        "xp_font_", "<xp_ffi::page_render::Renderer", "xp_core::page::render::", "xp_ffi::page_render::render",
        "xp_sd_font_", "xp_native_width")

# Page pictures have their own recorded routes. This walk is about text.
PICTURES = ("xp_ffi::image", "xp_ffi::png", "xp_ffi::gif", "xp_png", "xp_gif", "xp_book_", "JPEG", "DecodeJPEG",
            "xp_core::png", "xp_core::image", "<xp_core::image", "xp_native_page_image", "xp_native_draw_scaled",
            "<xp_ffi::page_render::images", "xp_ffi::page_render::images", "xp_ffi::app::epub::book_owner",
            "<xp_ffi::app::epub::book_owner")
FATAL = ("core::panicking", "core::slice::index", "core::option::unwrap_failed", "core::option::expect_failed",
         "core::result::unwrap_failed", "core::cell::", "alloc::raw_vec::handle_error", "alloc::alloc::handle",
         "std::__throw", "std::terminate", "__cxa", "__assert", "__stack_chk_fail", "abort", "_Unwind", "core::str::")
SORT = "core::slice::sort::"  # A leaf with its own frame, as in replay.py shared_terminals().
FORMAT = re.compile(r"%(?:%|[-0]*\d*(?:\.\d+)?(?:l|z)?[duxX]|-?\d*(?:\.(?:\d+|\*))?s|\d*p)")


# Logging.cpp finishLine() samples SP. It writes to the serial port only when
# LogHeadroom.h leaves this much below it. Otherwise it queues the line, and a
# later line or drainLogs() writes it from a shallower call.
FINISH = ANON + "finishLine(char const*)"
OPEN = "HalStorage::openFontFile(char const*, HalFile&)"
OPEN_LINE = "logReadOpenFailure(char const*, char const*)"  # The line of a failed font open, with one known format.
WRITERS = (ANON + "drainOwned()", "vTaskDelay")
HEADROOM = "lib/Logging/LogHeadroom.h"
STACKS = dict(loop=16384, render=10240)
ORDINARY = dict(loop=7392, render=5856)

# A second measurement with a smaller condition. Every glyph and table is in
# memory, and no text needs the Indic shaper.
SHAPER = "xp_shape_visual"  # font_shape.rs, never inlined.
SHAPER_CODE = ("xp_shape::", "xp_ffi::font_shape::", SHAPER)
LOOKUP = "<xp_shape::lookup::ApplyContext>::apply_subtables"  # Applies one lookup at one position.
FILES = ("HalStorage::", "HalFile::", "xp_native_sd_file")


def supported(text):
    """BoundedLog.cpp conversion(): every other format uses the legacy logger."""
    return "%" not in FORMAT.sub("", text)


class Walk:
    def __init__(self, functions, direct, blocks, traces, physical, logger, text=None, root=ROOT, resident=False):
        self.frames = {n: r["frame"] or 0 for n, r in functions.items()}
        self.direct, self.blocks, self.traces, self.root = direct, blocks, traces, root
        self.physical = {r["name"]: r for r in physical["functions"]}
        self.roots = physical["roots"]
        self.logger, self.text = logger, text
        self.flash = flash_driver.Driver(functions, direct, traces) if flash_driver.CALLS[0] in functions else None
        self.sources, self.formats = {}, defaultdict(set)
        self.bound, self.active = {}, []
        self.never = self.premises()
        self.resident = resident
        if resident:
            for name in (SHAPER, OPEN):
                require(name in self.frames, f"Review the font file condition: {name}")
        self.legacy = self.roots[LOG]["returning"]["bytes"]
        self.queued = self.queued_line()

    def premises(self):
        never = set()
        for path, needed, absent, edges in PREMISES:
            text = (self.root / path).read_text()
            require(re.search(needed, text, re.S) and not (absent and absent in text), f"Review text paint premise: {path}")
            for a, b in edges:
                # The optimizer can remove a provider function that no paint reaches.
                known = b in self.frames and (a is None or b in self.direct[a])
                require(known or edges in (GRAY_PROVIDER, GRAY_COMPANION), f"Missing text paint edge {a} -> {b}")
            never.update(edges)
        return never

    def statement(self, location):
        path, _, line = location.split(" ")[0].rpartition(":")
        at = re.search(r"(?:^|/)(crates/|lib/|src/|freeink-sdk/)", path)
        if not at or not line.isdigit():
            return path, None
        name = path[at.start(1):]
        name = ("rust/" if name.startswith("crates/") else "") + name
        if name not in self.sources:
            file = self.root / name
            self.sources[name] = file.read_text().splitlines() if file.is_file() else None
        source = self.sources[name]
        return name, source and " ".join(s.strip() for s in source[int(line)-1:int(line)+1])

    def callbacks(self, n):
        """Resolve the indirect calls of one function by their statements."""
        if n in self.bound:
            return self.bound[n]
        found = {}
        for pc, functions, locations in self.traces.get(n, ()):
            if n.startswith("OUTLINED_FUNCTION_"):
                continue  # A shared body returns through its own link register.
            name, text = self.statement(locations[0])
            if text is None:
                # The compiler merged several calls (line 0). The same function
                # names every service again at a call that kept its line.
                found[pc] = None
                continue
            rows = [targets for file, statement, targets in BINDINGS
                    if name.endswith(file) and re.search(statement, text)]
            require(len(rows) >= 1, f"Unbound text callback in {n}: {locations[0]}: {text}")
            names = set()
            for target in rows[0]:
                matches = [f for f in self.frames if f == target or target.endswith("(") and f.startswith(target)]
                require(len(matches) <= 1, f"Ambiguous text callback {target}: {matches}")
                names.update(matches)
            require(names or not rows[0], f"Unlinked text callback {rows[0]} in {n}")
            found[pc] = sorted(names)
        self.bound[n] = found
        return found

    def children(self, n, kern=False, gray=False):
        out = set(self.direct[n]) - {n}
        for names in self.callbacks(n).values():
            out.update(names or ())
        never = self.never - set(KERNING if kern else ()) - set(() if gray else GRAY_EDGES)
        out = {c for c in out if not {(None, c), (n, c)} & never}
        if self.resident:
            out = {c for c in out if c != SHAPER and not c.startswith(FILES)}
        return {c for c in out if not c.startswith(PICTURES + FATAL)}

    def again(self, n):
        """Charge the extra levels of a function that calls itself."""
        if n not in self.direct[n]:
            return 0
        levels = [count for name, count in REPEATS.items() if n.startswith(name)]
        require(len(levels) == 1, f"Unbounded text recursion: {n}")
        return levels[0] * self.frames[n]

    def shaper(self):
        """Prove two rules of the Rust shaper on the linked image and return its functions.

        No function reaches itself, so nested lookups of a font add no stack. No
        function reaches a panic, so damaged font data cannot restart the device.
        """
        rust = {n for n in self.frames if any(s in n for s in SHAPER_CODE)}
        require({LOOKUP, SHAPER} <= rust, "Review the names of the shaper functions")
        ours = lambda n: {c for c in self.direct[n] | {t for ts in self.callbacks(n).values() for t in ts or ()}
                          if c in rust or c.startswith("OUTLINED_FUNCTION_")}
        done = {}

        def visit(n, above):
            require(n not in above, f"Recursion in the shaper: {[*above, n]}")
            if n in done:
                return
            fatal = sorted(c for c in self.direct[n] if c.startswith(FATAL))
            require(not fatal, f"The shaper can panic: {n} -> {fatal}")
            for c in sorted(ours(n)):
                visit(c, (*above, n))
            done[n] = self.frames[n]

        for n in sorted(rust):
            visit(n, ())
        return done

    def queued_line(self):
        """Measure a line that finishLine() only stores. Check the headroom rule."""
        text = (self.root / HEADROOM).read_text()
        values = dict(re.findall(r"constexpr size_t (\w+) = ([\d +]+);", text))
        require(values.keys() == {"DrainReserve", "RenderReserve", "LoopGate"}, "Review the logger headroom")
        drain, render, gate = (sum(map(int, values[n].split("+"))) for n in ("DrainReserve", "RenderReserve", "LoopGate"))
        require("return sp >= base && sp - base >= DrainReserve + reserve;" in text, "Review the logger headroom rule")
        finish = self.physical[FINISH]
        require(set(WRITERS) <= set(finish["callees"]), "Review the logger calls after the headroom check")
        above = max(self.frames[LOG], self.frames[OPEN_LINE]) + finish["frame"]
        for task, reserve in (("render", render), ("loop", STACKS["loop"] - gate + 16)):
            # A written line starts above this depth, so its total stays below the ordinary limit.
            peak = STACKS[task] - drain - reserve - above + self.logger
            require(peak <= ORDINARY[task], f"Direct log line on {task} reaches {peak} B")
        stored = finish["frame"] + max(self.physical_tail(c) for c in finish["callees"] if c not in WRITERS)
        # Only a task without its own line uses the immediate functions.
        skip = "::immediateLog(", "::immediateReadOpenFailure(", "::legacyFormat("

        def cost(n):
            others = [c for c in self.physical[n]["callees"] if c != FINISH and not any(s in c for s in skip)]
            return self.frames[n] + max(stored, *map(self.physical_tail, others))

        self.queued_open = cost(OPEN_LINE)
        return cost(LOG)

    def log_cost(self, caller):
        """A registered task formats in its static line, unless a format is unknown."""
        if self.text is None:
            return self.queued
        found = {s for address in re.findall(r"# ([0-9a-f]{8}) <", self.blocks[caller])
                 for s in [self.text(int(address, 16))] if s and s.endswith("\n")}
        self.formats[caller] |= found
        return self.queued if found and all(map(supported, found)) else self.legacy

    def settled(self, chain, extra):
        """End a recorded route at its log line when the caller's formats are all known."""
        if LOG in chain:
            i = chain.index(LOG)
            cost = self.log_cost(chain[i - 1])
            if cost == self.queued:
                return tuple(chain[:i + 1]), cost - self.frames[LOG]
        return tuple(chain), extra

    @cache
    def physical_tail(self, n):
        if n == OPEN_LINE:
            return self.queued_open
        if n in self.roots and n != OPEN:
            return self.roots[n]["returning"]["bytes"]
        row = self.physical[n]
        if row["shared_capsule"] is not None:
            return row["shared_capsule"]
        return row["frame"] + max((self.physical_tail(c) for c in row["callees"] if not c.startswith(FATAL)), default=0)

    @cache
    def tail(self, n, kern=False, gray=False):
        """Return the deepest chain from n, and what it uses beyond its frames."""
        if n in self.physical:
            return (n,), self.physical_tail(n) - self.frames.get(n, 0)
        if n.startswith(SORT):
            return (n,), 0
        if n in flash_driver.CALLS:
            return (n,), self.flash.tail(n)[0] - self.frames[n]
        require(n not in self.active, f"Recursive text route at {n}: {self.active}")
        kern, gray = kern or n == SD + "prewarm", gray or n == GRAY
        self.active.append(n)
        best = (n,), 0
        for child in sorted(self.children(n, kern, gray)):
            if child == LOG:
                chain, extra = (LOG,), self.log_cost(n) - self.frames[LOG]
            else:
                chain, extra = self.tail(child, kern, gray)
            route = (n, *chain), extra
            if self.cost(*route) > self.cost(*best):
                best = route
        self.active.pop()
        return best[0], best[1] + self.again(n)

    def cost(self, chain, extra=0):
        return sum(self.frames.get(n, 0) for n in chain) + extra

    def total(self, n):
        return self.cost(*self.tail(n))

    @staticmethod
    def in_memory(chain, extra):
        """End a recorded text route before the shaper or a font file. Picture files stay."""
        for i, n in enumerate(chain):
            if n.startswith(PICTURES):
                break
            if (n == SHAPER or n.startswith(FILES)) and any(c.startswith(TEXT) for c in chain[:i]):
                return tuple(chain[:i]), 0
        return tuple(chain), extra

    def deepen(self, chain, extra):
        """Replace the recorded ending where a text call has a deeper one."""
        if SHAPER in chain:
            # Recorded through its direct calls only, with a log line at its full cost.
            chain, extra = self.settled(chain, extra)
        if self.resident:
            chain, extra = self.in_memory(chain, extra)
        best = tuple(chain), extra
        for i, n in enumerate(chain):
            if n.startswith(TEXT) and n in self.frames:
                tail, more = self.tail(n, SD + "prewarm" in chain[:i], GRAY in chain[:i])
                route = (*chain[:i], *tail), more
                if self.cost(*route) > self.cost(*best):
                    best = route
        return best


def reader(elf):
    """Return the C string at an address of the loaded image, or None."""
    offset, = struct.unpack_from("<I", elf, 28)
    count, = struct.unpack_from("<H", elf, 44)
    loaded = [row for i in range(count) for row in [struct.unpack_from("<5I", elf, offset + 32*i)] if row[0] == 1]

    def text(address):
        for _, start, base, _, length in loaded:
            if base <= address < base + length:
                data = elf[start+address-base:start+length]
                try:
                    return data[:data.find(b"\0")].decode()
                except UnicodeDecodeError:
                    return None
    return text


def screens(walk, selected, simple, size):
    """Correct every recorded screen route. Keep the recorded value beside it."""
    rows = {}
    sources = [("inherited/" + k, r["task"], [f["name"] for f in r["frames"]], 0, r["total"]) for k, r in selected.items()]
    sources += [("screen/" + k, r["task"], r["chain"], r.get("terminal_extra", 0), r["total"]) for k, r in simple.items()]
    for name, task, chain, extra, total in sources:
        route, more = walk.deepen(chain, extra)
        if (route, more) == (tuple(chain), extra):
            continue
        deeper = size(route) + more
        if deeper > total:
            rows[name] = dict(task=task, recorded=total, total=deeper, chain=route, terminal_extra=more,
                              frames=[walk.frames.get(n, 0) for n in route])
    return rows
