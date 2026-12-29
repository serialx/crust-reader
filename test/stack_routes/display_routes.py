"""Prove the linked panel paths to a frozen band's paint callback."""

from pathlib import Path
import re

from linked import _elf_words, require

UPLOAD = "xp_display_execute_source"
BUS = "::<&xp_ffi::display::DisplayBus>"
SOURCE = "<xp_ffi::display_source::DisplaySource as xp_display::frame::Source>::"
PAINT = SOURCE + "paint"
UC = "<xp_display::uc8253::Uc8253>::"
SSD = "<xp_display::ssd1677::Ssd1677>::"
X3 = "<xp_display::ultrachip::x3::Uc8279X3>::"
EXECUTE = "xp_ffi::display::uc8279_x3::execute" + BUS
PLANE = X3 + "plane" + BUS
BANDS = "xp_ffi::display::uc8179::execute_source::{closure#0}"
RESIDENT = "frame.rs:83"
SAVED = r"s(?:[0-9]|1[01])"
REGISTER = rf"{SAVED}|a[0-7]|t[0-6]"


def instructions(body):
    return re.findall(r"^([0-9a-f]+):[ \t]+\w+[ \t]+([\w.]+)(?:[ \t]+(\S+))?", body, re.M)


def address(pair, reg):
    """Decode the linked pointer itself, independently of the objdump comment."""
    if len(pair) != 2:
        return None
    (_, hi, upper), (_, lo, lower) = pair
    if (hi == "lui" and upper.startswith(reg + ",0x") and lo == "addi"
            and lower.startswith(f"{reg},{reg},")):
        return (int(upper.split(",")[1], 16) << 12) + int(lower.split(",")[2])
    return None


def loaded(code, pc, offsets, origin):
    """Follow reaching definitions back from a jalr, including loop back edges.

    The columns arm of frame_plane reuses s10 after paint. Its assignment
    must not be mistaken for the table on the other two arms.
    """
    index = {at: i for i, (at, _, _) in enumerate(code)}
    if pc not in index or code[index[pc]][1] != "jalr":
        return False
    parents = [[] for _ in code]
    for i, (_, op, args) in enumerate(code):
        if op == "j" or op.startswith("b"):
            target = args.split(",")[-1]
            if target in index:
                parents[index[target]].append(i)
        if op not in ("j", "jr", "ret") and i+1 < len(code):
            parents[i+1].append(i)
    start = index[pc]
    dest = code[start][2]
    # Discover each register from its use. Only the ABI source and the
    # ordered offsets are fixed. Reject ambiguous definitions at a join.
    for offset in (*offsets, None):
        if not re.fullmatch(REGISTER, dest):
            return False
        seen = set()
        found = set()
        todo = list(parents[start])
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            _, kind, arg = code[i]
            if kind in ("jal", "jalr") and dest.startswith(("a", "t")):
                return False
            if not kind.startswith("b") and kind not in ("sw", "sh", "sb") and arg.startswith(dest + ","):
                found.add(i)
            elif not parents[i]:
                return False
            else:
                todo.extend(parents[i])
        if len(found) != 1:
            return False
        start, = found
        _, op, args = code[start]
        source = args.split(",", 1)[1]
        if offset is None:
            return (op, source) == origin
        base = re.fullmatch(rf"{offset}\((\w+)\)", source)
        if op != "lw" or not base:
            return False
        dest = base[1]


def plane_edge(direct, blocks, plane, target, bind):
    # ultrachip/x3.rs:84 -> frame.rs:67 -> frame.rs:83. LLVM can specialize
    # the call, or pass paint itself as the fourth argument to plane. The
    # latter jalr has no DWARF line, so prove every argument and the exact PC.
    if PAINT in direct[PLANE]:
        require(any(op == "jal" and dest == f"{target:x}" for _, op, dest in instructions(blocks[PLANE])),
                "Missing direct UC8279 plane paint instruction")
        return
    code = instructions(blocks[PLANE])
    pcs = [pc for pc, op, _ in code if op == "jalr" and loaded(code, pc, (), ("mv", "a3"))]
    require(len(pcs) == 1, "Missing UC8279 plane paint call or fourth argument")
    callers = {a for a, children in direct.items() if PLANE in children}
    expected = {EXECUTE: 2, X3 + "start_bw" + BUS: 1, X3 + "upload_bw" + BUS: 1}
    require(callers == expected.keys(), f"Review UC8279 plane callers: {callers}")
    for caller, count in expected.items():
        code = instructions(blocks[caller])
        calls = [i for i, (_, op, dest) in enumerate(code) if op == "jal" and dest == plane]
        require(len(calls) == count, f"Missing UC8279 plane calls in {caller}")
        for i in calls:
            args = {dest.split(",")[0] for _, op, dest in code[i-3:i] if op in ("mv", "li")}
            require(i >= 5 and address(code[i-5:i-3], "a3") == target and args == {"a0", "a1", "a2"},
                    f"Unproved UC8279 paint argument in {caller}")
    bind(PLANE, PAINT, RESIDENT, pcs)


