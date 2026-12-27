import json
import re
import shutil
import subprocess
import sys
from functools import cache
from pathlib import Path

sys.dont_write_bytecode = True
import argparse
import gzip
import hashlib

import compare_routes
from current import qualify as qualify_current
import linked
from inline_sites import Reader
import replay
import split_frames
from screen_stack import BASE as SCREEN_BASE
from overlay_rebind import dialog_lifetimes, rebind_overlays, rebind_dialog
from simple_screens import qualify as qualify_simple_screens
from dictionary_rebind import rebind, rebind_clip, rebind_html, rebind_lookup, rebind_plain, rebind_selection
from gray_routes import qualify as qualify_gray_routes
from plugin_bindings import bind_file_get, file_get_kind
from json_routes import bookmark_codec, clipping_page, file_operations

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"


class Config:
    def __init__(self, prefix):
        self.build_path = HERE.parents[1]
        self.data = {
            "linked": json.loads((DATA / "x3.json").read_text()),
            "toolchain": {"c3_prefix": prefix},
        }
        self.data["linked"]["env_arch"] = {"default": "c3"}

    def raw(self, key, default=None):
        section, option = key.split(".")
        return self.data[section].get(option, default)


if not __debug__:
    raise SystemExit("Run the audit with Python assertions enabled")
args = argparse.ArgumentParser(description="Audit the linked X3 default or gh_release ELF")
args.add_argument("--elf", required=True, type=Path)
args.add_argument("--gh-release", action="store_true", help="Check the linked gh_release code shapes")
args.add_argument("--baseline-without-gray-plan", action="store_true",
                  help="audit a reference ELF built before X3 placement replay")
args.add_argument("--out", required=True, type=Path)
args.add_argument("--tool-prefix", default="riscv32-esp-elf-")
args.add_argument("--screen-mode", choices=("release", "compare"), help="qualify FBF-3 on this image")
args.add_argument("--unit-base-audit", type=Path, help="audit output for the pinned 5caf54ee9 ELF")
options = args.parse_args()
if options.gh_release and (options.screen_mode == "compare" or options.baseline_without_gray_plan):
    args.error("--gh-release requires the shipping image")
side = "candidate"
elf = options.elf.resolve()
sys.path.insert(0, str(HERE.parents[1] / "scripts"))
from link_map import checked_map
try:
    linked.check_tools(options.tool_prefix)
    checked_map(options.elf, prefix=options.tool_prefix)
except (OSError, ValueError) as error:
    args.error(str(error))
out = options.out.resolve()
work = out / "stack" / side / "default"
work.mkdir(parents=True, exist_ok=True)
cfg = Config(options.tool_prefix)
for name, expected in {
    "routes-candidate.json": "2e80d63347eeb9d8f34e543ab460563cd57ded96ed50540db7e9eb18e7df77a8",
    "attestations-candidate.json": "ce3cb32b1e9a0f49bcaf842fddf025f19f4ca9977b6cc78f73da656d53a37342",
}.items():
    content = gzip.decompress((DATA / (name + ".gz")).read_bytes())
    assert hashlib.sha256(content).hexdigest() == expected
    (work / name).write_bytes(content)
source = work / "routes-candidate.json"
leaf_header = DATA / "leaf-offsets.h"
qr_index, = re.findall(r"^" + cfg.raw("linked.leaf_macro") + r"\(child_qr_encode, (\d+)\);", leaf_header.read_text(), re.M)
cfg.data["linked"].update(
    leaf_header=str(leaf_header),
    reserved_fields={int(qr_index): "child_qr_encode"},
    routes_source={"default": str(source)},
    attestations_source={"default": str(work / "attestations-candidate.json")},
)
candidate = work / "firmware.elf"
inspection_file = work / "inspection.json"
shutil.copy2(elf, candidate)
(out / "inline-summary.json").unlink(missing_ok=True)
locations = Reader(candidate, options.tool_prefix)
linked.inspect(cfg, "default", work)
inspection = json.loads(inspection_file.read_text())
leaves = linked.map_leaves(cfg, work, cfg.raw("linked.fields"))
calls = linked.resolved_calls(work)
by_name = {row["name"]: row for row in calls}
if "xp_ffi::font_runtime::screen::observe" in by_name:
    mode = "compare" if "xp_ffi::app::scene::simple::try_paint" in by_name else "release"
    if options.screen_mode and options.screen_mode != mode:
        args.error(f"expected --screen-mode {mode} for this FBF-3 ELF")
    options.screen_mode = mode
elif options.screen_mode or options.unit_base_audit:
    args.error("this ELF has no FBF-3 screen observer")
spec = json.loads(source.read_text())
font_old = "xp_core::font::loaded::ensure::<<xp_ffi::font_registry::Owner>::ensure::{closure#0}>"
font_new = "<xp_ffi::font_registry::Owner>::ensure"
error_name = "std::__throw_length_error(char const*)"
layout_name = "<xp_ui::reader_chrome::hits::Layout>::hit"
outline_route = "o5a-complete-child-input-1574-prologue"
proof = dict(elf_sha256=inspection["elf_sha256"], font={}, http={}, bookmark={})

tool = linked._prefix(cfg, "default") + "objdump"


dis = (work / "all-disassembly.txt").read_text()
blocks = {m[2]: m[0] for m in re.finditer(r"^([0-9a-f]+) <(.+)>:\n(?:[^\n]+\n)+", dis, re.M)}
@cache
def call_edge(caller, callee):
    function = by_name[caller]
    address = int(by_name[callee]["address"], 16)
    edge = next((e for e in function["calls"] if e["target"] and int(e["target"], 16) == address), None)
    if edge is None:
        tail = re.search(rf"^([0-9a-f]+):[^\n]*\b(?:j|jr)\s+(?:[^\n]*?# )?{address:x} <", blocks[caller], re.M)
        assert tail, (caller, callee)
        edge = dict(pc=tail[1], name=callee, target=hex(address), op="tail", frame=by_name[callee]["frame"])
    excerpt = next(line for line in blocks[caller].splitlines() if line.startswith(edge["pc"] + ":"))
    return dict(
        caller=caller,
        caller_address=function["address"],
        caller_frame=function["frame"],
        callee=edge,
        call_disassembly=excerpt,
    )


proof["file handles"] = {}
proof["inlined inflate"] = {}
inflate = (
    "miniz_oxide::inflate::core::decompress_with_limit::<miniz_oxide::inflate::core::tables::SmallTables>"
)
scratch_drop = "core::ptr::drop_glue::<xp_core::epub::cache::Scratch>"
vec_drop = "core::ptr::drop_glue::<alloc::vec::Vec<u8>>"
proof["scratch drop"] = {}


@cache
def free_tail(target):
    body = blocks[target]
    (tail,) = [line for line in body.splitlines() if "<heap_caps_free>" in line]
    assert "jr\t" in tail
    if by_name[target]["frame"] == 0:
        assert "sp," not in body and "(sp)" not in body
        assert "mv\ta0,a1" in body and "beqz\ta0," in body
    else:
        assert by_name[target]["frame"] == 16 and "addi\tsp,sp,16" in body
    return tail


@cache
def drop_edge(caller, symbol):
    address = int(by_name[symbol]["address"], 16)
    if any(c["target"] and int(c["target"], 16) == address for c in by_name[caller]["calls"]):
        return call_edge(caller, symbol)
    for line in blocks[caller].splitlines():
        if re.search(rf"\b(?:j|jr)\s+(?:[^#]*# )?{address:x} <", line):
            return dict(caller=caller, callee=dict(name=symbol), tail=line)


# Text::copy may share any Vec/RawVec destructor with an identical freeing
# body. Select the linked destination and independently verify the free tail.
vector_drops = [
    name for name in by_name
    if name.startswith(("core::ptr::drop_glue::<alloc::vec::Vec<", "<alloc::raw_vec::RawVec<"))
    and "<heap_caps_free>" in blocks[name]
]


# LLVM function merging keeps one name for identical drop glue. The TOC
# drop can carry the name of another three-vector drop with the same body.
toc_drop = "core::ptr::drop_glue::<xp_ffi::app::epub::book_owner::cache::Toc>"
if toc_drop not in by_name:
    for name, row in spec["routes"].items():
        steps = row["segments"]
        if toc_drop in steps:
            i = steps.index(toc_drop)
            caller = steps[i - 1]
            merged, = {e["name"] for e in by_name[caller]["calls"] if e["name"].startswith("core::ptr::drop_glue::<")}
            assert linked.outlined_tail(blocks[merged].split("\n", 1)[1]), merged
            proof.setdefault("merged TOC drop", {})[name] = call_edge(caller, merged)
            steps[i] = merged


if scratch_drop not in by_name:
    for name, row in spec["routes"].items():
        steps = row["segments"]
        if scratch_drop in steps:
            i = steps.index(scratch_drop)
            assert steps[i + 1] == "heap_caps_free"
            caller = steps[i - 1]
            body = blocks[caller].split("\n", 1)[1]
            tail = linked.outlined_tail(body)
            if tail:
                address, caller = tail
                assert by_name[caller]["address"] == address
                proof.setdefault("outlined drops", {})[name] = body
                steps.insert(i, caller)
                i += 1
            drop, = [symbol for symbol in vector_drops if drop_edge(caller, symbol)]
            proof["scratch drop"][name] = dict(
                incoming=drop_edge(caller, drop),
                tail=free_tail(drop),
                target_frame=by_name["heap_caps_free"]["frame"],
            )
            steps[i] = drop
compat_prewarm = "<xp_ffi::font_runtime::Compat as xp_core::font::runtime::SdFontCacheCompat>::prewarm"
sd_prewarm = "xp_ffi::font_sd::prewarm"
proof["sd prewarm"] = {}


def rebind_sd_prewarm(name, steps):
    if compat_prewarm in by_name or compat_prewarm not in steps:
        return
    i = steps.index(compat_prewarm)
    assert steps[i + 1] == "<xp_core::sdfont::pool::Cache>::prewarm_span"
    proof["sd prewarm"][name] = [call_edge(steps[i - 1], sd_prewarm), call_edge(sd_prewarm, steps[i + 1])]
    steps[i] = sd_prewarm


def rebind_dimensions(name, steps):
    original = "xp_ffi::page_render::images::dimensions"
    if original in by_name or original not in steps:
        return
    i = steps.index(original)
    if steps[i - 1] == split_frames.PROBE and split_frames.DECODED in by_name:
        path = [steps[i - 1], *(n for n in (split_frames.EXTRACT, split_frames.DECODED) if n in by_name)]
        proof.setdefault("split frames", {})[name] = [call_edge(*step) for step in zip(path, path[1:])]
        steps[i:i] = path[1:]
        i += len(path) - 1
    probe = "xp_ffi::page_render::images::decode::probe"
    # The viewer and book probe share the borrowed decoder. When the
    # wrapper inlines, still charge the complete path through that frame.
    context = "xp_ffi::page_render::images::decode::probe_context"
    if context in by_name and probe not in by_name:
        via = [context]
        if steps[i + 1] == "xp_gif::header" and any(c["name"] == "xp_gif_inspect" for c in by_name[context]["calls"]):
            via.append("xp_gif_inspect")
            if "xp_gif::inspect" in by_name:
                via.append("xp_gif::inspect")
        path = [steps[i - 1], *via, steps[i + 1]]
        proof.setdefault("inlined image dimensions", {})[name] = [call_edge(a, b) for a, b in zip(path, path[1:])]
        steps[i:i+1] = via
        return
    if steps[i + 1] == "xp_gif::header" and probe not in by_name:
        caller = steps[i - 1]
        if any(c["name"] == "xp_gif_inspect" for c in by_name[caller]["calls"]):
            via = ["xp_gif_inspect"]
            if "xp_gif::inspect" in by_name:
                via.append("xp_gif::inspect")
            path = [caller, *via, steps[i+1]]
            proof.setdefault("inlined image dimensions", {})[name] = [call_edge(a,b) for a,b in zip(path,path[1:])]
            steps[i:i+1] = via
            return
    if steps[i + 1] == "xp_png_dimensions":
        png = "xp_core::png::info::<xp_ffi::png::Input>"
        caller = probe if probe in by_name else steps[i - 1]
        if any(c["name"] == png for c in by_name[caller]["calls"]):
            steps[i + 1] = png
    if probe not in by_name:
        proof.setdefault("inlined image dimensions", {})[name] = [call_edge(steps[i - 1], steps[i + 1])]
        del steps[i]
        return
    proof.setdefault("inlined image dimensions", {})[name] = [
        call_edge(steps[i - 1], probe), call_edge(probe, steps[i + 1])
    ]
    steps[i] = probe


