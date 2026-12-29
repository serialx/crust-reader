"""Linked sleep continuations after retirement of the native activity.

Keep the same physical leaf closures and the boot and pre-dispatch checks.
Follow every linked arm in the Rust owner, including monomorphized closures.
Charge fallback from the caller after the failed operation has returned.
"""
import json
import re

from graph_inventory import png_read_thunk


# The BMP reader and converter (xp-core/src/image/bmp.rs) and their HAL calls (xp-ffi/src/bitmap.rs, Bitmap.cpp).
HAL = "::<xp_ffi::bitmap::Hal>"
READER = "<xp_core::image::bmp::Reader>::"
BMP = ("xp_core::image::bmp::", "<xp_core::image::bmp::", "xp_ffi::bitmap::", "<xp_ffi::bitmap::", "xp_native_bitmap_")


def is_glue(name):
    return name.startswith("core::ptr::drop_glue::")


def steps(path, graph, dynamic, follow, witness):
    """Keep the costliest linked step to each next sleep function.

    A direct call and a call through one or more drop helpers can coexist.
    Price the actual edges, including any restored tail, before choosing.
    Glue itself is never an endpoint.
    """
    best = {}

    def cost(chain):
        step = chain[len(path) - 1:]
        return sum(witness(a, b) for a, b in zip(step, step[1:]))

    def visit(chain):
        last = chain[-1]
        for child in sorted(graph[last] | dynamic.get(last, set())):
            if child in chain:
                continue
            if is_glue(child):
                visit(chain + [child])
            elif follow(child):
                candidate = chain + [child]
                if child not in best or cost(candidate) > cost(best[child]):
                    best[child] = candidate

    visit(path)
    yield from best.values()


def branch(parts):
    # Glue is an inlining choice. Only the witness and its charge depend on it.
    return "/".join(shorten(n) for n in parts if not is_glue(n))


def check_cached_close(rows, close):
    """Global file-close coverage can be satisfied by a different caller."""
    endings = {
        close + "/entry",
        close + "/HalFile::close()/returning",
        close + "/HalFile::close()/fatal",
        "xp_native_sleep_png_drop/HalFile::operator=(HalFile&&)/returning",
        "xp_native_sleep_png_drop/HalFile::operator=(HalFile&&)/fatal",
        "xp_native_sleep_png_drop/operator delete(void*, unsigned int)/returning",
    }
    marker = "/<bands::Artwork>::cached/<card::File>::finish/"
    for family in ("overlay", "cover fails -> overlay"):
        found = {name.split(marker)[1] + "/" + kind
                 for name, kinds in rows.items() if name.startswith(family + "/") and marker in name
                 for kind in kinds}
        assert endings <= found, (family, marker, sorted(endings - found))