def vtable(code, elf, words, controller):
    # Frame::streamed (frame.rs:30) stores the one DisplaySource as a
    # trait object. The second word is its table. rows and paint follow
    # the drop, size and alignment words. UC8253 constructs its own Frame
    # inside execute_home_source. SSD1677 constructs it in the FFI entry.
    tables = []
    for i, (_, op, args) in enumerate(code):
        if i < 2 or op != "li" or not re.fullmatch(rf"({REGISTER}),1", args):
            continue
        table = code[i-1][2].split(",")[0]
        if not re.fullmatch(REGISTER, table) or args.startswith(table + ","):
            continue
        ptr = address(code[i-2:i], table)
        if ptr is None or i+1 >= len(code):
            continue
        if controller == UC:
            stored = code[i+1][1:] == ("sw", f"{table},24(sp)")
        else:
            # The SSD frame pairs the fourth argument (source) with its table.
            # Its dispatch uses jump tables, so require a single assignment
            # to the saved register throughout the prefix before the store.
            data = re.fullmatch(rf"({SAVED}),(\d+)\(sp\)", code[i+1][2])
            if not data or i+2 >= len(code) or code[i+1][1] != "sw":
                continue
            reg, offset = data.groups()
            writes = [(op, args) for _, op, args in code[:i+1] if args.startswith(reg + ",")
                      and not op.startswith("b") and op not in ("sw", "sh", "sb")]
            stored = (writes == [("mv", f"{reg},a3")]
                      and code[i+2][1:] == ("sw", f"{table},{int(offset)+4}(sp)"))
        if stored:
            tables.append(ptr)
    require(len(tables) == 1 and _elf_words(elf, tables[0], 5) == words,
            f"Unproved DisplaySource paint vtable in {controller}: {tables}")
    return tables[0]


def slot_edge(caller, direct, blocks, traces, bind, origin, slots, offsets=(16,)):
    if PAINT in direct[caller]:
        return
    code = instructions(blocks[caller])
    for source, count in slots:
        pcs = [pc for pc, _, lines in traces[caller] if any(source in line for line in lines)]
        require(len(pcs) == count and all(loaded(code, pc, offsets, origin) for pc in pcs),
                f"Missing paint slot +16 at {source} in {caller}")
        bind(caller, PAINT, source, pcs)


def resident_arguments(blocks, functions, write, resident, table):
    # write_frame passes Frame.source's table in a5. Direct calls from
    # the FFI entry materialize it locally or in a shared release helper.
    code = instructions(blocks[write])
    target = functions[resident]["address"]
    calls = [i for i, (_, op, dest) in enumerate(code) if (op, dest) == ("jal", target)]
    require(len(calls) == 1 and next((c[1:] for c in reversed(code[:calls[0]]) if c[2].startswith("a5,")), None)
            == ("lw", "a5,4(a3)"),
            "Missing SSD1677 resident frame table")
    code = instructions(blocks[UPLOAD])
    calls = [i for i, (_, op, dest) in enumerate(code) if (op, dest) == ("jal", target)]
    require(len(calls) == 4, "Review SSD1677 resident calls")
    for i in calls:
        before = code[:i]
        _, op, dest = before[-1]
        if op == "jal" and dest.startswith("t0,"):
            helpers = [n for n in functions if n.startswith("OUTLINED_FUNCTION_")
                       and functions[n]["address"] == dest[3:]]
            require(len(helpers) == 1, "Missing SSD1677 argument helper")
            before = instructions(blocks[helpers[0]])
            require(before[-1][1:] == ("jr", "t0"), "Changed SSD1677 helper return")
            before = before[:-1]
        # No intervening write to a5, jump or call.
        while before and before[-1][1] in ("li", "mv", "addi", "lw") and not before[-1][2].startswith("a5,"):
            before = before[:-1]
        require(address(before[-2:], "a5") == table, "Missing SSD1677 resident paint argument")