page_target = "xp_ffi::page_render::direct::paint_target"


def follow_page_target(chain):
    """The query of the native target ends before the page paint starts."""
    query = "xp_ffi::page_render::direct::paint_request_current"
    if page_target in by_name and query in chain:
        i = chain.index(query) + 1
        if i < len(chain) and chain[i] not in (page_target, "xp_native_render_target"):
            chain.insert(i, page_target)


def page_painter(steps, i):
    # The buffered Text Settings preview was the last C3 user of xp_page_paint.
    # Check the live predecessor even before rebinding the frozen route prefix.
    if steps[i] != "xp_page_paint" or steps[i] in by_name:
        return steps[i]
    if steps[i-2].startswith("DefinitionPayload::drawBody("):
        return page_target if page_target in by_name else "xp_ffi::page_render::direct::paint_request_current"
    assert steps[i-2].startswith("ClipSelectionActivity::rustResources(")
    return "xp_ffi::page_render::direct::record"


for name, row in spec["routes"].items():
    steps = row["segments"]
    follow_page_target(steps)
    rebind_sd_prewarm(name, steps)
    rebind_dimensions(name, steps)
    if inflate in steps and inflate not in by_name:
        i = steps.index(inflate)
        caller, callee = steps[i - 1], steps[i + 1]
        assert caller.endswith("::step_with_limit") and "::init_tree::" in callee
        exact = call_edge(caller, callee)
        exact["all_call_sites"] = [edge for edge in by_name[caller]["calls"] if edge["name"] == callee]
        proof["inlined inflate"][name] = exact
        del steps[i]

for name, row in spec["routes"].items():
    steps = row["segments"]
    for i, step in enumerate(steps):
        if "std::make_unique<HalFile::Impl, FsFile>" in step and step not in by_name:
            assert steps[i + 1] == "operator new(unsigned int)"
            proof["file handles"][name] = call_edge(steps[i - 1], steps[i + 1])
            del steps[i]
            break
    move = "HalFile::operator=(HalFile&&)"
    reset = (
        "std::__uniq_ptr_impl<HalFile::Impl, std::default_delete<HalFile::Impl> >::reset(HalFile::Impl*)"
    )
    if move in steps and reset in by_name:
        i = steps.index(move)
        if i + 1 < len(steps) and steps[i + 1].startswith("std::default_delete<HalFile::Impl>"):
            deleter = steps[i + 1]
            line = next(
                l
                for l in (work / "all-disassembly.txt")
                .read_text()
                .split("<" + reset + ">:\n", 1)[1]
                .split("\n\n", 1)[0]
                .splitlines()
                if "<" + deleter + ">" in l
            )
            assert by_name[reset]["frame"] == 0
            proof["file handles"][name] = dict(move=call_edge(move, reset), tail=line)
            steps.insert(i + 1, reset)
    if font_old in steps and font_old in by_name and steps[steps.index(font_old) - 1] not in by_name:
        # LLVM can inline Owner::ensure but keep the generic loaded::ensure.
        i = steps.index(font_old)
        assert steps[i-1].endswith("as xp_core::page::render::Canvas>::font")
        assert steps[i-2] == "xp_ffi::page_render::direct::paint"
        proof.setdefault("font canvas", {})[name] = linked.bind_loaded_font(
            steps, i, page_painter(steps, i-3), by_name, call_edge)
    if font_old in steps and font_old not in by_name:
        i = steps.index(font_old)
        caller, callee = steps[i - 1], steps[i + 1]
        if caller not in by_name:
            assert caller.endswith("as xp_core::page::render::Canvas>::font")
            assert steps[i-2] == "xp_ffi::page_render::direct::paint"
            caller = "xp_core::page::render::page::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>"
            render = "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"
            path = [page_painter(steps, i-3), render]
            if not any(e["name"] == font_new for e in by_name[render]["calls"]):
                path.append(caller)
            proof.setdefault("font canvas", {})[name] = [call_edge(a, b) for a, b in zip(path, path[1:])]
            steps[i-2:i] = path[1:]
            i = steps.index(font_old)
            caller = path[-1]
        assert by_name[font_new]["frame"] in (16, 32, 48)
        proof["font"][name] = [call_edge(caller, font_new), call_edge(font_new, callee)]
        steps[i] = font_new
    for i, (caller, callee) in enumerate(zip(steps, steps[1:])):
        if not name.startswith("http-") or "::_M_realloc_append<" not in caller or callee != error_name:
            continue
        direct = [edge for edge in by_name[caller]["calls"] if edge["name"] == callee]
        if direct:
            proof["http"][name] = [call_edge(caller, callee)]
        else:
            (helper,) = [
                edge
                for edge in by_name[caller]["calls"]
                if "::_M_check_len(" in edge["name"]
                and any(inner["name"] == callee for inner in by_name[edge["name"]]["calls"])
            ]
            assert helper["frame"] == 16, helper
            proof["http"][name] = [call_edge(caller, helper["name"]), call_edge(helper["name"], callee)]
            steps.insert(i + 1, helper["name"])
        break


def outline(folder, calls):
    layout = next(row for row in calls if row["name"] == layout_name)
    helper = layout["calls"][0]
    assert (
        layout["frame"] == 112 and helper["frame"] == 0 and helper["name"].startswith("OUTLINED_FUNCTION_")
    )
    dis = (folder / "all-disassembly.txt").read_text()

    def opcodes(address, symbol):
        body = dis.split(f"\n{address} <{symbol}>:\n", 1)[1].split("\n\n", 1)[0]
        return re.findall(r"^[a-f0-9]+:\s+([a-f0-9]+)\s+", body, flags=re.M)

    helper_ops = opcodes(helper["target"][2:], helper["name"])
    caller_ops = opcodes(layout["address"], layout_name)
    assert helper_ops[-1] == "8282" and caller_ops[0] == "7159"
    saves = helper_ops[:-1] + caller_ops[3 : 3 + (12 - len(helper_ops))]
    return dict(
        caller=layout, helper=helper, saves=saves, helper_opcodes=helper_ops, caller_start=caller_ops[:14]
    )


# Unit 8 rebindings are conditional on the actual emitted linkage.
before = json.loads((DATA / "bookmark-prologue.json").read_text())
after = outline(work, calls)
assert len(before["saves"]) == 11 and after["saves"] in (before["saves"], before["saves"] + ["c0ea"]), (before["saves"], after["saves"])
assert spec["routes"][outline_route]["segments"][-2:] == [layout_name, "OUTLINED_FUNCTION_21"]
spec["routes"][outline_route]["segments"][-1] = after["helper"]["name"]
proof["bookmark"] = dict(reference=before, checked=after)

# LLVM can renumber the list epilogue. Bind the actual call to the exact stock register restores.
list_steps = spec["routes"]["o5a-rebased-liststate-epilogue"]["segments"]
list_update = "<xp_ui::model::ListState>::update"
assert list_steps[-2:] == [list_update, "OUTLINED_FUNCTION_8"]
restore_ops = "40b6 4426 4496 4906 59f2 5a62 5ad2 5b42 5bb2 8282".split()
disassembly = (work / "all-disassembly.txt").read_text()
matches = []
for edge in by_name[list_update]["calls"]:
    if edge["frame"] != 0 or not edge["name"].startswith("OUTLINED_FUNCTION_"):
        continue
    symbol = f"\n{edge['target'][2:]} <{edge['name']}>:\n"
    body = disassembly.split(symbol, 1)[1].split("\n\n", 1)[0]
    if re.findall(r"^[a-f0-9]+:\s+([a-f0-9]+)\s+", body, flags=re.M) == restore_ops:
        matches.append(edge["name"])
list_steps[-1], = matches
proof["list epilogue"] = dict(link=call_edge(list_update, list_steps[-1]), opcodes=restore_ops)


canonical_attestations = Path(cfg.data["linked"]["attestations_source"]["default"])
attestations = rebind(spec, calls, canonical_attestations, work)
# The native plugin catalog is the recorded file GET owner. Once the Rust
# catalog replaces it, plugin_catalog_rebind follows its routes instead.
native_catalog = any(n.startswith("PluginCatalogActivity::") for n in by_name)
if native_catalog:
    bind_file_get(spec, by_name, work, attestations)
att = json.loads(attestations.read_text())

proof["teardown"] = {}
dtor = "core::ptr::drop_glue::<xp_ffi::app::epub::book_owner::BookCache>"
route = "session-teardown-cache-close"
steps = spec["routes"][route]["segments"]
if dtor not in by_name:
    i = steps.index(dtor)
    caller, target = steps[i - 1], steps[i + 1]

    block = (work / "all-disassembly.txt").read_text().split(f"<{caller}>:\n", 1)[1].split("\n\n", 1)[0]
    leaf = linked.declared_leaf(leaves, "file_close")
    offset = leaf["index"] * 4
    match = re.search(rf"([0-9a-f]+):.*lw\s+a1,{offset}\(a1\)\n([0-9a-f]+):.*jalr\s+a1", block)
    assert match, block
    assert leaf["function"] == target
    dealloc = call_edge(caller, "<alloc::raw_vec::RawVecInner>::deallocate")
    proof["teardown"]["session-teardown-cache-close"] = dict(
        caller=caller,
        caller_frame=by_name[caller]["frame"],
        callback_pc=match[2],
        only_target=leaf,
        deallocation=dealloc,
    )
    del steps[i]
    att["edges"].append(
        dict(
            caller=caller,
            callee=target,
            kind="linked callback table and field offset",
            source="RustEpubResources.cpp XpEpubLeaves file_close",
            mechanism=f"jalr at {match[2]} through sole shipping XpEpubLeaves field file_close at {offset}",
        )
    )
old_build = "core::ptr::drop_glue::<xp_ffi::app::epub::section_owner::driver::BuildOwner>"
new_build = "<xp_ffi::app::epub::section_owner::driver::BuildOwner as core::ops::drop::Drop>::drop"
items_stream = "<xp_ffi::app::epub::book_owner::items::Items>::stream"
reserved_stream = items_stream + "_reserved"
proof["build_drop"] = {}
input_close_edges = {}