def measure(work, f, g, body, indirect, phys, entry, binding, filters, ptr, report, rows, edges, out, *,
            witness, gh_release=False):
    def one(part):
        if part in f:
            return part
        matches = [n for n in f if part in n]
        assert len(matches) == 1, (part, matches[:3])
        return matches[0]

    leaves = json.loads((work / "linked-epub-leaves.json").read_text())
    assert leaves["elf_sha256"] == phys["elf_sha256"]
    fields = {row["field"]: row for row in leaves["leaves"]}
    if gh_release:
        # SleepDisplay.cpp:63 is a debug-only log. Losing both its fatal
        # and returning continuations requires an actual empty callee.
        stub = "xp_native_sleep_log"
        assert stub in g[entry[-1]] and f[stub]["frame"] == 0
        assert re.fullmatch(r"[^\n]*\n\w+:\s+\w+\s+ret\s*", body[stub])
    # The compiler inlines some trait methods into a closure. Identify each
    # indirect file operation by its ABI offset in that caller, then resolve
    # the target from the linked XpEpubLeaves table, never by lambda number.
    dynamic = {}
    def bind(caller, target, reason, offset=None):
        if offset is not None:
            def selected(reg, lines):
                return any(re.search(r"\blw\s+" + reg + "," + str(offset) + r"\(", line) for line in lines)
            filters[caller, target] = selected
        binding(caller, target, reason)
        dynamic.setdefault(caller, set()).add(target)

    def file(caller, field):
        info = fields[field]
        bind(caller, info["function"], "XpEpubLeaves." + field, 4 * info["index"])

    for part, field in [
        ("card::Card as xp_ffi::app::sleep_art::files::Files>::open", "file_open_read"),
        ("card::Card as xp_ffi::app::sleep_art::artwork::Storage>::create", "file_open_write"),
        ("sleep_device::card::File>::finish", "file_close"),
        ("::show_moon::<xp_ffi::app::sleep_device::Device>", "file_write"),
        ("sleep_art::files::valid::<", "file_read"),
        ("sleep_art::cache::Paths>::make::<", "native_path_hash"),
    ]:
        file(one(part), field)
    # The compiler may inline Alpha::read into the closure of `layer` that reads the rows. Its call decides.
    index = 4 * fields["file_read"]["index"]
    alpha = [n for n in f if "sleep_art::bmp::Alpha<xp_ffi::app::sleep_device::card::File>>::read" in n] or [
        n for n in f if ">>::layer::{closure#" in n and "sleep_device" in n and indirect[n]
        and re.search(rf"\blw\s+\w+,{index}\(", body[n])]
    assert len(alpha) == 1, alpha
    file(alpha[0], "file_read")
    paper, = [n for n in f if n.startswith("xp_ffi::app::sleep_art::artwork::wallpaper::<")]
    layer, = [n for n in f if n.endswith(">>::layer") and "sleep_device" in n]
    cached_overlay = any("bands::overlay::identify" in n for n in f)
    if cached_overlay:
        # The shared identity leaf receives file_size in a0, then moves
        # it into the jalr register. Verify the load in *every* caller.
        identity = one("card::File as xp_ffi::app::sleep_art::artwork::Picture>::identity")
        slot = fields["file_size"]
        offset = 4 * slot["index"]
        callers = [n for n in g if identity in g[n]]
        assert paper in callers
        for n in callers:
            lines = body[n].splitlines()
            sites = [i for i, line in enumerate(lines) if f"<{identity}>" in line]
            assert sites and all(any(re.search(rf"\blw\s+a0,{offset}\(", line)
                                     for line in lines[max(i-5, 0):i]) for i in sites), n
        bind(identity, slot["function"], "XpEpubLeaves.file_size passed in a0")
        filters[identity, slot["function"]] = lambda reg, lines: any(
            re.search(rf"\bmv\s+{reg},a0$", line) for line in lines[-3:])
        file(one("card::Card as xp_ffi::app::sleep_art::artwork::Storage>::rename"), "path_rename")
        overlay = "xp_ffi::app::sleep_device::bands::overlay::"
        file(one(overlay + "identify"), "native_path_hash")
        for part in ("identify::{closure#0}", "compose"):
            file(one(overlay + part), "file_seek")
            file(one(overlay + part), "file_read")
        file(one("bands::Artwork>::cached"), "file_read")
        file(one("bands::Artwork>::convert"), "file_write")
    else:
        file(paper, "file_size")
        file(paper, "path_rename")
    file(layer, "file_seek")
    file(layer, "file_read")
    remove = one("card::Card as xp_ffi::app::sleep_art::artwork::Storage>::remove")
    file(remove, "path_remove")
    exists = one("card::Card as xp_ffi::app::sleep_art::artwork::Storage>::exists")
    resources = "rustAppResources(GfxRenderer&, MappedInputManager&)::resources"
    bind(exists, ptr(resources, 20), "XpAppResources.path_exists", 20)

    # Two private read callbacks have the same name. When readFile folds
    # into the overlay callback, resolve XpPngServices.read at offset four
    # from the install site and charge that callback's complete frame.
    read = "(anonymous namespace)::readFile(void*, unsigned long, unsigned char*, unsigned int)"
    name = "(anonymous namespace)::read(void*, unsigned long, unsigned char*, unsigned int)"
    thunk = "PNG Context input callback from PngToFramebufferConverter.cpp"
    if read in f:
        block = png_read_thunk(body[name], read)
    else:
        install = body[one("PngToFramebufferConverter::lendOverlay(")]
        if gh_release:
            # LTO disambiguates the two private read callbacks. Require the
            # installed clone, its 32 B frame and all three HAL calls below.
            name, = [n for n in f if n.startswith(name + " [clone .lto_priv.") and f"<{n}>" in install]
            assert f[name]["frame"] == 32
        address, = re.findall(
            r"\baddi\s+(?P<reg>\w+),[^\n]+ # ([0-9a-f]{8}) <" + re.escape(name)
            + r">\n[^\n]+\bsw\s+(?P=reg),4\(\w+\)", install)
        blocks = re.split(r"(?=[0-9a-f]{8} <\(anonymous namespace\)::read\(void\*)", body[name])
        block, = [b for b in blocks if b.startswith(address[1] + " <")]
    record, = [r for line in (work / "resolved-calls.jsonl").open()
               if (r := json.loads(line))["address"] == block.split()[0]]
    assert record["name"] == name
    if read in f:
        assert record["frame"] == 0
        targets = {read}
    else:
        assert all(call.get("target") for call in record["calls"])
        targets = {call["name"] for call in record["calls"]}
        assert targets == {"HalFile::position() const", "HalFile::seek(unsigned int)",
                           "HalFile::read(void*, unsigned int)"}, targets
    f[thunk], g[thunk], body[thunk] = record, targets, block
    for caller in ["xp_core::png::info::<xp_ffi::png::Services>", "<xp_core::png::Decoder>::input::<xp_ffi::png::Services>"]:
        bind(caller, thunk, "PngToFramebufferConverter::lendOverlay installs XpPngServices.read", 4)

    save = "xp_ffi::settings::save::save_sleep_state"
    ends = {"xp_xtc_owner_open", "xp_xtc_owner_generate", save,
            one("HomeCover>::load_cover"), one("HomeCover>::generate")}
    log = "logPrintf(char const*, char const*, char const*, ...)"
    physical = set(phys["roots"])
    overlay = "xp_ffi::png::overlay::draw" if "xp_ffi::png::overlay::draw" in f else "xp_png_overlay"
    special = {thunk, read, overlay, "xp_ffi::png::decode_rows", READER + "next_row" + HAL, READER + "parse" + HAL,
               "<xp_ffi::app::home_books::Xtc>::open", "xp_ffi::app::epub::book_owner::load::sleep_book_load"}
    for targets in dynamic.values():
        special.update(targets)
    def follow(n):
        return n in special or n in physical or n in ends or n.startswith((
            "xp_ui::boot::sleep::", "xp_native_sleep_", *BMP, "xp_core::png::info::",
            "<xp_core::png::Decoder>::", "xp_ffi::app::sleep_art::", "xp_ffi::app::sleep_device::",
            "xp_ffi::app::epub::book_owner::sleep::lookup::",
        )) or "xp_ffi::app::sleep_device::" in n

    def walk(path):
        last = path[-1]
        if last in physical or last in ends:
            yield path
            return
        if last in special or last.startswith("xp_ui::boot::sleep::"):
            yield path
        for chain in steps(path, g, dynamic, follow, witness):
            yield from walk(chain)

    # Use the same proof and charge for a state save during file selection
    # as for the pre-dispatch save. Retain the serialisation and I/O branches.
    pre = {n.split("/", 1)[1]: next(iter(r.values()))["chain"] for n, r in rows.items() if n.startswith("pre-dispatch/")}
    seen = set()
    def family(chain):
        if any(n.endswith(">>::draw_cover") for n in chain):
            return "cover drawn + overlay" if any(n.endswith(">>::overlay") for n in chain) else "cover"
        if any(n.endswith(">>::wallpaper") for n in chain):
            return "custom"
        if any(n.endswith(">>::overlay") or "bands::Artwork>::overlay" in n for n in chain):
            return "overlay"
        if any("book_owner::sleep::lookup" in n for n in chain):
            return "cover"
        return "entry"

    selected = {}
    for chain in walk(entry):
        seen.update(chain)
        key = family(chain)
        target = chain[-1]
        if target == save:
            for label, state in pre.items():
                report(key + "/" + label, chain + state[state.index(save)+1:])
            continue
        # Keep a separate measurement for every link path. Use function
        # names rather than instruction addresses as the stable identifiers.
        label = key + "/" + branch(chain[len(entry):])
        assert label not in selected or selected[label] == chain, (label, chain)
        selected[label] = chain
        if key == "custom" and target.startswith("HalStorage::openFileForRead") and paper in chain:
            report("cover -> custom/source open", chain)
        if key == "cover drawn + overlay" and target == log and READER + "next_row" + HAL in chain and any("bmp::Placed>::read" in n for n in chain):
            prefix = "gray cover regular BMP LSB and MSB image rows" if any("::cover_rows" in n for n in chain) else "regular BMP row"
            for failure in ("draw failure log", "1-bit allocation or read failure log"):
                label = key + "/" + prefix + " " + failure
                report(label, chain)

    for label, chain in selected.items():
        report(label, chain)
    assert ends <= seen, ends - seen
    assert set(dynamic) <= seen, set(dynamic) - seen
    assert {t for choices in dynamic.values() for t in choices} <= seen
    assert "cover -> custom/source open" in rows
    assert sum(n.endswith("draw failure log") for n in rows) == 2
    assert all(any(n.startswith(prefix + "/") for n in rows)
               for prefix in ("entry", "cover", "cover drawn + overlay", "overlay", "custom"))
    for label, row in list(rows.items()):
        for first, second in (("custom/", "cover -> custom/"), ("overlay/", "cover fails -> overlay/")):
            if label.startswith(first):
                rows[second + label[len(first):]] = row
    if cached_overlay:
        check_cached_close(rows, fields["file_close"]["function"])
    slots = {n: dict(frame=f[n]["frame"], address=f[n]["address"]) for n in (
        "xp_sleep_replay", "xp_sleep_paint", "xp_sleep_scene_feed", "xp_sleep_moon_feed",
        "xp_sleep_image_feed", "xp_sleep_image_plane")}
    out.write_text(json.dumps(dict(elf=phys["elf_sha256"], rows=rows, slots=slots, edges=edges), indent=2))
    print(len(rows), "Rust sleep branches")


