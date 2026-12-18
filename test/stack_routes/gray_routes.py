"""Bound the X3 text placement additions using the linked render-task prefixes."""
import json
from functools import cache
from pathlib import Path

from graph_inventory import graph


def qualify(work, routes, functions, blocks, edge):
    prepare = "xp_ffi::page_render::gray::prepare"
    assert prepare in functions, "shipping X3 ELF lacks gray placement preparation"
    execute, = [n for n in functions if "render_resources::renderer::Call<" in n and n.endswith("Renderer>::execute")]
    start, = [n for n in functions if n.endswith(">>::prepare_gray")]
    replay, = [n for n in functions if n.endswith("GrayPlan>::replay")]
    render = "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"
    assert render in functions
    limits = json.loads((Path(__file__).parent / "data/rom.json").read_text())
    heap_caps = json.loads((Path(__file__).parent / "data/sleep-bounds.json").read_text())["functions"]
    limits.update({f["name"]: f["bound"] for f in heap_caps if "heap" in f["name"] or f["name"] in ("malloc", "free")})
    # Range panics are excluded for valid borrowed slice lengths.
    panic = {"core::panicking::panic_bounds_check", "core::slice::index::slice_index_fail", "__assert_func"}

    proof = {}
    inventory, callees, _, _ = graph(work)

    @cache
    def pure(name):
        if name in limits:
            return (limits[name], [name])
        row = inventory[name]
        targets = set(callees[name]) | {c["name"] for c in row["calls"]}
        if name == "tlsf_walk_pool":
            # multi_heap_get_info_impl supplies its nonnull walker.
            assert "<multi_heap_get_info_tlsf>" in blocks["multi_heap_get_info_impl"]
            targets -= {"indirect", "default_walker"}
            targets.add("multi_heap_get_info_tlsf")
        children = [pure(t) for t in targets if t not in panic]
        cost, path = max(children, default=(0, []))
        return (row["frame"] + cost, [name, *path])

    # Charge all existing selected suffixes of the same shared page renderer,
    # even image and SD miss paths that resident-only recording cannot take.
    suffixes = []
    capture = []
    replay_prefix = []
    for label, route in routes.items():
        if route["task"] != "render":
            continue
        frames = route["frames"]
        names = [f["name"] for f in frames]
        if render in names:
            suffixes.append((sum(f["frame"] for f in frames[names.index(render):]), label))
        if execute in names:
            i = names.index(execute)
            prefix = (sum(f["frame"] for f in frames[:i+1]), label)
            if any(n.endswith("Engine>::gray_pass") for n in names[:i]):
                replay_prefix.append(prefix)
            elif not any(n.endswith("Engine>::tiled") for n in names[:i]):
                capture.append(prefix)
    capture_prefix, capture_label = max(capture)
    replay_prefix, replay_label = max(replay_prefix)
    shared, shared_label = max(suffixes)
    record = "xp_ffi::page_render::direct::record"
    proof["links"] = [edge(execute, start), edge(start, prepare), edge(prepare, record),
                      edge(record, render), edge(execute, replay)]
    proof["shared"] = dict(route=shared_label, bytes=shared)
    replay_bytes, replay_path = pure(replay)
    # New successful glyph storage is inlined in the page text emitter or
    # called from it. Its independent bitmap lookup has no physical callbacks.
    parent = "<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>::paint_visual"
    emit, = [n for n in callees[parent] if any(c.endswith("GrayPlan>::add_packed") for c in callees[n])]
    proof["links"].append(edge(parent, emit))
    lookup = "<xp_core::glyph::source::BitmapSource>::resolve_record"
    glyph_cost, glyph_path = pure(lookup)
    entries = [n for n in callees[emit] if "GrayPlan>::add_" in n]
    assert len(entries) == 2
    capture_extra = max((sum(x["frame"] for x in r["frames"][names.index(render):names.index(parent)+1])
                         for r in routes.values() if r["task"] == "render" and
                         render in (names := [x["name"] for x in r["frames"]]) and parent in names), default=0)
    assert capture_extra
    if emit != parent:
        proof["links"].append(edge(parent, emit))
        capture_extra += functions[emit]["frame"]
    proof["links"].extend(edge(emit, entry) for entry in entries)
    capture_extra += functions[emit]["frame"] + max(pure(n)[0] for n in entries)
    # Resident forwards only family. The other callbacks set a miss flag or
    # return a null bidi workspace and never enter the ordinary cache owner.
    family = "xp_ffi::font_registry::family"
    resident_family = "xp_ffi::page_render::gray::family"
    family_cost, family_path = pure(family)
    capture_callback = functions[resident_family]["frame"] + family_cost
    proof["record"] = dict(emitter=emit, bytes=capture_extra + max(glyph_cost, capture_callback),
                           bitmap_path=glyph_path, resident_family=family_path)
    snap, snap_path = pure("xp_ffi::page_render::gray::snapshot")
    proof["prepare"] = dict(prefix=capture_label,
                            total=capture_prefix + functions[start]["frame"] + functions[prepare]["frame"] +
                            max(functions[record]["frame"] + max(shared, proof["record"]["bytes"]), snap), snapshot=snap_path)
    leaves = json.loads((work / "linked-epub-leaves.json").read_text())["leaves"]
    query = next(r["function"] for r in leaves if r["field"] == "render_physical_query")
    selectors = ("EspClass::getFreeHeap()", "EspClass::getMaxAllocHeap()")
    heap = []
    for fn in selectors:
        assert fn in blocks[query]
        n, chain = pure(fn)
        heap.append((functions[query]["frame"] + n, [query, *chain]))
    for signature, target in (("unsigned char, unsigned int", "malloc"), ("unsigned char, unsigned char*", "cfree")):
        thunk, = [n for n in functions if n.startswith("rustAppResources(") and n.endswith("::_FUN("+signature+")")]
        assert "<" + target + ">" in blocks[thunk]
        if target == "cfree":
            assert "<heap_caps_free>" in blocks[target]
            cost = functions[target]["frame"] + limits["heap_caps_free"]
        else:
            cost = limits[target]
        heap.append((functions[thunk]["frame"] + cost, [thunk, target]))
    n, chain = max(heap)
    proof["admission"] = dict(path=chain, total=capture_prefix + functions[start]["frame"] + n)
    proof["replay"] = dict(prefix=replay_label, path=replay_path, total=replay_prefix + replay_bytes)
    for k in ("prepare", "replay", "admission"):
        assert proof[k]["total"] <= 6656 - 800, (k, proof[k])
    (work / "gray-plan-routes.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("X3 gray placement stack:", proof["prepare"]["total"], "prepare,", proof["replay"]["total"], "replay")
