"""Record every route whose linked call chain changed since the reviewed unit."""

import json
import re
import subprocess
import sys
from pathlib import Path

out = Path(sys.argv[1])
root = out / "stack/candidate/default"
new = json.loads((root / "selected-production-chains.json").read_text())["routes"]
edge_audit = json.loads((root / "selected-edge-audit.json").read_text())["edges"]
edges = {(e["caller"], e["callee"]): e for e in edge_audit}
funcs = {f["name"]: f for line in (root / "resolved-calls.jsonl").open() if (f := json.loads(line))}
dis = (root / "all-disassembly.txt").read_text()
objdump = sys.argv[2] + "objdump"


def body(name):
    addr = funcs[name]["address"]
    return dis.split("\n" + addr + " <" + name + ">:\n", 1)[1].split("\n\n", 1)[0].splitlines()


def vrproof(name):
    target = funcs[name]["address"]
    sym = next(
        line
        for line in (root / "symbols.txt").read_text().splitlines()
        if line.endswith(" V vtable for HalFile")
    )
    vtable = int(sym.split()[0], 16)
    slot = vtable + 8 + 12
    buf = subprocess.check_output(
        [
            objdump,
            "-s",
            "--start-address=" + hex(slot),
            "--stop-address=" + hex(slot + 4),
            root / "firmware.elf",
        ],
        text=True,
    )
    word = re.search(r"(?m)^\s*[0-9a-f]+\s+([0-9a-f]{8})\s", buf)[1]
    assert int.from_bytes(bytes.fromhex(word), "little") == int(target, 16)
    return f"Concrete HalFile object from Storage.open. Vtable {vtable:#x} plus the 8-byte ABI prefix and 12-byte slot contains {target}."