def rebind_build_drop(steps):
    i = steps.index(old_build)
    selection = new_build if new_build in by_name else (
        "core::ptr::drop_glue::<core::option::Option<xp_ffi::app::epub::section_owner::driver::BuildOwner>>"
    )
    # LLVM can retain both Option wrappers between release_build and Drop::drop.
    option = "core::option::Option<xp_ffi::app::epub::section_owner::driver::BuildOwner>"
    drop = f"core::mem::drop::<{option}>"
    wrappers = []
    if drop in by_name and f"<{drop}>" in blocks[steps[i - 1]]:
        wrappers = [drop, f"core::ptr::drop_glue::<{option}>"]
        assert selection == new_build
    path = [steps[i - 1], *wrappers, selection]
    incoming = [call_edge(a, b) for a, b in zip(path, path[1:])]
    steps[i:i+1] = path[1:]
    i += len(wrappers)
    services = "core::ptr::drop_glue::<xp_ffi::app::epub::section_owner::services::BuildServices>"
    if steps[i + 1] != services or any(call["name"] == services for call in by_name[selection]["calls"]):
        return incoming + [call_edge(selection, steps[i + 1])]
    if selection != new_build:
        destroy = "<xp_ffi::app::epub::section_owner::services::BuildServices>::destroy"
        body = disassembly.split(f"<{selection}>:\n", 1)[1].split("\n\n", 1)[0]
        (jump,) = [line.strip() for line in body.splitlines() if re.search(r"\bjr?\s", line)
                   and line.endswith(f"<{destroy}>")]
        incoming.append(dict(caller=selection, tail=destroy, instruction=jump))
        i += 1
        steps.insert(i, destroy)
        selection = destroy
    # The linked destructor closes the input through the file_close leaf.
    input_drop = "<xp_ffi::app::epub::section_owner::input::Input as core::ops::drop::Drop>::drop"
    edge = call_edge(selection, input_drop)
    leaf = linked.declared_leaf(leaves, "file_close")
    offset = leaf["index"] * 4
    assert steps[i + 2] == leaf["function"]
    block = (work / "all-disassembly.txt").read_text().split(f"<{input_drop}>:\n", 1)[1].split("\n\n", 1)[0]
    hit = re.search(rf"([0-9a-f]+):[^\n]*lw\s+(\w+),{offset}\(\w+\)\n([0-9a-f]+):[^\n]*jalr\s+\2\b", block)
    assert hit, block
    input_close_edges[input_drop] = dict(caller=input_drop, callee=leaf["function"],
        kind="linked callback table and field offset", source="XpEpubLeaves.file_close",
        mechanism=f"lw at {hit[1]}, jalr at {hit[3]} through file_close offset {offset}")
    steps[i + 1] = input_drop
    return incoming + [edge, dict(instructions=hit[0], target=leaf)]


for name, row in spec["routes"].items():
    steps = row["segments"]
    if old_build in steps and old_build not in by_name:
        proof["build_drop"][name] = rebind_build_drop(steps)
proof["clippings"] = {}

for name, row in spec["routes"].items():
    steps = row["segments"]
    for i, (caller, callee) in enumerate(zip(steps, steps[1:])):
        if (
            callee.endswith((">>::save", ">>::unload"))
            and caller
            in (
                "xp_clippings_p18_finish_uploads",
                "xp_clippings_p18_prepare_sync",
                "xp_clippings_p18_unload",
            )
            and caller in by_name
            and not any(e["name"] == callee for e in by_name[caller]["calls"])
        ):
            (via,) = {
                c["name"]
                for c in by_name[caller]["calls"]
                if ">::update::" in c["name"]
                and any(e["name"] == callee for e in by_name[c["name"]]["calls"])
            }
            proof["clippings"][name] = [call_edge(caller, via), call_edge(via, callee)]
            steps.insert(i + 1, via)
            break


app = "<xp_ffi::app::App>"
helper = app + "::open_control_center"
proof["control_center"] = {}


def instruction_edge(caller, callee):
    body = blocks[caller]
    instructions = [line.strip() for line in body.splitlines() if f"<{callee}>" in line]
    assert instructions, (caller, callee)
    return dict(
        caller=caller,
        caller_frame=by_name[caller]["frame"],
        callee=callee,
        callee_frame=by_name[callee]["frame"],
        instructions=instructions,
    )


for label in (
    "d1-input-frontlight-create",
    "d1-input-frontlight-queue",
    "r3-create-text-allocate",
    "r3-create-owner-allocate",
    "s1-owner-create--o5a-return-reload-read-25",
    "s1-owner-create--web-delete-xp_clippings_p17_p18_delete_for_path-tail-1",
):
    chain = spec["routes"][label]["segments"]
    caller = app + ("::definition_input" if label.startswith("d1-") else "::activity_loop")
    i = chain.index(caller)
    proof["control_center"][label] = [
        instruction_edge(caller, helper),
        instruction_edge(helper, chain[i + 1]),
    ]
    chain.insert(i + 1, helper)
retired = spec["routes"].pop("d1-input-frontlight_present")
assert "frontlight_present" not in (cfg.build_path / "rust/crates/xp-ffi/src/app/definition.rs").read_text()
proof["control_center"]["d1-input-frontlight_present"] = dict(
    retired=retired, body=blocks[app + "::definition_input"]
)
attestations.write_text(json.dumps(att, indent=2) + "\n")
cfg.data["linked"]["attestations_source"]["default"] = str(attestations)

assert len(proof["font"]) in (0, 20) and len(proof["http"]) == 20
print(
    side,
    "font:",
    len(proof["font"]),
    "HTTP helper:",
    sum(len(edges) == 2 for edges in proof["http"].values()),
    "bookmark:",
    before["helper"]["name"],
    "->",
    after["helper"]["name"],
    flush=True,
)
routes_file = work / "routes-rebound.json"
routes_file.write_text(json.dumps(spec, indent=2) + ("\n" if source.read_bytes().endswith(b"\n") else ""))
(work / "rebind-proof.json").write_text(json.dumps(proof, indent=2) + "\n")
cfg.data["linked"]["routes_source"]["default"] = str(routes_file)
stable_definition = "<xp_ffi::app::stable_owner::StableOwner<xp_ffi::app::epub::children::definition_owned::DefinitionSession> as core::ops::drop::Drop>::drop"
definition_drop = "core::ptr::drop_glue::<xp_ffi::app::epub::children::definition_owned::DefinitionOwner>"
for original, checked, patch in (
    (source, routes_file, "x3-default.patch"),
    (canonical_attestations, work / "attestations-dictionary.json", "x3-default-attestations.patch"),
):
    result = subprocess.check_output(["patch", "-s", "-o", "-", str(original), str(HERE / patch)])
    # bind_file_get checks both linked downloads and the progress invoker.
    extra = b", std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >*"
    renames = {}
    for prefix in (b"CatalogActivity::downloadFile(", b"HttpDownloader::downloadToFile(") if native_catalog else ():
        current, = [n.encode() for n in by_name if n.startswith(prefix.decode()) and n.endswith(extra.decode() + ")")]
        renames[(current[:-len(extra)-1] + b")").decode()] = current.decode()
    expected = json.loads(result)
    # The compiler may fold BookCache's destructor.
    # Verify each altered edge before normalizing these two reference differences.
    if patch == "x3-default.patch":
        bookmark = expected["routes"][outline_route]["segments"]
        assert bookmark[-1] == before["helper"]["name"]
        bookmark[-1] = after["helper"]["name"]
        epilogue = expected["routes"]["o5a-rebased-liststate-epilogue"]["segments"]
        assert epilogue[-2:] == [list_update, "OUTLINED_FUNCTION_8"]
        epilogue[-1] = proof["list epilogue"]["link"]["callee"]["name"]
        if proof["teardown"]:
            expected["routes"][route]["segments"].remove(dtor)
        original_routes = json.loads(source.read_text())["routes"]
        for label, row in expected["routes"].items():
            chain = row["segments"]
            original = original_routes[label]["segments"]
            follow_page_target(chain)
            if label in proof.get("merged TOC drop", {}):
                chain[chain.index(toc_drop)] = proof["merged TOC drop"][label]["callee"]["name"]
            if not native_catalog and any(n.startswith("PluginCatalogActivity::downloadBook(") for n in chain):
                # bind_file_get did not run: keep the recorded closure, GET
                # and progress names that the patch renames.
                recorded = {file_get_kind(n): n for n in original if file_get_kind(n)}
                chain[:] = [recorded[file_get_kind(n)] if file_get_kind(n) else n for n in chain]
            if any(n.startswith("PluginCatalogActivity::downloadBook(") for n in chain):
                for i, n in enumerate(chain):
                    for old, new in renames.items():
                        chain[i] = chain[i].replace(old, new)
            if stable_definition in by_name and stable_definition in original and definition_drop in chain:
                i = chain.index(definition_drop)
                caller = chain[i - 1]
                target = stable_definition if f"<{stable_definition}>" in blocks[caller] else definition_drop
                proof.setdefault("folded definition drop", {})[label] = instruction_edge(caller, target)
                chain[i] = stable_definition
            if label in proof["build_drop"] and old_build in chain:
                assert rebind_build_drop(chain) == proof["build_drop"][label]
            if label in proof["font"] and font_old in chain:
                i = chain.index(font_old)
                if label in proof.get("font canvas", {}):
                    chain[i-2:i] = [e["callee"]["name"] for e in proof["font canvas"][label]]
                    i = chain.index(font_old)
                assert proof["font"][label] == [call_edge(chain[i - 1], font_new), call_edge(font_new, chain[i + 1])]
                chain[i] = font_new
            elif label in proof.get("font canvas", {}) and font_old in chain:
                # The last edge ends at loaded::ensure, already in the frozen chain.
                i = chain.index(font_old)
                chain[i-2:i] = [e["callee"]["name"] for e in proof["font canvas"][label][:-1]]
            if len(proof["http"].get(label, [])) == 2:
                linked.insert_vector_check(chain, proof["http"][label])
            if label in proof["clippings"]:
                first, second = proof["clippings"][label]
                i = chain.index(first["caller"])
                assert first["callee"]["name"] == second["caller"]
                assert chain[i + 1] == second["callee"]["name"]
                chain.insert(i + 1, second["caller"])
            rebind_sd_prewarm(label, chain)
            # The archived patch only renumbered these retired C++ lambdas.
            # Restore the fixture identity until the Rust routes replace them below.
            for i, step in enumerate(chain):
                if "registerRoutes()::{lambda()" in step:
                    assert "registerRoutes()::{lambda()" in original[i]
                    chain[i] = original[i]
            rebind_dimensions(label, chain)
            if inflate in by_name and inflate in original and inflate not in chain:
                i = original.index(inflate)
                caller, callee = original[i - 1], original[i + 1]
                proof["inlined inflate"][label] = [call_edge(caller, inflate)]
                chain.insert(chain.index(callee), inflate)
            canonical_drop = "core::ptr::drop_glue::<alloc::vec::Vec<u8>>"
            if canonical_drop in chain:
                i = chain.index(canonical_drop)
                target = scratch_drop if scratch_drop in original and scratch_drop in by_name else vec_drop
                if scratch_drop in original and scratch_drop not in by_name:
                    target = proof["scratch drop"][label]["incoming"]["callee"]["name"]
                if target != canonical_drop:
                    assert chain[i + 1] == "heap_caps_free"
                    if label in proof.get("outlined drops", {}):
                        chain.insert(i, proof["scratch drop"][label]["incoming"]["caller"])
                        i += 1
                    incoming = drop_edge(chain[i - 1], target)
                    assert incoming
                    proof["scratch drop"][label] = dict(
                        incoming=incoming, tail=free_tail(target), target_frame=by_name["heap_caps_free"]["frame"]
                    )
                    chain[i] = target
    else:
        actual = json.loads(checked.read_text())
        if stable_definition in by_name:
            for extra in [e for e in expected["edges"] if e["caller"] == definition_drop and e["kind"] == "current typed callback"]:
                assert any(e["caller"] == stable_definition and e["callee"] == extra["callee"] for e in actual["edges"])
                expected["edges"].remove(extra)
        if proof["teardown"]:
            edge = next(r for r in actual["edges"] if r["caller"] == proof["teardown"][route]["caller"]
                        and r["callee"] == proof["teardown"][route]["only_target"]["function"])
            actual["edges"].remove(edge)
        for table in (expected, actual):
            table["edges"] = [e for e in table["edges"] if "registerRoutes()::{lambda()" not in e["callee"]]
        if native_catalog:
            progress, = [n for n in by_name if n.startswith("std::_Function_handler<void (unsigned int, unsigned int), CatalogActivity::downloadFile(") and "#2}>::_M_invoke" in n]
            extra, = [e for e in actual["edges"] if e["callee"] == progress and e["caller"].startswith("(anonymous namespace)::progress(")]
            assert progress in json.loads((work / "file-get-bindings.json").read_text())["proof"]
            actual["edges"].remove(extra)
        assert expected == actual, patch
        continue
    assert expected == json.loads(checked.read_text()), patch
