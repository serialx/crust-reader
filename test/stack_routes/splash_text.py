"""Selected X3 splash recording paths. Keep SD metrics even on proof drift."""

import re
import sys
from hashlib import sha256
from pathlib import Path

from linked import ConfigError, require

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = Path(__file__).with_name("splash-text.sha256")
PORTRAIT = "xp_ffi::app::startup::splash::portrait"
RECORD = "xp_ffi::app::startup::splash::record"
DRAW = "xp_ffi::app::text_paint::draw"
RUN = "<xp_ffi::text_run::Run>::paint_styled"
PLAN = "xp_ui_plan_text"
FACE = "<xp_core::textm::native::DrawingFace as xp_core::textm::FontFace>::glyph"
GLYPH = "xp_ffi::font_registry::glyph"
SLOT = "xp_ffi::font_registry::glyph_slot"
METRIC = "xp_ffi::font_sd::metrics::glyph"


def check_sources(root=ROOT, manifest=MANIFEST):
    # boot/view.rs:40-77,110-134 emits clear, logo and three centered
    # TextHandles. scene.rs:77-95 defaults max_lines to zero. Neither the
    # wire loan nor draw.rs:131-144 changes anything but the translated rect.
    # list.rs:137-156 retries the same scene. ui_plan.rs:1568-1580 forwards
    # the command to splash.rs:80-139, which paints the logo separately.
    lines = [line.split() for line in manifest.read_text().splitlines()]
    require(all(len(row) == 2 for row in lines) and len({row[1] for row in lines}) == len(lines) == 15,
            "Incomplete splash text dependencies")
    for digest, path in lines:
        require(sha256((root / path).read_bytes()).hexdigest() == digest,
                f"Review splash zero-line recording: {path}")


def choose(paths, size, blocks, root=ROOT, manifest=MANIFEST):
    # A changed command or recorder restores wrapping IN ADDITION to
    # recording costs. Never fall back to the old keyboard bound alone.
    choices = dict(paths)
    try:
        check_sources(root, manifest)
        require(f"<{RECORD}>" in blocks.get(PORTRAIT, ""), "Review splash recorder initializer")
    except (ConfigError, OSError, UnicodeError) as error:
        print(f"Splash zero-line narrowing disabled: {error}", file=sys.stderr)
        disabled = str(error)
    else:
        del choices["wrapped"]
        disabled = None
    totals = {key: size(chain) + extra for key, (chain, extra) in choices.items()}
    winner = max(totals, key=totals.get)
    return choices[winner], dict(disabled=disabled, alternatives=totals, winner=winner)