def controllers(direct, blocks, traces, functions, elf, feed, bind, to, size):
    # display.rs:625-696 passes only DisplaySource. Reject a new linked
    # implementation until its table, callers and callback are reviewed.
    paints = {n for n in functions if n.endswith(" as xp_display::frame::Source>::paint")}
    require(paints == {feed} == {PAINT}, f"Review linked paint sources: {paints}")
    source = Path(__file__).resolve().parents[2] / "rust/crates/xp-display/src"
    require((source / "frame.rs").read_text().splitlines()[82].strip() == "let paint = source.paint(y, end - y);"
            and "crate::frame::x3_resident_plane(bus, cmd, source," in
            (source / "ultrachip/x3.rs").read_text().splitlines()[83], "Review UC8279 plane source")
    home = UC + "execute_home_source" + BUS
    frame = UC + "frame_plane" + BUS
    gray = UC + "gray_base" + BUS
    write = SSD + "write_frame" + BUS
    resident = SSD + "write_resident" + BUS
    for n in (PLANE, UPLOAD, BANDS, home, frame, gray, write, resident):
        require(n in blocks and n in direct, f"Missing display controller entry {n}")
    rows, paint = (int(functions[SOURCE + method]["address"], 16) for method in ("rows", "paint"))
    plane_edge(direct, blocks, functions[PLANE]["address"], paint, bind)
    words = [0, 24, 4, rows, paint]
    vtable(instructions(blocks[home]), elf, words, UC)
    slot_edge(frame, direct, blocks, traces, bind, ("lw", "4(a4)"), [(RESIDENT, 2), ("uc8253.rs:275", 1)])
    # Gray paint at uc8253.rs:221 uses the Frame passed to gray_base in a2.
    slot_edge(gray, direct, blocks, traces, bind, ("mv", "a2"), [(RESIDENT, 1)], offsets=(16, 4))

    table = vtable(instructions(blocks[UPLOAD]), elf, words, SSD)
    require({n for n in direct if resident in direct[n]} == {UPLOAD, write}, "Review SSD1677 resident callers")
    resident_arguments(blocks, functions, write, resident, table)
    slot_edge(write, direct, blocks, traces, bind, ("lw", "4(a3)"), [("ssd1677.rs:538", 1)])
    slot_edge(resident, direct, blocks, traces, bind, ("mv", "a5"), [("ssd1677.rs:574", 1)])

    # Keep the augmented edges local to this bound. Requiring the deeper
    # branches prevents a shorter, still linked alternative hiding a lost hop.
    paths = {"direct": to(UPLOAD, feed)}
    for caller, via in (
        (PLANE, (EXECUTE, X3 + "gray_base", X3 + "display", X3 + "finish_bw", X3 + "upload_bw")),
        (frame, (home, gray, UC + "display", UC + "display_finish")),
        (gray, (home,)),
        (write, (SSD + "display_frame", SSD + "sync_frame")),
        (resident, (SSD + "display_frame", SSD + "sync_frame", write)),
    ):
        paths[caller] = (*to(UPLOAD, caller, *via), feed)
    winner = max(paths.values(), key=size)
    # uc8179.rs:241-251 bypasses DisplaySource::paint and calls its raw
    # callback. Charge no synthetic frame. Reject a new winner here since
    # the replay inventory uses the actual DisplaySource dispatch PC.
    x4 = "<xp_display::ultrachip::x4::X4>::"
    bands = to(UPLOAD, BANDS, x4 + "gray_base", x4 + "display", x4 + "transition", x4 + "start_transition",
               x4 + "stream", "<xp_display::ultrachip::x4::bands::Bands", "<xp_display::ultrachip::x4::bands::Bands")
    require(any("display/uc8179.rs:251" in line and loaded(instructions(blocks[BANDS]), pc, (0,), ("lw", "8(a0)"))
                for pc, _, lines in traces[BANDS] for line in lines), "Missing X4 band paint")
    require(size(bands) <= size(winner), "X4 band paint exceeds the DisplaySource prefix")
    paths[BANDS] = bands
    return winner, {n: dict(chain=path, total=size(path)) for n, path in paths.items()}