# The OTA HTTP bridge is rebound alongside the font GET in updates_rebind.
ota_path = ["<xp_ffi::app::updates::Screen>::install",
            "<xp_ffi::app::updates::Screen>::install_job", "xp_ota_install"]
proof["OTA install"] = [instruction_edge(a, b) for a, b in zip(ota_path, ota_path[1:])]

for label in proof.get("inlined image dimensions", {}):
    chain = spec["routes"][label]["segments"]
    png = "xp_core::png::info::<xp_ffi::png::Input>"
    if png in chain:
        i = chain.index(png)
        assert f"<{chain[i+1]}>" in blocks[chain[i-1]]
        assert re.search(r"jalr\s+s0", blocks[png])
        old = next(e for e in att["edges"] if e["caller"] == "xp_png_dimensions" and e["callee"] == chain[i+1])
        if not any(e["caller"] == png and e["callee"] == chain[i+1] for e in att["edges"]):
            att["edges"].append(dict(old, caller=png))
att["edges"].extend(input_close_edges.values())
# This qualification starts from the checked route table and only selects physical edges from this ELF.
for label, drop in proof.get("folded definition drop", {}).items():
    if drop["callee"] == definition_drop:
        chain = spec["routes"][label]["segments"]
        chain[chain.index(stable_definition)] = definition_drop
        payload = "<xp_ffi::app::epub::children::definition_owned::DefinitionOwner as core::ops::drop::Drop>::drop"
        if payload in by_name:
            proof.setdefault("owner payload", {})[label] = call_edge(definition_drop, payload)
            chain.insert(chain.index(definition_drop) + 1, payload)
        else:
            payload = definition_drop
        target = chain[chain.index(payload) + 1]
        old = next(e for e in att["edges"] if e["caller"] == stable_definition and e["callee"] == target)
        if not any(e["caller"] == payload and e["callee"] == target for e in att["edges"]):
            # DefinitionPhysical.payload_drop is its fourth physical callback.
            assert "XpDefinitionPayloadStorage*)" in target
            body = blocks[payload]
            load = re.search(r"lw\s+a1,12\(a0\)\n[^\n]+addi\s+a0,s0,\d+\n[^\n]+jalr\s+a1", body)
            assert load, body
            proof["definition payload destruction"] = load.group()
            att["edges"].append(dict(old, caller=payload))
# Keep the frozen route and attestation checks above independent of the new
# direct Rust calls. Bind every protected path to the linked owners below.
from protection_rebind import rebind_protection
rebind_protection(spec, by_name, blocks, att, proof, leaves)

import epub_book
epub_book.rebind(spec["routes"], by_name, leaves, att, blocks)

# The chapter passes its reserved scratch. Other callers enter the same owner with None.
if items_stream not in by_name:
    for label, row in spec["routes"].items():
        chain = row["segments"]
        if items_stream not in chain:
            continue
        i = chain.index(items_stream)
        chapter = chain[i - 2].endswith("ReaderSection>::start")
        first = i - 1
        if chapter:
            first = i - 2
            chapter_stream = "xp_ffi::app::epub::book_owner::queries::stream_chapter"
            if chapter_stream in by_name:
                chain[i - 1] = chapter_stream
            else:
                chain.pop(i - 1)
                i -= 1
        context = "<xp_ffi::app::epub::book_owner::package::document::Context>::call"
        if chain[i - 1].endswith("package::document::call") and context in by_name:
            chain.insert(i, context)
            i += 1
        chain[i] = reserved_stream
        last = i + 1
        archive = "<xp_ffi::app::epub::book_owner::zip::Archive>::stream_reserved"
        if chain[last] == "xp_core::book_io::zip_read::stream" and archive in by_name:
            chain.insert(last, archive)
            last += 1
        proof.setdefault("reserved inflate", {})[label] = [
            call_edge(chain[j], chain[j + 1]) for j in range(first, last)
        ]

# Allocation retries can keep the chapter operation inside a specialized closure.
chapter_start = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::start"
build_owner = "<xp_ffi::app::epub::section_owner::driver::BuildOwner>::"
chapter_steps = {
    build_owner + "load_css": "xp_ffi::app::epub::section_owner::book::CssStatus",
    build_owner + "allocate": "core::option::Option<xp_ffi::app::epub::section_owner::driver::BuildOwner>",
    "xp_ffi::app::epub::section_owner::book::toc": "core::result::Result<alloc::vec::Vec<xp_ffi::app::resources::Text>",
}
for label, row in spec["routes"].items():
    steps = row["segments"]
    if chapter_start not in steps:
        continue
    index = steps.index(chapter_start) + 1
    step = steps[index]
    if step not in chapter_steps:
        continue
    called = {edge["name"] for edge in by_name[chapter_start]["calls"]}
    if step in called:
        continue
    retries = [n for n in called if n.startswith("xp_ffi::app::epub::section_owner::retry_allocation::<" + chapter_steps[step])]
    if not retries:
        target = steps[index + 1]
        via = []
        if step.endswith("::book::toc"):
            target = steps[index + 2]
            via = ["xp_ffi::app::epub::book_owner::queries::chapter_toc", "<xp_ffi::app::epub::book_owner::BookCache>::toc"]
        closure, = (n for n in called if n.startswith(chapter_start + "::{closure")
                    and any(e["name"] == (via or [target])[0] for e in by_name[n]["calls"]))
        if via and target.endswith("book_owner::log::formatted") and f"<{target}>" not in blocks[via[-1]]:
            via += [target.removesuffix("formatted") + fn for fn in ("message", "with_bytes")]
        path = [chapter_start, closure, *via, target]
        proof.setdefault("chapter allocation retries", {})[label] = [call_edge(a,b) for a,b in zip(path,path[1:])]
        steps[index:index + (2 if via else 1)] = path[1:-1]
        continue
    retry, = retries
    target = step if step in by_name else steps[index + 1]
    via = [retry]
    nested = {edge["name"] for edge in by_name[retry]["calls"]}
    if step == "xp_ffi::app::epub::section_owner::book::toc" and target.endswith("book_owner::queries::toc"):
        # The typed chapter query can inline into the closure and call the cache directly.
        cache_read = "<xp_ffi::app::epub::book_owner::BookCache>::toc"
        closures = [n for n in nested if n.startswith(chapter_start + "::{closure") and
                    any(edge["name"] == cache_read for edge in by_name[n]["calls"])]
        if closures:
            closure, = closures
            path = [chapter_start, retry, closure, cache_read, steps[index + 2]]
            proof.setdefault("chapter allocation retries", {})[label] = [
                call_edge(a, b) for a, b in zip(path, path[1:])
            ]
            steps[index:index + 2] = [retry, closure, cache_read]
            continue
    services_allocate = "<xp_ffi::app::epub::section_owner::services::BuildServices>::allocate"
    if step == build_owner + "allocate" and services_allocate in nested and target == "heap_caps_malloc":
        via.append(services_allocate)
    elif target not in nested:
        closure, = (n for n in nested if n.startswith(chapter_start + "::{closure") and
                    any(edge["name"] == target for edge in by_name[n]["calls"]))
        via.append(closure)
    path = [chapter_start, *via, target]
    proof.setdefault("chapter allocation retries", {})[label] = [call_edge(a, b) for a, b in zip(path, path[1:])]
    steps[index:index + (step != target)] = via

# Typed shortage propagation changes the reader's page load call chain.
old_load = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::load_page"
typed_load = old_load + "_result"
render_load = "<xp_ffi::app::epub::EpubSession>::load_render_page"
toolbar_open = "<xp_ffi::app::epub::children::toolbar_owner::ToolbarSlot>::open"
for name, row in spec["routes"].items():
    steps = row["segments"]
    session = "<xp_ffi::app::epub::EpubSession>::"
    if session + "start_clip_selection" in steps and session + "start_clip_selection" not in by_name:
        i = steps.index(session + "start_clip_selection")
        assert steps[i - 1] == session + "open_dictionary_word_select"
        steps[i-1:i+1] = [session + "select_dictionary_word", session + "select_range"]
        proof.setdefault("selection", {})[name] = [call_edge(steps[j], steps[j+1]) for j in (i-2, i-1)]
    if old_load in steps and old_load not in by_name:
        i = steps.index(old_load)
        via = [typed_load]
        if steps[i - 1] == "<xp_ffi::app::epub::EpubSession>::render" and render_load in by_name:
            via.insert(0, render_load)
        path = [steps[i - 1], *via, steps[i + 1]]
        proof.setdefault("typed page load", {})[name] = [call_edge(a, b) for a, b in zip(path, path[1:])]
        steps[i:i + 1] = via
    if toolbar_open in steps and toolbar_open not in by_name:
        i = steps.index(toolbar_open)
        proof["inlined toolbar open"] = call_edge(steps[i - 1], steps[i + 1])
        steps.pop(i)

split_frames.rebind(spec["routes"], by_name, call_edge, proof)
simple_proof = qualify_simple_screens(spec["routes"], by_name, blocks, call_edge)
(work / "simple-screens.json").write_text(json.dumps(simple_proof, indent=2) + "\n")
# Some layouts keep Page::load out of line and fold its FileSlot wrapper into the section.
slot_load = "<xp_ffi::app::epub::book_owner::writer::io::FileSlot>::load_page"
page_load = "<xp_ffi::app::epub::page_owner::Page>::load"
if slot_load not in by_name and page_load in by_name:
    read_leaf = next(row for row in leaves if row["field"] == "file_read")
    offset = 4 * read_leaf["index"]
    reader = re.search(rf"lw\s+(\w+),{offset}\(\w+\)\n(?:[^\n]*\b(?:add|mv)\s+[^\n]*\n){{0,4}}[^\n]*\bjalr\s+\1\n", blocks[page_load])
    assert reader, "Page::load file_read table dispatch"
    att["edges"].append(dict(caller=page_load, callee=read_leaf["function"],
                             kind="linked callback table and field offset", source="FileSlot::read, XpEpubLeaves.file_read",
                             mechanism=reader[0]))
    for name, row in spec["routes"].items():
        steps = row["segments"]
        if slot_load not in steps:
            continue
        i = steps.index(slot_load)
        callee = steps[i+1]
        via = [page_load]
        if callee.endswith("::log::formatted"):
            via.append("xp_ffi::app::epub::page_owner::diagnostics::decode")
        path = [steps[i-1], *via]
        if callee != read_leaf["function"]:
            path.append(callee)
        proof.setdefault("page loading", {})[name] = [call_edge(a, b) for a, b in zip(path, path[1:])]
        steps[i:i+1] = via