def paint_paths(direct, blocks, traces, terminal, descend, files=True, release=False):
    def child(parent, start):
        matches = [n for n in direct[parent] if n.startswith(start)]
        require(len(matches) == 1, f"Missing or ambiguous splash edge {parent} -> {start}")
        return matches[0]

    # text_paint.rs:110-124 returns immediately after paint_styled. A live
    # plan takes text_run.rs:194-214, not the buffered draw_pixels branch.
    shape = child(PLAN, "xp_core::textm::native::with_shaping::")
    walk = child(shape, "xp_core::textm::draw::walk::")
    emit = child(walk, "xp_core::textm::draw::walk_glyphs::")
    base = (DRAW, RUN, PLAN, shape, walk)
    lookup = (GLYPH, "xp_ffi::font_registry::glyph_data", SLOT, METRIC)
    for chain in ((RECORD, *base, FACE), lookup, (emit, SLOT),
                  (METRIC, "heap_caps_malloc"), (METRIC, "xp_native_sd_file_read")):
        for a, b in zip(chain, chain[1:]):
            require(b in direct[a], f"Missing splash edge {a} -> {b}")

    # text_run.rs:357 supplies the provider (font_registry.rs:438-445).
    # DrawingFace::glyph calls slot 12 on NotResident (native.rs:685-704).
    initializers = [RUN, *(n for n in direct[RUN] if n.startswith("OUTLINED_FUNCTION_"))]
    require(any(f"<{GLYPH}>" in blocks[n] for n in initializers), "Missing splash provider glyph")
    require(re.search(r"\blw\s+a5,12\(a2\).*?\bjalr\s+a5\s*$", blocks[FACE], re.M | re.S)
            and len(traces[FACE]) == 1, "Review DrawingFace glyph dispatch")
    require("<xp_font_glyph_miss>" in blocks[RUN] and traces[emit], "Missing plan bitmap miss")
    require("<xp_ffi::text_run::prepare>" in blocks[RUN] and traces[shape], "Missing plan prepare")

    def extend(prefix, tail):
        require(tail, f"Missing screen continuation after {prefix}")
        chain, extra = tail
        return (*prefix, *chain), extra

    # Retain all paint_styled screen suffixes via their maximum, including
    # bitmap diagnostics and inflate. Also follow the plan's actual callbacks
    # and allocations. Width measurement need not leave the glyph resident.
    # list.rs:251 starts file metrics only after layout. font_registry.rs:
    # 195-221 can open a cold face both during lookup and at placement.
    metric = terminal(METRIC)
    require(metric and ("xp_native_sd_file_open" in metric[0]) == files, "Review SD metric open suffix")
    paths = {
        "wrapped": extend((), terminal(DRAW)),
        "styled": extend((DRAW,), terminal(RUN)),
        "run_init": extend((DRAW,), descend(child(DRAW, "<xp_ffi::text_run::Run>::new"))),
        "baseline": extend((DRAW, RUN), descend(child(RUN, "<xp_ffi::text_run::Run>::place"))),
        "prepare": extend(base[:-1], descend("xp_ffi::text_run::prepare")),
        "bitmap": extend((*base, emit), terminal("xp_font_glyph_miss")),
        "placement": extend((*base, emit), descend(child(emit, "<xp_ffi::ui_plan::Plan>::place"))),
        "lookup": extend((*base, FACE, GLYPH), terminal(child(GLYPH, "xp_font_lookup"))),
        "file_metrics": extend((*base, FACE, *lookup[:-1]), metric),
        "placement_metrics": extend((*base, emit, SLOT), metric),
        "metric_read": extend((*base, FACE, *lookup), terminal("xp_native_sd_file_read")),
        "metric_allocation": extend((*base, FACE, *lookup), terminal("heap_caps_malloc")),
    }
    if not files:
        del paths["metric_read"]
    elif release:
        # The maximum under paint_styled can hide this linked alternative
        # when glyph lookup opens a card font. Charge it independently.
        require("xp_shape_visual" in direct[shape], "Missing splash shaping edge")
        paths["indic"] = extend(base[:-1], terminal("xp_shape_visual"))
    return paths


def release_bounds(report, paths, size):
    """Reprice the same task prefixes with each checked recorder ending."""
    from budgets import condition, replay_route

    target = "xp_splash_replay"
    proof = report["splash_text"]
    bounds = {}
    for index, row in enumerate(report["routes"]):
        if target not in row["targets"]:
            continue
        # Match the JSON list consumed by report.py, including the direct
        # section-start slice. In the live walk the prefix is a tuple.
        name = replay_route(dict(row, prefix=list(row["prefix"])), target)
        if not name:
            continue
        value = row["targets"][target]
        tail = report["tails"][value["tail"]]["chain"]
        start = tail.index(RECORD) + 1
        require(tuple(tail[start:]) == paths[proof["winner"]][0], "Changed splash recorder continuation")
        prefix = (*row["prefix"], *tail[:start])
        group = bounds.setdefault("render/" + name, {})
        for key in proof["alternatives"]:
            chain, extra = paths[key]
            total = size(prefix + chain) + extra
            label = condition(chain)
            if label not in group or total > group[label]["total"]:
                group[label] = dict(total=total, row=index, path=key)
    return bounds