def data_for(a, b):
    record = edges[a, b]
    arow, brow = funcs[a], funcs[b]
    proof = {
        "caller": a,
        "frame": arow["frame"],
        "target_set": [{"name": b, "address": brow["address"], "frame": brow["frame"]}],
    }
    linked = [*record["calls"], *record["tails"]]
    if linked:
        proof.update(
            kind="direct", sites=[c["pc"] if isinstance(c, dict) else c.split(":")[0] for c in linked]
        )
        return proof
    lines = body(a)

    def pc(i):
        return lines[i].split(":")[0]

    sites = []
    why = ""
    for i, line in enumerate(lines):
        if not re.search(r"\b(?:jalr|jr)\s+\w+$", line):
            continue
        three = "\n".join(lines[max(0, i - 3) : i])
        if a == "xp_dictionary_definition":
            slot = 56 if "lambda(void*, unsigned char)" in b else 60
            if f"lw\ta2,{slot}(s0)" in three and line.endswith("jalr\ta2"):
                sites.append(pc(i))
            why = f"XpDictionaryDefinition callback at offset {slot}, initialized by Dictionary::definitionResources."
        elif a == "xp_dictionary_open" or a.endswith("::lifecycle::sidecar"):
            base = 112
            if a == "xp_dictionary_open":
                reg, offset, field = "a1", 176, "XpDictionaryOpen.allocate"
            elif any(op.endswith("addi\ta3,sp,152") for op in lines):
                # Inlining the scan moves the table supplied to indexResources.
                # Its context, start and finish still occupy offsets 0, 60 and 64.
                init, = [j for j, op in enumerate(lines) if op.endswith("addi\ta3,sp,152")]
                assert lines[init - 1].endswith("addi\ta2,sp,56")
                assert lines[init + 1].endswith("jalr\ta4")
                base = 152
                if "XpDictionaryScan const*" in b:
                    reg, offset, field = "a3", base + 64, "XpDictionaryIndex.finish"
                else:
                    reg, offset, field = "a3", base + 60, "XpDictionaryIndex.start"
                if not any(op.endswith("lw\ta0,152(sp)") for op in lines[max(0, i - 7):i]):
                    continue
            elif "XpDictionaryScan const*" in b:
                reg, offset, field = "a4", 176, "XpDictionaryIndex.finish"
            else:
                reg, offset, field = "a3", 172, "XpDictionaryIndex.start"
            if line.endswith("jalr\t" + reg) and any(
                f"lw\t{reg},{offset}(sp)" in op for op in lines[max(0, i - 7):i]
            ):
                sites.append(pc(i))
            why = f"{field} in the native resource table at sp+{base}, loaded from sp+{offset}."
        elif "::emit_page::<" in a and b.endswith("ReaderServices>::complete"):
            if line.endswith("jalr\ta4") and any("lw\ta4,48(a1)" in op for op in lines[max(0, i - 6):i]):
                sites.append(pc(i))
            why = "The reader service vtable at offset 48 selects Services::complete for the styled Chapter."
        elif a == "xp_ffi::app::epub::section_owner::definition::append_page" and b.startswith("XP_HTML_STORAGE::"):
            if line.endswith("jalr\ta4") and any("lw\ta4," in op and "<XP_HTML_STORAGE+0x14>" in op
                                                for op in lines[max(0, i - 8):i]):
                sites.append(pc(i))
            why = "XP_HTML_STORAGE slot 5 allocates the final page. The table words are verified in rebind_html."
        elif a == "xp_dictionary_html_pages":
            if line.endswith("jalr\ta2") and any("<XP_HTML_STORAGE>" in op and "lw\ta2," in op for op in lines[:i]):
                sites.append(pc(i))
            why = "Slot 0 constructs the temporary HalFile."
        elif a.endswith("html::Writer>::flush"):
            if line.endswith("jalr\ta3") and "lw\ta3,0(a0)" in three:
                entry = "\n".join(body("xp_dictionary_html_pages"))
                # The call is jal, or auipc ra + jalr when the target is out of jal range.
                assert re.search(r"addi\s+s6,.*<XP_HTML_STORAGE>\n.*lw\s+a3,4\(s6\)(?:\n.*){3}"
                                 r"\n.*(?:\bjal\s+\w+|auipc\s+ra,.*\n.*jalr\s+-?\d+\(ra\).*) <xp_dictionary_html>", entry)
                sites.append(pc(i))
            why = "The normalizer receives slot 1 as a3. Writer keeps this callback for both flush paths."
        elif a.startswith("XP_HTML_STORAGE::") and b.startswith("HalFile::write("):
            if line.endswith("jr\ta5") and "lw\ta5,12(a5)" in three:
                sites.append(pc(i))
            why = vrproof(b)
        elif a.endswith("DefinitionSession>::input_header"):
            assert any("mv\ts0,a0" in l for l in lines[:14])
            if line.endswith("jalr\ts0"):
                sites.append(pc(i))
            source = a.removesuffix("_header")
            window = body(source)
            for j, instruction in enumerate(window):
                if "<" + a + ">" in instruction:
                    slot_load = window[j - 8 : j + 1]
                    assert any("lw\ta0,44(a0)" in l for l in slot_load), slot_load
                    result = {"caller": source, "frame": funcs[source]["frame"], "instructions": slot_load}
                    break
            else:
                raise ValueError((source, a))
            why = "DefinitionSession::input loads DefinitionPhysical.layout at offset 44 and passes it as a0. The helper retains it in s0 and calls it (definition_input.rs:13–16); RustEpubResources.cpp:2107 supplies the layout callback."
        elif "DefinitionOwner" in a and "XpDefinitionPayloadStorage*)#1" in b:
            if line.endswith("jalr\ta1") and "lw\ta1,12(a0)" in three:
                sites.append(pc(i))
            why = "DefinitionOwner::drop (definition_owned.rs:207–216) reads DefinitionPhysical.payload_drop; the sole child_definition_payload_drop initializer is RustEpubResources.cpp:1050."
        elif a == "xp_dictionary_ifo":
            if line.endswith("jalr\ta3") and "lw\ta3,4(a1)" in three:
                sites.append(pc(i))
            elif line.endswith("jalr\ta4") and "lw\ta4,4(a3)" in lines[i-4] and "lw\ta0,0(a3)" in lines[i-5]:
                sites.append(pc(i))
            elif line.endswith("jalr\ts6"):
                # The borrowed File can keep the read slot in s6 across rows.
                # Prove both the hoisted load and the outlined argument shuffle.
                saved, = [j for j, op in enumerate(lines[:i]) if op.endswith("mv\ts1,a0")]
                assert lines[saved + 1].endswith("lw\ts2,0(a0)")
                read, = [j for j, op in enumerate(lines[:i]) if op.endswith("lw\ts6,4(s1)")]
                assert saved + 1 < read
                for reg, start, stop in (("s1", saved, read), ("s2", saved + 1, i), ("s6", read, i)):
                    assert not any(re.search(rf"\b[a-z.]+\s+{reg},", op) for op in lines[start + 1:stop])
                shuffle = re.search(r"jal\st0,[0-9a-f]+ <(OUTLINED_FUNCTION_\d+)>$", lines[i - 1])
                assert shuffle
                assert [op.split("\t", 2)[-1] for op in body(shuffle[1])] == [
                    "mv\ta2,a0", "mv\ta3,a1", "mv\ta0,s2", "mv\ta1,a2", "mv\ta2,a3", "jr\tt0",
                ]
                sites.append(pc(i))
            elif line.endswith("jalr\ts7"):
                # The release ELF hoists file->read into s7 before scanning its 128-byte rows.
                loaded = [j for j, previous in enumerate(lines[:i]) if "lw\ts7,4(s0)" in previous]
                if len(loaded) == 1 and "mv\ta0,s2" in three:
                    j = loaded[0]
                    assert "lw\ts2,0(s0)" in lines[j - 1]
                    assert any("mv\ts0,a0" in previous for previous in lines[:j])
                    assert not any(re.search(r"\b[a-z.]+\s+s7,", previous) for previous in lines[j + 1:i])
                    sites.append(pc(i))
            why = "The bounded IFO scan calls XpDictionaryFile.read at offset 4; Dictionary::openResources supplies only dictionaryFile(c.ifo), whose read thunk is DictionaryIo.h:5–7."
        elif a.split(" [clone .lto_priv.")[0] == "(anonymous namespace)::progress(void*, unsigned int, unsigned int)" and "_M_invoke" in b:
            if line.endswith("jalr\ta5") and any("lw\ta5,12(a0)" in l for l in lines[:i]):
                sites.append(pc(i))
            (caller,) = [n for n in funcs if n.startswith("CatalogActivity::downloadFile(")]
            producer = body(caller)
            found = [
                producer[j - 2 : j + 6]
                for j, instruction in enumerate(producer)
                if "<" + b + ">" in instruction
            ]
            assert len(found) == 1, (caller, b)
            result = {"caller": caller, "frame": funcs[caller]["frame"], "instructions": found[0]}
            why = "The null POST-body file GET supplies the second CatalogActivity progress lambda to the synchronous HttpDownloader callback. Its RV32 std::function invoker at offset 12 is the sole target for these GET recipes."
        elif a in {
            "xp_ffi::app::epub::book_owner::protection::stream",
            "<xp_ffi::app::epub::book_owner::Protection>::stream",
        } and b.startswith("freeink::content::readerProtectionStream("):
            leaf = next(
                r
                for r in json.loads((root / "linked-epub-leaves.json").read_text())["leaves"]
                if r["field"] == "protection_stream"
            )
            assert leaf["index"] == 10 and leaf["function"] == b
            if any(line.endswith(f"jalr\t{dst}") and any(f"lw\t{dst},40({base})" in prev for prev in lines[:i])
                   for dst, base in (("s7", "s0"), ("s0", "s1"), ("s1", "s0"), ("s8", "s1"))):
                sites.append(pc(i))
            assert "<" + b + ">" in dis
            result = {
                "table": "rustEpubResources()::leaves",
                "offset": 40,
                "file": "linked-epub-leaves.json",
            }
            why = "The single production XpEpubLeaves::protection_stream slot at offset 40 resolves to the pinned SDK readerProtectionStream. The helper loads it once for the synchronous Prepare and Read calls."
        else:
            raise ValueError((a, b, record))
    assert sites, (a, b)
    proof.update(kind="indirect", sites=sites, binding=why)
    if a.endswith("DefinitionSession>::input_header"):
        proof["physical_layout_argument"] = result
    if a.split(" [clone .lto_priv.")[0] == "(anonymous namespace)::progress(void*, unsigned int, unsigned int)":
        proof["get_callback_initializer"] = result
    if a in {
        "xp_ffi::app::epub::book_owner::protection::stream",
        "<xp_ffi::app::epub::book_owner::Protection>::stream",
    }:
        proof["linked_leaf_slot"] = result
    return proof