attestations.write_text(json.dumps(att, indent=2) + "\n")
# miniz/src/inflate/core.rs:823. A different decoder can retain init_tree.
for label, row in spec["routes"].items():
    chain = row["segments"]
    if inflate in chain:
        i = chain.index(inflate) + 1
        if i < len(chain) and "::init_tree::" in chain[i] and not any(c["name"] == chain[i] for c in by_name[inflate]["calls"]):
            tree, = {c["name"] for c in by_name[inflate]["calls"] if "SmallTables as " in c["name"] and c["name"].endswith("HuffmanStorage>::build")}
            proof.setdefault("tree build", {})[label] = call_edge(inflate, tree)
            chain[i] = tree
# These monomorphizations can fold into their caller or a sibling closure.
text_read = "<xp_ffi::app::resources::Text>::read::<<xp_ffi::app::epub::book_owner::cache::Cursor>::text::{closure#0}>"
# Definition paints the borrowed rows or arena after the data loan returns.
definition_draw = "<xp_ffi::app::epub::children::definition_view::Drawing>::draw"
definition_body = definition_draw.removesuffix("draw") + "body"
body_leaf, = [e["callee"] for e in att["edges"] if e["caller"] == definition_draw
              and "XpDefinitionPayloadStorage const*, long, long, long, long" in e["callee"]]
assert body_leaf not in by_name
att["edges"] = [e for e in att["edges"] if e["callee"] != body_leaf]
for row in spec["routes"].values():
    chain = row["segments"]
    if body_leaf not in chain:
        continue
    i = chain.index(body_leaf)
    assert chain[i-1] == definition_draw and chain[i+1].startswith("DefinitionPayload::drawBody(")
    if "xp_page_paint" in chain:
        chain[i:chain.index("xp_page_paint")+1] = [
            definition_body, "<xp_ffi::app::epub::page_view::View>::paint",
            "xp_ffi::page_render::direct::paint_current",
            "xp_ffi::page_render::direct::paint_request_current"]
        follow_page_target(chain)
    elif "xp_native_draw_pixels" in chain:
        chain[i:chain.index("xp_native_draw_pixels")+1] = [
            definition_body, "xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw",
            "<xp_ffi::text_run::Run>::paint_styled"]
    else:
        assert i + 2 == len(chain)
        chain[i:] = [definition_body]

proof["folded_render"] = {}
for name, row in spec["routes"].items():
    steps = row["segments"]
    # LTO can fold ReaderSection::page_text into its session wrapper. Prove
    # the new caller and preserve the Vec reservation frame when it survives.
    page_text = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::page_text"
    if page_text in steps and page_text not in by_name:
        i = steps.index(page_text)
        wrapper = "<xp_ffi::app::epub::EpubSession>::page_text"
        proof["folded_render"].setdefault(name, []).append(call_edge(steps[i - 1], wrapper))
        steps[i] = wrapper
        reserve = "<alloc::vec::Vec<u8>>::try_reserve_exact"
        if steps[i + 1] == "<alloc::raw_vec::RawVecInner>::try_reserve_exact" and any(
                c["name"] == reserve for c in by_name[wrapper]["calls"]):
            steps.insert(i + 1, reserve)
    toc_query = "xp_ffi::app::epub::book_owner::queries::toc"
    toc_read = "<xp_ffi::app::epub::book_owner::BookCache>::toc"
    if toc_query in steps and toc_read in by_name:
        i = steps.index(toc_query)
        if steps[i+1:i+2] in ([text_read], ["<xp_ffi::app::epub::book_owner::cache::Cursor>::row"]):
            target = steps[i+1]
            if target == text_read and target not in by_name:
                # Cursor::text can fold into BookCache::toc while Cursor::string stays out of line.
                target = "<xp_ffi::app::epub::book_owner::cache::Cursor>::string"
            if not any(c["name"] == target for c in by_name[toc_query]["calls"]):
                proof["folded_render"].setdefault(name, []).extend(
                    [call_edge(toc_query, toc_read), call_edge(toc_read, target)]
                )
                steps.insert(i+1, toc_read)
    runner = "xp_ffi::app::epub::render_resources::renderer::run::<xp_ffi::app::epub::abi::XpEpubLeaves, xp_ffi::app::epub::render::RenderContext>"
    if runner not in by_name and runner in steps:
        i = steps.index(runner)
        caller, callee = steps[i - 1], steps[i + 1]
        assert caller == "<xp_ffi::app::epub::EpubSession>::render"
        contents = "<xp_ffi::app::epub::EpubSession>::book_contents"
        if contents not in by_name:
            contents = "<xp_ffi::app::epub::EpubSession>::render_contents"
        if contents in by_name and any(c["name"] == contents for c in by_name[caller]["calls"]) and any(
            c["name"] == callee for c in by_name[contents]["calls"]
        ):
            proof["folded_render"].setdefault(name, []).extend([call_edge(caller, contents), call_edge(contents, callee)])
            steps[i] = contents
        elif callee.endswith(("Engine>::command", "Engine>::tiled")) :
            # render_resources/renderer.rs:178-186 and bands.rs:344-399.
            prefix = "xp_ui::reader::render::prewarm::<" if callee.endswith("command") else "xp_ffi::app::epub::render_resources::renderer::bands::present::<"
            owner = contents if contents in by_name else caller
            via, = {c["name"] for c in by_name[owner]["calls"] if c["name"].startswith(prefix)}
            steps[i:i+1] = ([contents] if owner == contents else []) + [via]
        elif callee.startswith("core::ptr::drop_glue::<"):
            proof["folded_render"].setdefault(name, []).append(instruction_edge(caller, callee))
            steps.pop(i)
        else:
            helper = "xp_ui::reader::render::render"
            proof["folded_render"].setdefault(name, []).extend(
                [instruction_edge(caller, helper), instruction_edge(helper, callee)]
            )
            steps[i] = helper
    # The status painter specializes its destination closure for ordinary and frozen pages.
    for generic in ("paint_connected_status", "paint_status_title"):
        target = "<xp_ffi::app::epub::EpubSession>::" + generic
        if target in steps and target not in by_name:
            i = steps.index(target)
            caller = steps[i - 1]
            physical, = {c["name"] for c in by_name[caller]["calls"] if c["name"].startswith(target + "::<")}
            proof["folded_render"].setdefault(name, []).append(call_edge(caller, physical))
            steps[i] = physical
    paint = "xp_ffi::page_render::direct::paint"
    render = "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"
    if render in by_name and paint in steps:
        i = steps.index(paint)
        advance = "<xp_core::textm::native::Engine>::advance"
        if steps[i+1:i+2] == [advance] and not any(c["name"] == advance for c in by_name[render]["calls"]):
            canvas = "<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct> as xp_core::page::render::Canvas>::advance"
            tail = instruction_edge(canvas, advance)
            assert any(re.search(r"\bjr?\s", line) for line in tail["instructions"])
            proof["folded_render"].setdefault(name, []).append(tail)
            steps.insert(i+1, canvas)
        page = "xp_core::page::render::page::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>"
        if (i + 1 < len(steps) and page in by_name and any(c["name"] == page for c in by_name[render]["calls"])
                and any(c["name"] == steps[i+1] for c in by_name[page]["calls"])):
            proof["folded_render"].setdefault(name, []).append(call_edge(page, steps[i+1]))
            steps.insert(i+1, page)
        walk = page if page in by_name else render
        if i + 1 < len(steps) and steps[i+1] != page and not any(
                c["name"] == steps[i+1] for owner in (render, walk) for c in by_name[owner]["calls"]):
            # Ruby and decorations have their own frame below the page walk. Charge the largest.
            nested = [n for n in split_frames.PAGE_STEPS if n in by_name
                      and any(c["name"] == n for c in by_name[walk]["calls"])
                      and any(c["name"] == steps[i+1] for c in by_name[n]["calls"])]
            if nested:
                nested = max(nested, key=lambda n: by_name[n]["frame"])
                via = [walk, nested] if walk == page else [nested]
                proof.setdefault("split frames", {}).setdefault(name, []).extend(
                    call_edge(x, y) for x, y in zip([render, *via], [*via, steps[i+1]]))
                steps[i+1:i+1] = via
        if i + 1 < len(steps) and any(c["name"] == steps[i+1] for c in by_name[render]["calls"]):
            if paint not in by_name:
                proof["folded_render"].setdefault(name, []).extend([call_edge(page_painter(steps, i-1), render),
                                                                  call_edge(render, steps[i+1])])
                steps[i] = render
            else:
                proof["folded_render"].setdefault(name, []).extend([call_edge(paint, render), call_edge(render, steps[i+1])])
                steps.insert(i+1, render)
    text = "<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct> as xp_core::page::render::Canvas>::text::{closure#0}"
    emit = text + "::{closure#0}"
    if text in steps and text in by_name:
        i = steps.index(text)
        ordinary = text + "::{closure#1}"
        if ordinary in by_name and steps[i+1:i+2] == [emit]:
            assert any(c["name"] == "xp_ffi::page_render::direct::miss"
                       for c in by_name[ordinary]["calls"])
            proof["folded_render"].setdefault(name, []).extend(
                [call_edge(text, ordinary), instruction_edge(ordinary, steps[i+2])]
            )
            steps[i+1] = ordinary
        if steps[i+1:i+2] == [emit] and not any(c["name"] == emit for c in by_name[text]["calls"]):
            (via,) = {c["name"] for c in by_name[text]["calls"]
                      if c["name"].startswith("xp_core::textm::draw::walk::<") and
                      any(t["name"] == emit for t in by_name[c["name"]]["calls"])}
            proof["folded_render"].setdefault(name, []).extend([call_edge(text, via), call_edge(via, emit)])
            steps.insert(i+1, via)
    if text_read not in by_name and text_read in steps:
        i = steps.index(text_read)
        # Cursor::text is folded into toc. Cursor::string also reaches both
        # allocation leaves, so charge the deeper of the two physical paths.
        helper = "<xp_ffi::app::epub::book_owner::cache::Cursor>::string"
        target = steps[i+1]
        via = [helper]
        if target.endswith(">::try_reserve_exact") and f"<{target}>" not in blocks[helper]:
            via.append("<alloc::vec::Vec<u8>>::try_reserve_exact")
        path = [steps[i-1], *via, target]
        proof["folded_render"].setdefault(name, []).extend(call_edge(a,b) for a,b in zip(path,path[1:]))
        steps[i:i+1] = via
    clear_owner = "<xp_core::font::runtime::FontCacheOwner>::clear"
    release = "xp_ffi::font_runtime::presentation::release"
    if clear_owner in steps:
        i = steps.index(clear_owner)
        caller = steps[i - 1]
        if caller != "xp_ffi::font_runtime::release" and f"<{release}>" in blocks.get(caller, ""):
            sequence = [caller, release, "xp_ffi::font_runtime::release_now", clear_owner]
            proof["folded_render"].setdefault(name, []).extend(instruction_edge(a, b) for a, b in zip(sequence, sequence[1:]))
            steps[i:i] = sequence[1:-1]
        else:
            outer = "xp_ffi::font_runtime::release"
            inner = "xp_ffi::font_runtime::release_now"
            if f"<{inner}>" in blocks.get(outer, "") and (caller == outer or f"<{outer}>" in blocks.get(caller, "")):
                physical = ([outer] if caller != outer else []) + [inner]
                sequence = [caller, *physical, clear_owner]
                proof["folded_render"].setdefault(name, []).extend(instruction_edge(a, b) for a, b in zip(sequence, sequence[1:]))
                steps[i:i] = physical
    for i, (caller, callee) in enumerate(zip(steps, steps[1:])):
        if caller.startswith("GfxRenderer::drawGlyphRun(") and callee == "xp_native_draw_pixels":
            if caller not in by_name:
                # The resident image has no SDK glyph adapter. qualify_current
                # must replace the frozen route before linked.routes checks it.
                assert "xp_native_draw_pixels" not in by_name
                break
            positioned = [c["name"] for c in by_name[caller]["calls"]
                          if c["name"].startswith("GfxRenderer::drawPositionedGlyphRun(")]
            if positioned:
                (via,) = set(positioned)
                proof["folded_render"].setdefault(name, []).extend((call_edge(caller, via), call_edge(via, callee)))
                steps.insert(i + 1, via)
            break
    if name == "resource-prewarm_begin":
        begin = "<xp_ffi::app::epub::abi::XpEpubLeaves>::font_begin"
        if steps[-1] not in by_name:
            steps[-1] = "xp_ffi::font_runtime::begin"
        if f"<{begin}>" in blocks[steps[-2]]:
            proof["folded_render"].setdefault(name, []).extend(
                (instruction_edge(steps[-2], begin), call_edge(begin, steps[-1]))
            )
            steps.insert(-1, begin)
    image_reset = "xp_assets_image_reset"
    if steps[-1] == image_reset and image_reset not in by_name:
        owner = "<xp_core::assets::image::State>::release"
        edge = instruction_edge(steps[-2], owner)
        assert any(re.search(r"\bjr?\s+", line) for line in edge["instructions"])
        proof["folded_render"].setdefault(name, []).append(edge)
        steps[-1] = owner
    menu = "<xp_ffi::app::epub::EpubSession>::open_reader_menu"
    progress = "xp_ffi::app::epub::children::launch::menu_progress"
    if menu in steps and progress in by_name:
        i = steps.index(menu)
        if steps[i + 1:i + 2] in (["<xp_ffi::app::resources::Text>::assign_parts"], ["core::fmt::write"]):
            target = steps[i + 1]
            if not any(c["name"] == target for c in by_name[menu]["calls"]):
                via = [progress]
                if f"<{target}>" not in blocks[progress]:
                    via.append("<xp_ffi::app::epub::children::owned::Fixed<16> as core::fmt::Write>::write_fmt")
                proof["folded_render"].setdefault(name, []).extend(
                    instruction_edge(a, b) for a, b in zip([menu, *via], [*via, target]))
                steps[i + 1:i + 1] = via
    clipping_log = "<xp_ffi::app::clippings_native::Native as xp_ffi::app::clippings::io::Io>::log"
    if clipping_log in steps:
        i = steps.index(clipping_log)
        if steps[i-1].startswith("xp_ffi::app::bookmarks::export::write::<") and not any(
            c["name"] == clipping_log for c in by_name[steps[i-1]]["calls"]
        ):
            assert steps[i+1] == "xp_ffi::app::epub::book_owner::log::formatted"
            proof["folded_render"].setdefault(name, []).append(call_edge(steps[i-1], steps[i+1]))
            steps.pop(i)
    for i, step in enumerate(steps[1:-1], 1):
        if step not in by_name and step.endswith("::move_clipping_store::{closure#1}::{closure#0}>"):
            assert steps[i - 1] == "<xp_ffi::app::epub::EpubSession>::exit_owned"
            assert steps[i + 1].endswith(">::move_book")
            if steps[i + 1] not in by_name:
                steps[i + 1] += "_with_state"
            ops = [c["name"] for c in by_name[steps[i - 1]]["calls"] if ">::move_to_read_folder::" in c["name"] and "Operation<" in c["name"]]
            if ops:
                steps[i], = set(ops)
            else:
                proof["folded_render"].setdefault(name, []).append(call_edge(steps[i - 1], steps[i + 1]))
                steps.pop(i)
            break
    # Follow the physical implementation of these legacy route names.
    replacements = {
        "xp_ffi::app::epub::section_owner::text::words::<<xp_ffi::app::epub::section_owner::owner::ReaderSection>::page_text::{closure#1}::{closure#0}>": [],
        "<xp_ffi::app::epub::book_owner::zip::Archive>::enumerate::<<xp_ffi::app::epub::book_owner::css::files::Context>::dedup::{closure#1}>": [],
        "core::ptr::drop_glue::<core::option::Option<xp_ffi::app::epub::book_owner::inflate::Inflater>>": [
            "core::ptr::drop_glue::<xp_ffi::app::epub::book_owner::inflate::InflateStorage>"],
        "xp_ffi::page_render::images::dimensions": [],
        "xp_ffi::font_runtime::release": ["xp_ffi::font_runtime::presentation::release", "xp_ffi::font_runtime::release_now"],
        "HalClock::localTime(tm&) const": ["HalClock::localTime(tm&, bool) const"],
        "<xp_display::uc8253::Uc8253>::execute::<&xp_ffi::display::DisplayBus>": [
            "<xp_display::uc8253::Uc8253>::execute_home_source::<&xp_ffi::display::DisplayBus>"],
    }
    if steps[-1] == "<xp_ffi::app::epub::EpubSession>::has_clippings":
        replacements[steps[-1]] = ["<xp_ffi::app::epub::EpubSession>::clipping_count"]
    if steps[-1] == paint:
        replacements[paint] = [render]
    for pattern, replacement in replacements.items():
        if pattern in by_name or pattern not in steps:
            continue
        i = steps.index(pattern)
        if pattern.startswith("HalClock::") and "HalClock::cachedUtc(long long&, bool) const" in by_name and steps[i+1:i+2] == ["xp_hal_clock_read"]:
            replacement = replacement + ["HalClock::cachedUtc(long long&, bool) const"]
        path = steps[i-1:i] + replacement + steps[i+1:i+2]
        if pattern == paint:
            path[0] = page_painter(steps, i-1)
        proof["folded_render"].setdefault(name, []).extend(instruction_edge(a, b) for a, b in zip(path, path[1:]))
        steps[i:i+1] = replacement