def shorten(n):
    # Preserve the route key when Rust calls the internal entry directly.
    # The measured chain still names the actual linked frame.
    if n == "xp_ffi::png::overlay::draw":
        return "xp_png_overlay"
    for prefix in ("xp_ffi::app::sleep_device::", "xp_ui::boot::sleep::", "xp_ffi::app::sleep_art::"):
        n = n.replace(prefix, "")
    return n.replace("artwork::Artwork<card::Card, Scratch, bands::Output>", "Artwork")


def references(sleep, baseline, reserves):
    """Rebind inherited bitmap routes to the same physical failure call.

    The legacy switch has been replaced, so old switch and clone names cannot
    identify a branch. Retain the original limits on the matching row paths.
    Any new route starts at zero and gets the normal growth check.
    """
    assert set(sleep["slots"]) == {"xp_sleep_replay", "xp_sleep_paint", "xp_sleep_scene_feed",
                                   "xp_sleep_moon_feed", "xp_sleep_image_feed", "xp_sleep_image_plane"}
    rows = sleep["rows"]
    assert all(k in rows for k in baseline if k.startswith(("boot/", "pre-dispatch/")))
    roots = {r["root"] for kinds in rows.values() for r in kinds.values()}
    required = {"HalFile::read(void*, unsigned int)", "HalFile::write(unsigned char const*, unsigned int)",
                "HalFile::openNextFile()", "HalFile::fileSize64()",
                "HalFile::getName(char*, unsigned int)", "HalFile::modificationTime()",
                "HalStorage::openFileForRead(char const*, char const*, HalFile&)",
                "HalStorage::openFileForWrite(char const*, char const*, HalFile&)",
                "HalStorage::remove(char const*)", "HalStorage::rename(char const*, char const*)",
                "HalStorage::exists(char const*)", "xp_xtc_owner_open", "xp_xtc_owner_generate",
                "<xp_ffi::settings::State>::write", "xp_store_output_finish", READER + "parse" + HAL,
                "PNG Context input callback from PngToFramebufferConverter.cpp"}
    assert required <= roots, required - roots
    for name, kinds in rows.items():
        if name in baseline:
            continue
        baseline[name] = {kind: 0 for kind in kinds}
        fatal = kinds.get("fatal")
        if not fatal or not fatal["root"].startswith("logPrintf("):
            continue
        chain = fatal["chain"]
        if not any("bmp::Placed>::read" in n for n in chain) or READER + "next_row" + HAL not in chain:
            continue
        family = name.split("/")[0]
        if family in ("custom", "cover -> custom"):
            old = "image rows SleepActivity::renderScreenReadyBmp(HalFile&)"
        elif family == "cover":
            old = "image rows"
        elif family == "cover drawn + overlay" and any("::cover_rows" in n for n in chain):
            old = "gray cover regular BMP LSB and MSB image rows"
        else:
            old = "regular BMP row"
        baseline[name]["fatal"] = reserves[family + "/" + old + " draw failure log/fatal"]