def inlined_definition_drop(caller, target):
    stable = (
        "<xp_ffi::app::stable_owner::StableOwner<xp_ffi::app::epub::children::definition_owned::"
        "DefinitionSession> as core::ops::drop::Drop>::drop"
    )
    assert (stable, target) in edges and "XpDefinitionPayloadStorage*)#1" in target
    expected = {
        "<xp_ffi::app::epub::children::selection_owned::LookupData>::activity_input",
        "core::ptr::drop_glue::<xp_ffi::app::Owner>",
        "xp_app_definition_open_native",
        "<xp_ffi::app::epub::children::owned::Clippings>::open_clipping_detail",
    }
    # DefinitionOwner::drop tests the ready flag, calls DefinitionPhysical.payload_drop, then clears the flag.
    sites = {}
    for block in dis.split("\n\n"):
        if "1100(" not in block:
            continue
        lines = block.splitlines()
        for i, line in enumerate(lines):
            flag = re.search(r"\blbu\s+(\w+),1100\((\w+)\)$", line)
            if not flag or i + 6 >= len(lines):
                continue
            reg, owner = flag.groups()
            physical = re.search(rf"\blw\s+(\w+),1096\({owner}\)$", lines[i + 2])
            if not physical or not re.search(rf"\bbeqz\s+{reg},", lines[i + 1]):
                continue
            callback = re.search(rf"\blw\s+(\w+),12\({physical[1]}\)$", lines[i + 3])
            if not callback or not re.search(rf"\bjalr\s+{callback[1]}$", lines[i + 5]):
                continue
            assert re.search(rf"\bsb\s+zero,1100\({owner}\)$", lines[i + 6])
            name = re.search(r"^[0-9a-f]+ <(.+)>:$", lines[0])[1]
            assert name not in sites
            sites[name] = {"instructions": lines[i:i + 7], "frame": funcs[name]["frame"]}
    if "xp_app_init" in sites:
        # The constructor may inline destruction on its error return. Check the same ready flag,
        # callback-table slot and reset as every other destructor above.
        expected.add("xp_app_init")
    assert set(sites) == expected, sites.keys()
    return {
        "kind": "inlined callback",
        "caller": caller,
        "target_set": [{"name": target, "address": funcs[target]["address"], "frame": funcs[target]["frame"]}],
        "inlined": sites,
        "failed_construction_frame": funcs[stable]["frame"],
    }