# Extracted helpers retain the caller's stack frame while walking the same leaves.
session = "<xp_ffi::app::epub::EpubSession>::"
toolbar = "<xp_ffi::app::epub::children::owned::Toolbar>::"
# The JPEG draw callback now borrows its typed pipeline directly. Only
# retire the placement wrapper when the linked row call proves the edge.
if "xp_image_row" not in by_name:
    for label, route in spec["routes"].items():
        steps = route["segments"]
        if "xp_image_row" not in steps:
            continue
        i = steps.index("xp_image_row")
        assert steps[i - 1] == "xp_page_image_jpeg_row"
        assert steps[i + 1].startswith("<xp_core::image::Pipeline>::row::")
        proof.setdefault("typed JPEG rows", {})[label] = instruction_edge(steps[i - 1], steps[i + 1])
        del steps[i]
image_decode = "xp_ffi::page_render::images::decode::"
bitmap_codecs = {"xp_png_render", "xp_gif_frame"}
bus_type = "::<&xp_ffi::display::DisplayBus>"
uc8279 = "<xp_display::ultrachip::x3::Uc8279X3>::"
# The X3 UC8279d now writes full planes only through an installed band source.
# Preserve the buffered chain when auditing an older ELF.
plane = uc8279 + "plane" + bus_type
flipped = "xp_display::ultrachip::flipped" + bus_type
resident_execute = "xp_ffi::display::uc8279_x3::execute_source"
# x3.rs:82-83,259,289 and RustPanelDriver.cpp:556. The SDK now writes
# reversed bands directly through SPI, without the transaction callback.
for name, row in spec["routes"].items():
    steps = row["segments"]
    if not any(step.startswith(uc8279) for step in steps):
        continue
    i = steps.index("xp_display_execute")
    dispatch = ["xp_display_execute_source"]
    if resident_execute in by_name:
        dispatch.append(resident_execute)
    if flipped in steps:
        writer, = [n for n in by_name if n.startswith("freeink::X3BandTransfer::write(")]
        dispatch.extend([uc8279 + "start_bw" + bus_type, plane])
        reverse = "<&xp_ffi::display::DisplayBus as xp_display::Bus>::reverse_band"
        if reverse in by_name:
            dispatch.append(reverse)
        dispatch.extend(["freeink_x3_reverse_band", writer])
        end = steps.index(flipped) + 3
    else:
        dispatch.append(uc8279 + "finish_bw" + bus_type)
        end = i + 2
    steps[i:end] = dispatch
    proof.setdefault("UC8279d resident source", {})[name] = [
        instruction_edge(a, b) for a, b in zip(dispatch, dispatch[1:])]
# toolbar_view.rs keeps the scene layout in its own step, off the scene paint.
toolbar_step = "xp_ffi::app::epub::children::toolbar_view::record"
if toolbar_step not in by_name:
    toolbar_step = toolbar + "paint"
extracted = {
    "xp_display_execute": (
        "xp_ffi::display::uc8279_x3::execute" + bus_type,
        {uc8279 + name + bus_type for name in ("display", "finish")},
    ),
    uc8279 + "finish" + bus_type: (
        uc8279 + "plane" + bus_type, {"xp_display::ultrachip::flipped" + bus_type}
    ),
    image_decode + "render": (
        image_decode + "render_into", bitmap_codecs | {"xp_ffi::page_render::images::jpeg::render"}
    ),
    image_decode + "render_into": (image_decode + "render_bitmap", bitmap_codecs),
    toolbar + "render": (toolbar_step, {"xp_ui::list::view_rows", "<xp_ffi::app::epub::children::physical::Physical>::sample_theme"}),
    session + "loop_reader": (session + "loop_prewarm", {"xp_ffi::page_render::direct::paint_current"}),
    session + "draw_clipping_highlights": (session + "visit_highlights", {session + "find_clipping", session + "clipping_row", "<xp_ffi::app::epub::page_view::View>::word_font"}),
}
for name, row in spec["routes"].items():
    steps = row["segments"]
    for caller, (helper, callees) in extracted.items():
        if caller not in steps or helper not in by_name:
            continue
        i = steps.index(caller) + 1
        if i < len(steps) and steps[i] in callees and not any(c["name"] == steps[i] for c in by_name[caller]["calls"]):
            path = [caller, helper]
            if helper == image_decode + "render_into" and steps[i] in bitmap_codecs:
                path.append(image_decode + "render_bitmap")
            if helper == session + "visit_highlights" and steps[i].endswith(">::word_font") and f"<{steps[i]}>" not in blocks[helper]:
                path.append("<xp_ffi::app::epub::clipping::ClipPage>::rect")
                # When the compiler outlines both metric helpers, follow the
                # deeper call through the vertical offset and verify both paths.
                offset = "<xp_ffi::app::epub::page_view::View>::word_y_offset"
                font = "<xp_ffi::app::epub::clipping::ClipPage>::word_font"
                if f"<{offset}>" in blocks[path[-1]] and f"<{steps[i]}>" in blocks[offset]:
                    if f"<{font}>" in blocks[path[-1]]:
                        proof.setdefault("clipping font wrapper", {})[name] = [
                            instruction_edge(path[-1], font), instruction_edge(font, steps[i])]
                    path.append(offset)
                elif f"<{font}>" in blocks[path[-1]]:
                    path.append(font)
            path.append(steps[i])
            proof.setdefault("extracted reader functions", {}).setdefault(name, []).extend(
                instruction_edge(a, b) for a, b in zip(path, path[1:]))
            steps[i:i] = path[1:-1]
proof["dictionary requests"] = rebind_lookup(spec, leaves, by_name, att)
proof["plain definitions"] = rebind_plain(spec, by_name, att, instruction_edge, blocks)
proof["selection pages"] = rebind_selection(spec, by_name, instruction_edge,
                                           (leaves, blocks, call_edge) if options.gh_release else None)
