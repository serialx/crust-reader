"""Follow the reader steps that no longer share one frame with a popup.

The section start, image probe, page load and page paint are siblings now.
A recorded route can name the old parent and the old child only. Insert the
new frames between them, and require each call in the linked image.
"""

EPUB = "<xp_ffi::app::epub::EpubSession>::"
SECTION = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::"
IMAGE = "xp_ffi::app::epub::section_owner::image::"
STATE = "<xp_layout::chapter::State>::"
PROBE = ("<xp_ffi::app::epub::section_owner::services::BuildServices as "
         "xp_layout::chapter::backend::ReaderServices>::probe_image")
BANDS = "<xp_ffi::app::epub::render_resources::renderer::bands::"

HELPERS = {
    EPUB + "render": ("book_initial_section", "book_open_page", "book_page_rendered", "book_refuse_page",
                      "book_save_position", "render_contents"),
    EPUB + "book_initial_section": ("book_open_section", "book_build_popup", "book_log_heap",
                                    "book_initial_position"),
}
HELPERS = {a: tuple(EPUB + b for b in names) for a, names in HELPERS.items()}
STEPS = ("resolve", "cache_path", "dimensions", "extract", "decoded_size")
HELPERS[PROBE] = tuple(IMAGE + n for n in (*STEPS, "locate", "extract_missing"))
HELPERS[IMAGE + "locate"] = HELPERS[IMAGE + "extract_missing"] = tuple(IMAGE + n for n in STEPS)
# The probe reports a failed image from its extraction step (image.rs).
LOG = "xp_ffi::app::epub::book_owner::log::"
HELPERS[IMAGE + "extract_missing"] += (LOG + "message",)
HELPERS[LOG + "message"] = (LOG + "with_bytes",)
# The call list has no tail jumps. edge() finds each of these in the disassembly.
TAILS = {(LOG + "message", LOG + "with_bytes"), (LOG + "with_bytes", LOG + "formatted")}
HELPERS[BANDS + "FrozenPage>::prepare"] = tuple(
    BANDS + n for n in ("FrozenBands>::drawable", "FrozenBands>::load_images", "FrozenPage>::prepare_body"))
HELPERS[BANDS + "FrozenPage>::prepare_body"] = tuple(
    BANDS + n for n in ("Status>::capture_page", "FrozenPage>::seal"))

# The parent returned before this step, so its frame is replaced.
SIBLINGS = {
    (STATE + "start", STATE + "call_image"): STATE + "image_element",
    (SECTION + "start", SECTION + "release_build"): SECTION + "begin",
    (SECTION + "start", SECTION + "fail_build"): SECTION + "begin",
}
RENDERER = "::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>"
PAGE_STEPS = tuple("xp_core::page::render::" + n + RENDERER for n in ("draw_ruby", "decorate", "border"))

# page_render.rs paint_visual() has two steps now. Only the second one paints.
PAINTER = "<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>::paint_"
VISUAL, GLYPHS = PAINTER + "visual", PAINTER + "glyphs"
TEXT = "<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct> as xp_core::page::render::Canvas>::text"
HELPERS[TEXT] = ("xp_core::textm::native::with_font_visual::<(), " + TEXT + "::{closure#0}>::{closure#0}",)
LOAD_FACE = "xp_ffi::font_sd::load_face"
READER = "::<xp_core::sdfont::io::Reader<xp_ffi::font_sd::Physical>>"
PARSE = "<xp_core::sdfont::parser::ParsedFont>::load" + READER
READ_CALLBACK = "xp_core::sdfont::parser::read" + READER
EXACT = "xp_core::sdfont::load::exact" + READER
READ_FILE = "<xp_core::sdfont::io::Files<xp_ffi::font_sd::Physical>>::read"
HELPERS[LOAD_FACE] = (PARSE,)
HELPERS[PARSE] = (EXACT,)

# HalStorage.cpp openFontFile() opens the card font without the SDK wrapper,
# because that wrapper prints its line at once.
FONT_FILE = "xp_native_sd_file_open"
WRAPPED = ["HalStorage::openFileForRead(char const*, char const*, HalFile&)",
           "SDCardManager::openFileForRead(char const*, char const*, FsFile&)"]
FONT_OPEN = "HalStorage::openFontFile(char const*, HalFile&)"

# With the native save wrapper gone, the mapper may inline the core save.
SAVE_POSITION = "xp_ffi::app::epub::progress_mapping::save::<xp_ffi::app::epub::progress_native::Native>"
SAVE_CORE = "xp_core::sync::mapping::save"
REVERSE_NEW = "<xp_core::sync::reverse::Reverse>::new"

# audit.py inserts this step before it resolves the decoder's older name.
DECODED = IMAGE + "decoded_size"
EXTRACT = IMAGE + "extract_missing"


def rebind(routes, by_name, edge, proof):
    def linked(a, b):
        return a in by_name and ((a, b) in TAILS or any(c["name"] == b for c in by_name[a]["calls"]))

    def path(a, b, seen=()):
        for helper in HELPERS.get(a, ()):
            if helper in seen or not linked(a, helper):
                continue
            if linked(helper, b):
                return [helper]
            rest = path(helper, b, (*seen, helper))
            if rest:
                return [helper, *rest]
        return None

    for label, route in routes.items():
        chain = route["segments"]
        if VISUAL not in by_name and GLYPHS in by_name:
            chain[:] = [n.replace(VISUAL, GLYPHS) for n in chain]
        i = 1
        while i < len(chain):
            a, b = chain[i - 1], chain[i]
            # The Reader trait removed the parser callback. Require the complete
            # linked path from load_face through the parser to the card read.
            if (a == LOAD_FACE and b == READ_CALLBACK and b not in by_name
                    and chain[i + 1:i + 2] == [READ_FILE]):
                via = path(a, READ_FILE)
                if via:
                    steps = [a, *via, READ_FILE]
                    proof.setdefault("font read", {})[label] = [edge(x, y) for x, y in zip(steps, steps[1:])]
                    chain[i:i + 1] = via
                    i += len(via)
                    continue
            if (a == SAVE_POSITION and chain[i:i + 2] == [SAVE_CORE, REVERSE_NEW]
                    and SAVE_CORE not in by_name and linked(a, REVERSE_NEW)):
                proof.setdefault("inlined progress save", {})[label] = edge(a, REVERSE_NEW)
                del chain[i]
                continue
            if a == FONT_FILE and chain[i:i + 2] == WRAPPED[:len(chain) - i] and linked(a, FONT_OPEN):
                # A few routes end at the wrapper.
                chain[i:i + 2] = [FONT_OPEN]
                proof.setdefault("font open", {})[label] = [edge(*step) for step in zip(chain[i - 1:], chain[i:i + 2])]
                i += 1
                continue
            sibling = SIBLINGS.get((a, b))
            if sibling in by_name and not linked(a, b):
                # Older caller names are resolved, with their own proof, later.
                found = [edge(chain[i - 2], sibling)] if chain[i - 2] in by_name else []
                chain[i - 1] = sibling
                if not linked(sibling, b):
                    middle = SECTION + "fail_build"
                    found += [edge(sibling, middle), edge(middle, b)]
                    chain.insert(i, middle)
                else:
                    found.append(edge(sibling, b))
            else:
                via = None if linked(a, b) else path(a, b)
                if not via:
                    i += 1
                    continue
                steps = [a, *via, b]
                found = [edge(x, y) for x, y in zip(steps, steps[1:])]
                chain[i:i] = via
            proof.setdefault("split frames", {}).setdefault(label, []).extend(found)
            i += 1