bindings = json.loads((Path(__file__).parent / "data/sync-bindings.json").read_text())
proof = []
for binding in bindings:
    caller, target = binding["caller"], binding["callee"]
    if caller.startswith("(anonymous namespace)::progress(") and "CatalogActivity::downloadFile(" in target:
        if not any(name.startswith("CatalogActivity::") for name in funcs):
            # The plugin catalog download moved to the Rust shell; no native catalog is linked.
            continue
        if caller not in funcs:
            caller, = [a for a in funcs if a.startswith(caller + " [clone .lto_priv.")]
        target, = [b for a,b in edges if a == caller and "CatalogActivity::downloadFile(" in b]
    if caller == "<xp_ffi::app::epub::book_owner::Protection>::stream" and (caller, target) not in edges:
        caller = "xp_ffi::app::epub::book_owner::protection::stream"
    if caller.endswith("::definition_owned::DefinitionOwner>") and (caller, target) not in edges:
        drop = "<xp_ffi::app::epub::children::definition_owned::DefinitionOwner as core::ops::drop::Drop>::drop"
        if (drop, target) in edges:
            proof.append(data_for(drop, target))
        else:
            proof.append(inlined_definition_drop(caller, target))
    else:
        proof.append(data_for(caller, target))
(out / "sync-binding-proof.json").write_text(json.dumps(proof, indent=2) + "\n")
print(len(proof), "sync bindings verified")