proof["styled definitions"] = rebind_html(spec, leaves, by_name, att, work, blocks)
proof["selection child"] = rebind_clip(spec, leaves, by_name, att, work)
import web_session
proof["web"] = web_session.rebind(work, spec, by_name, blocks, att)
rebind_overlays(spec, by_name, blocks, att, attestations, proof, instruction_edge, locations)
slot_drop = "<xp_ffi::app::epub::section_owner::SectionSlot as core::ops::drop::Drop>::drop"
section_close = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::close"
if slot_drop not in by_name:
    for name, row in spec["routes"].items():
        steps = row["segments"]
        if slot_drop in steps:
            i = steps.index(slot_drop)
            proof["folded_render"].setdefault(name, []).extend([
                instruction_edge(steps[i-1], section_close), instruction_edge(section_close, steps[i+1])
            ])
            steps[i] = section_close
rebind_dialog(spec, by_name, blocks, att, attestations, proof, instruction_edge)
dialog_lifetimes(spec["routes"], blocks, proof, call_edge)
if "xp_store_output_finish" in by_name:
    proof["file operations"] = file_operations(spec, instruction_edge, by_name, blocks, att["edges"])
    writer, = [n for n in by_name if n.startswith("PersistableStoreBase::writeDocToFile(")]
    for label, route in spec["routes"].items():
        chain = route["segments"]
        for i, step in enumerate(chain):
            if step.startswith("PersistableStoreBase::writeDocToFile("):
                if chain[i-1] not in by_name:
                    chain[i-1] = chain[i-1].removesuffix(" [clone .isra.0]")
                proof.setdefault("persistent write", {})[label] = [
                    instruction_edge(chain[i - 1], writer), instruction_edge(writer, chain[i + 1])]
                chain[i] = writer
proof["bookmark JSON"] = bookmark_codec(spec, by_name, instruction_edge)
proof["clipping page JSON"] = clipping_page(spec, by_name, blocks, att["edges"], instruction_edge,
                                           call_edge if options.gh_release else None)
# The frozen touch-feedback target named the retired sleep lambda. Verify
# DefinitionSession::input loads Runtime.touch_feedback from the linked slot.
feedback_route = spec["routes"]["d1-input-touch_feedback"]["segments"]
feedback_input = "<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::input"
feedback_slot = "(anonymous namespace)::appRuntime()::{lambda(unsigned char)#3}::_FUN(unsigned char)"
runtime_symbol, = [line for line in (work / "symbols.txt").read_text().splitlines()
                   if line.endswith(" (anonymous namespace)::appRuntime()::runtime")]
runtime_address = int(runtime_symbol.split()[0], 16)
assert linked._elf_words(candidate.read_bytes(), runtime_address + 72, 1) == [int(by_name[feedback_slot]["address"], 16)]
feedback_call = re.search(r"lw\s+(\w+),72\(\w+\)\n[^\n]*\bli\s+a0,0\n[^\n]*\bjalr\s+\1\b", blocks[feedback_input])
assert feedback_call
proof["Definition touch feedback"] = [instruction_edge(feedback_route[-2], feedback_input), feedback_call[0]]
feedback_edge, = [e for e in att["edges"] if e["caller"] == feedback_route[-2] and e["callee"] == feedback_route[-1]]
feedback_edge.update(caller=feedback_input, callee=feedback_slot,
                     source="rust/crates/xp-ffi/src/app/epub/children/definition_input.rs:154",
                     mechanism=feedback_call[0])
feedback_route[-1:] = [feedback_input, feedback_slot]

# Removing settings_save shifted the no-argument lambdas. Resolve the three
# frozen names by their shipping slots before matching any route or edge.
epub_ports = {}
for ordinal, field in [(4, "input_sources"), (10, "popup_open"), (19, "child_wait_paint")]:
    frozen = f"rustEpubResources(GfxRenderer&, MappedInputManager&)::{{lambda()#{ordinal}}}::_FUN()"
    leaf, = [entry for entry in leaves if entry["field"] == field]
    epub_ports[frozen] = leaf["function"]
    proof.setdefault("EPUB settings port retirement", {})[frozen] = leaf
# Help now uses the same Rust text engine as ordinary list text.
help_leaf = "rustEpubResources(GfxRenderer&, MappedInputManager&)::{lambda(XpUiRect, XpAppText)#2}::_FUN(XpUiRect, XpAppText)"
att["edges"] = [e for e in att["edges"] if e["callee"] != help_leaf]
for route in spec["routes"].values():
    chain = route["segments"]
    if help_leaf not in chain:
        continue
    start = chain.index(help_leaf) - 1
    assert chain[start].endswith("::paint_special")
    help_paint = "xp_ffi::app::epub::children::list::paint_help"
    if "xp_native_draw_pixels" in chain:
        chain[start:chain.index("xp_native_draw_pixels") + 1] = [
            help_paint, "xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw",
            "<xp_ffi::text_run::Run>::paint_styled"]
    else:
        # Charge the truncation probe as well as the direct width calls.
        chain[start:chain.index("xp_native_width")] = [
            help_paint, help_paint + "::{closure#0}", "<xp_ffi::app::abi::Resources>::text_width"]
qr_modules = "<xp_ffi::app::epub::children::qr::Drawing>::modules"
qr_encode = "xp_ffi::app::qr::fill"
qr_allocator = "rustAppResources(GfxRenderer&, MappedInputManager&)::{lambda(unsigned char, unsigned int)#1}::_FUN(unsigned char, unsigned int)"
qr_grid = "<xp_core::assets::qr::Grid>::"
qr_core = "xp_core::assets::qr::"
# Version::encode and pack are inlined into app::qr::fill. Keep each
# original route, including parity multiplication and the two alpha scans.
qr_paths = {
    "owned-qr-encoder-INHERITED-EXCEPTION": [],
    "owned-qr-encode": [qr_core + "multiply"],
    "owned-qr-encode-finder": [qr_grid + "target", qr_grid + "fixed"],
    "owned-qr-encode-format": [qr_grid + "format", qr_grid + "fixed"],
    "owned-qr-encode-mask": [qr_grid + "mask", qr_core + "bit"],
    "owned-qr-encode-append": [qr_core + "pack::{closure#0}"],
    "owned-qr-encode-mode": [qr_core + "alpha"],
    "owned-qr-encode-alphanumeric": [qr_core + "alpha"],
    "owned-qr-scratch-sizes": ["<xp_core::assets::qr::Version>::scratch"],
}
# The mode scan may call the shared classifier. The packing loop still
# calls alpha directly, so testing only the direct edge misses this frame.
if any(edge["name"] == qr_core + "byte_mode" for edge in by_name[qr_encode]["calls"]):
    qr_paths["owned-qr-encode-mode"].insert(0, qr_core + "byte_mode")
proof["QR encoder"] = dict()
for label, route in spec["routes"].items():
    chain = route["segments"]
    if not label.startswith("owned-qr-") or not any(n.startswith("QrUtils::drawQrBytes(") for n in chain):
        continue
    start = chain.index("<xp_ffi::app::epub::children::qr::Drawing>::paint") + 1
    path = [qr_modules]
    if label != "owned-qr-bitmap-allocation":
        path.append(qr_encode)
    if label.endswith("-allocation"):
        path += [qr_allocator] + chain[chain.index("malloc"):]
    elif "-oom-log" in label:
        path.append("xp_qr_scratch_failure" if "scratch" in label else "xp_qr_bitmap_failure")
        log = next(i for i, name in enumerate(chain) if name.startswith("logPrintf("))
        path += chain[log:]
    else:
        path += qr_paths[label]
    chain[start:] = path
    proof["QR encoder"][label] = path
for caller, source_line in ((qr_modules, "epub/children/qr.rs:32"), (qr_encode, "qr.rs:31")):
    att["edges"].append(dict(caller=caller, callee=qr_allocator, kind="typed callback",
                             source="rust/crates/xp-ffi/src/app/" + source_line))
for route in spec["routes"].values():
    route["segments"] = [epub_ports.get(step, step) for step in route["segments"]]
for edge in att["edges"]:
    for key in ("caller", "callee"):
        if edge[key] in epub_ports:
            edge[key] = epub_ports[edge[key]]

# Keep the historical end route names. Rust samples the same theme as the
# menu before writing into the owner's command array.
end_theme = "<xp_ffi::app::epub::children::physical::Physical>::sample_theme"
end_paint = "<xp_ffi::app::epub::children::end::EndRows>::paint"
for name, route in spec["routes"].items():
    if not name.startswith("native-endofbook-theme-"):
        continue
    chain = route["segments"]
    menu = spec["routes"][name.replace("native-endofbook-", "owned-menu-")]["segments"]
    start = chain.index(session + "render")
    path = [session + "render", session + "present_end", end_theme]
    # Sharing the painter with XTC can leave one extra frame before the
    # theme sample. Charge it only when the actual call is present.
    if any(c["name"] == end_paint for c in by_name[path[1]]["calls"]):
        path.insert(2, end_paint)
    proof.setdefault("end view", {})[name] = [instruction_edge(a, b) for a, b in zip(path, path[1:])]
    chain[start:] = path[:-1] + menu[menu.index(end_theme):]
split_frames.rebind(spec["routes"], by_name, call_edge, proof)
opds_input = qualify_current(spec, by_name, blocks, att, work, proof, call_edge if options.gh_release else None)
# Dialogs now draw directly from the call-scoped footer labels.
footer = "DialogActivity::footer(XpUiRect, XpAppText const*) const"
for label, row in spec["routes"].items():
    chain = row["segments"]
    if footer in chain:
        i = chain.index(footer)
        assert chain[i - 1] == "xp_dialog_footer"
        proof.setdefault("direct footer", {})[label] = instruction_edge(chain[i - 1], chain[i + 1])
        del chain[i]
# The same bookmark rename reaches the typed keyboard shell. Keep the
# frozen route IDs and budgets. Follow its fallible allocations, static
# mutex, error log and cleanup instead of the old string and wrapper calls.
routes = spec["routes"]
keyboard = "xp_ffi::app::keyboard::"
launch = keyboard + "launch"
create = keyboard + "create"
hardware = "xp_keyboard_launch"
# Empty when the compiler inlines the allocation. linked.routes checks each direct call.
make = [n for n in by_name if n.endswith("makeUniqueNoThrow<KeyboardHardware>()")]
assert len(make) <= 1
assert not any(n.startswith("(anonymous namespace)::createKeyboard(") for n in by_name)
error = "<xp_ffi::app::keyboard::NativeHost as xp_ui::keyboard::owner::Host>::error"
log, = [slot for slot in leaves if slot["field"] == "log"]
offset = log["index"] * 4
load = re.search(rf"lw\s+(\w+),{offset}\(\w+\).*?jalr\s+\1\b", blocks[error], re.S)
assert load
att["edges"].append(dict(caller=error, callee=log["function"], kind="keyboard allocation log",
                         source="rust/crates/xp-ffi/src/app/keyboard.rs:332"))
proof["keyboard log"] = dict(slot=log, instructions=load[0])
base = "o5a-keyboard-construction-"
old = routes[base + "1"]["segments"]
proof["keyboard launch"] = [instruction_edge(a, b) for a, b in
                            ((opds_input[-1], launch), (launch, create))]
prefix = old[:old.index(launch)+1] + [create]
physical = prefix + [hardware, *make]
mutex = physical + ["xQueueCreateMutexStatic"]
heap = routes["r3-create-owner-allocate"]["segments"]
heap = heap[heap.index("heap_caps_malloc"):]
text = "<xp_ffi::app::resources::Text>::"
copy_path = [text + s for s in ("copy", "assign", "assign_parts")]
copy_path += ["<alloc::vec::Vec<u8>>::try_reserve_exact", "<alloc::raw_vec::RawVecInner>::try_reserve_exact",
              "<alloc::raw_vec::RawVecInner>::finish_grow"]
shell = ["alloc::alloc::alloc_zeroed", "__rustc::__rust_alloc_zeroed",
         "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc"]
release = ["xp_keyboard_release_launch", "KeyboardHardware::~KeyboardHardware()"]
entry = routes["r2-xp_keyboard_launch-entry"]["segments"][:-1]
assert entry[-1] == keyboard + "enter"
# The old get_new_handler lock and throwing string constructor are gone.
# Charge text locking at entry and the real release branches on refusal.
replacement = {
    3: prefix + copy_path + heap,
    10: prefix + shell + heap,
    19: prefix + release + ["vQueueDelete"],
    20: entry + ["<xp_ui::keyboard::owner::Guard<xp_ffi::app::keyboard::NativeHost>>::new",
                 "xp_keyboard_text_lock", "xQueueSemaphoreTake", "pvTaskIncrementMutexHeldCount"],
    21: prefix + release + ["OwnedPresentation::release()"],
    22: prefix + [hardware, "KeyboardHardware::~KeyboardHardware()", "vQueueDelete"],
    23: prefix + [hardware, "KeyboardHardware::~KeyboardHardware()", "OwnedPresentation::release()"],
    24: prefix + [hardware, "operator delete(void*, unsigned int)"],
    25: prefix + ["xp_keyboard_release_launch", "operator delete(void*, unsigned int)"],
}
for label, row in routes.items():
    chain = row["segments"]
    if label.startswith(base):
        index = int(label[len(base):].split("-")[0])
        if index == 0:
            i = next(i for i,n in enumerate(chain) if n.startswith("logPrintf("))
            chain[:i] = prefix + [error, log["function"]]
        elif index in (1, 2):
            chain[:chain.index("operator new(unsigned int, std::nothrow_t const&)")] = physical
        elif index in replacement:
            chain[:] = replacement[index]
        else:
            chain[:chain.index("xQueueCreateMutex")+1] = mutex
            if index == 7:
                chain[chain.index("xQueueGenericCreate")] = "xQueueGenericCreateStatic"
    elif label == "r2-xp_keyboard_launch-entry":
        chain[:] = prefix + [hardware]
    elif label == "r2-xp_keyboard_release_launch-entry":
        chain[:] = prefix + ["xp_keyboard_release_launch"]
    elif "KeyboardEntryActivity::viewLayout() const" in chain:
        chain[chain.index("KeyboardEntryActivity::viewLayout() const")] = "KeyboardEntryActivity::viewLayout()"
# OPDS now uses the same fallible keyboard launch as bookmarks.
# Route 20 is the later mutex acquisition on entry, common to both callers.
for label, row in list(routes.items()):
    if label.startswith(base):
        path = row["segments"]
        if label == base + "20":
            assert path == replacement[20]
        else:
            path = opds_input + path[path.index(launch):]
        key = label.replace("o5a-", "opds-")
        assert key not in routes
        routes[key] = dict(task="loop", segments=path.copy(), notes="OPDS " + key)
from current import typed_results
typed_results(routes, by_name, proof)
# XTC's page result can make LLVM fold deliver_result into the pop closure.
# Require the closure's direct instruction to each destination before folding.
delivery = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::deliver_result"
if delivery not in by_name:
    for route in spec["routes"].values():
        chain = route["segments"]
        if delivery in chain:
            i = chain.index(delivery)
            caller, target = chain[i-1], chain[i+1]
            assert caller.endswith("::pop::<xp_ffi::app::App>::{closure#0}")
            proof.setdefault("inlined result delivery", {})[target] = instruction_edge(caller, target)
            del chain[i]
# Retiring Legacy.prepare_sleep renumbers the render unlock thunk. Locate
# the exact callback that gives the mutex, then qualify all incoming edges.
old_unlock = "ActivityManager::begin(XpAppRuntime const&)::{lambda(void*)#8}::_FUN(void*)"
if old_unlock not in by_name:
    unlock, = [n for n in by_name if n.startswith("ActivityManager::begin(XpAppRuntime const&)::{lambda(void*)#")
               and n.endswith("::_FUN(void*)") and "<xQueueGenericSend>" in blocks[n]]
    proof["render unlock"] = instruction_edge(unlock, "xQueueGenericSend")
    for route in spec["routes"].values():
        chain = route["segments"]
        if old_unlock in chain:
            chain[chain.index(old_unlock)] = unlock
    for edge in att["edges"]:
        for side_name in ("caller", "callee"):
            if edge[side_name] == old_unlock:
                if side_name == "callee":
                    edge["logical_target"] = old_unlock
                edge[side_name] = unlock
def exception_stubs():
    # With exceptions disabled IDF aborts before either the exception allocation
    # or the unwind. Check both stubs and follow their linked panic path.
    for symbol in ("__cxa_throw", "__cxa_allocate_exception"):
        wrapper = "__wrap_" + symbol
        if wrapper not in by_name:
            continue
        assert symbol not in by_name and by_name[wrapper]["frame"] == 16
        assert [call["name"] for call in by_name[wrapper]["calls"]] == ["abort"]
        proof.setdefault("IDF exception stubs", {})[symbol] = instruction_edge(wrapper, "abort")
        for route in spec["routes"].values():
            chain = route["segments"]
            if symbol in chain:
                i = chain.index(symbol)
                assert chain[i+1] in ("__cxa_get_globals", "__cxa_begin_catch", "malloc")
                assert chain[-1] in ("tlsf_malloc", "tlsf_free")
                chain[i:] = [wrapper, "abort", "esp_system_abort", "__wrap_panic_abort", "panic_abort"]


import lto
if options.gh_release:
    import release_proof
    proof["release clones"] = release_proof.clones(spec, by_name, call_edge)
    exception_stubs()
    proof["release logs"] = release_proof.logs(spec, by_name, blocks, call_edge)
    proof["release mutex"] = release_proof.mutex(spec, by_name, call_edge)
lto.qualify(spec, by_name, blocks, att, work, proof, locations)
if options.gh_release:
    proof["release edges"] = release_proof.release_edges(spec, by_name, blocks, leaves, att, call_edge, work)
if "xp_ui_render" not in by_name and not any("[clone .lto_priv." in n for n in by_name):
    # No linked native screen needs the C entry any more.
    home = spec["routes"][lto.HOME]["segments"]
    lto.direct_home(home)
    proof["direct Home render"] = [instruction_edge(a, b) for a, b in zip(home[3:7], home[4:8])]
wifi = json.loads((DATA / "wifi.json").read_text())["prefixes"]
for chain in wifi.values():
    # The optimizer can inline with_shaping while retaining its FnOnce body.
    for i, step in enumerate(chain):
        if step.startswith("xp_core::textm::native::with_shaping::") and step not in by_name:
            closure = step.split(", ", 1)[1][:-1]
            parent, child = chain[i-1], chain[i+1]
            helper, = {c["name"] for c in by_name[parent]["calls"]
                       if c["name"].startswith("<" + closure + " as core::ops::function::FnOnce<")}
            proof.setdefault("shaping closure", {})[step] = [
                instruction_edge(parent, helper), instruction_edge(helper, child)]
            chain[i] = helper
    for a, b in zip(chain, chain[1:]):
        if b.startswith("xp_ui::network::wifi_owner::view::bindings::paint::"):
            source = "rust/crates/xp-ui/src/network/wifi_owner/view.rs:386-403"
        else:
            continue
        att["edges"].append(dict(caller=a, callee=b, source=source, kind="Wi-Fi paint dispatch"))
split_frames.rebind(spec["routes"], by_name, call_edge, proof)
if not options.gh_release:
    exception_stubs()
if options.screen_mode == "compare":
    proof["comparison"] = dict(
        keyboard=compare_routes.direct_keyboard(by_name, blocks),
        retired=compare_routes.retire(spec["routes"], by_name, blocks),
        web=compare_routes.web_bands(blocks))
(work / "rebind-proof.json").write_text(json.dumps(proof, indent=2) + "\n")
attestations.write_text(json.dumps(att, indent=2) + "\n")
routes_file.write_text(json.dumps(spec, indent=2) + "\n")
routes, edges = linked.routes(cfg, work, inspection, leaves, calls, wifi)
if options.baseline_without_gray_plan:
    assert "xp_ffi::page_render::gray::prepare" not in by_name
else:
    qualify_gray_routes(work, routes, by_name, blocks, call_edge)
    web_session.qualify(work, routes, by_name, blocks, call_edge, gh_release=options.gh_release)
print(side, len(routes), "routes,", len(edges), "edges,", len(leaves), "leaf slots")


def run(script, *arguments):
    subprocess.run([sys.executable, HERE / script, *arguments], check=True)


profile = ["--gh-release"] if options.gh_release else []
run("bindings.py", out, options.tool_prefix, *profile)
for mode in ("sleep", "metadata"):
    run(
        "physical.py",
        "--image",
        work,
        "--fatal",
        DATA / f"{mode}-bounds.json",
        "--out",
        out / mode,
        *(["--metadata"] if mode == "metadata" else []),
    )
run("branches.py", work, out / "sleep/RESULT.json", out / "sleep-continuations.json", *profile)
run("metadata.py", out)
screen = None
if options.screen_mode:
    (out / "simple-screen-stack.json").unlink(missing_ok=True)
    screen = subprocess.run([sys.executable, HERE / "screen_stack.py", "--audit", out, *profile,
        *(["--base-audit", options.unit_base_audit] if options.unit_base_audit else []),
        "--tool-prefix", options.tool_prefix, "--mode", options.screen_mode, "--output", out / "simple-screen-stack.json"])
    if not (out / "simple-screen-stack.json").exists():
        screen.check_returncode()
    omissions = ["test_settings_rows.py"] if "xp_ffi::app::settings::section::create" in by_name else []
    if options.screen_mode == "compare":
        omissions.append("test_screen_edges.py")
    # Each script removes linked instructions from this audit and requires a rejection.
    controls = [subprocess.Popen([sys.executable, HERE / script, "--audit", out, "--tool-prefix", options.tool_prefix],
                                 stdout=subprocess.PIPE, text=True)
                for script in omissions]
    for script, process in zip(omissions, controls):
        lines = process.communicate()[0].splitlines()
        if process.returncode or not lines:
            raise SystemExit(f"{script} failed after {len(lines)} rejected omissions")
        print(f"{script}: {len(lines)} omissions rejected")
    if options.screen_mode == "compare":
        locations.summarize(out)
        compare_routes.summarize(out)
        raise SystemExit(2 if screen.returncode else 0)
    replay.qualify(out, options.tool_prefix, locations=locations)
    if inspection["elf_sha256"] != SCREEN_BASE:
        replay.qualify(out, options.tool_prefix, in_memory=True, locations=locations)
elif inspection["elf_sha256"] != SCREEN_BASE:
    args.error("cannot qualify stored replay without the linked screen routes")
locations.summarize(out)
if options.gh_release:
    (out / "summary.json").unlink(missing_ok=True)
report = subprocess.run([sys.executable, HERE / "report.py", out, *profile])
if options.gh_release:
    import release_inventory
    if not (out / "summary.json").exists():
        report.check_returncode()
    release_inventory.report(out)
if screen and screen.returncode:
    # Exit 1 is kept for the listed open routes (open_routes.py).
    raise SystemExit(2)
if report.returncode:
    raise SystemExit(report.returncode)
