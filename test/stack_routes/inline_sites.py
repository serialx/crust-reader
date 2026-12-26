"""Resolve linked PCs once per ELF, including nested inline calls."""

import json
import re
import subprocess

from linked import require


def read_batch(tool, elf, pcs):
    """Return complete records in request order. Never zip away an omitted PC."""
    output = subprocess.check_output([tool, "-aifC", "-e", elf],
                                     input="".join(f"0x{pc}\n" for pc in pcs), text=True)
    parts = re.split(r"^0x([0-9a-f]+)\n", output, flags=re.M)
    require(not parts[0] and len(parts) == 1 + 2 * len(pcs),
            f"{tool}: expected {len(pcs)} addresses, received {len(parts) // 2}")
    for pc, address, body in zip(pcs, parts[1::2], parts[2::2], strict=True):
        require(int(address, 16) == int(pc, 16), f"{tool}: expected 0x{pc}, received 0x{address}")
        lines = body.splitlines()
        require(lines and len(lines) % 2 == 0 and all(lines), f"{tool}: incomplete frame at 0x{pc}")
        yield tuple(zip(lines[::2], lines[1::2]))


def longest(pc, answers):
    """GNU may keep the instruction line while dropping the innermost functions.

    A shorter answer must be an outer suffix. Its first line still belongs
    to the instruction. Every remaining line is a call site and must match.
    """
    full = max(answers, key=len)
    for chain in answers:
        if chain == full:
            continue
        require(chain[-1][0] == full[-1][0], f"addr2line: conflicting outer functions at 0x{pc}")
        require(chain[0][1] == full[0][1], f"addr2line: conflicting instruction lines at 0x{pc}")
        tail = full[-len(chain):]
        require(chain[0][0] == tail[0][0] and chain[1:] == tail[1:],
                f"addr2line: conflicting inline chains at 0x{pc}")
    return full


class Reader:
    """One audit owns a reader. Both replay passes see the same evidence."""

    def __init__(self, elf, prefix):
        self.elf = elf
        self.tool = prefix + "addr2line"
        self.frames = {}
        self.differed = set()

    def lookup(self, pcs):
        missing = list(dict.fromkeys(pc for pc in pcs if pc not in self.frames))
        if missing:
            batches = [read_batch(self.tool, self.elf, missing) for _ in range(5)]
            for pc, *answers in zip(missing, *batches, strict=True):
                best = longest(pc, answers)
                if any(chain != best for chain in answers):
                    self.differed.add(pc)
                self.frames[pc] = best
        return {pc: self.frames[pc] for pc in pcs}

    def summarize(self, out):
        # Keep variable diagnostics separate from the reproducible route totals.
        result = dict(addresses=len(self.frames), differed=len(self.differed), pcs=sorted(self.differed))
        (out / "inline-summary.json").write_text(json.dumps(result, indent=2) + "\n")
        print(f"addr2line: {len(self.differed)} of {len(self.frames)} addresses differed between answers")


def source_lines(tool, elf, pcs):
    """The historical Settings proof requests only source lines, with no inline names."""
    lines = subprocess.check_output([tool, "-e", elf, *pcs], text=True).splitlines()
    require(len(lines) == len(pcs), f"{tool}: expected {len(pcs)} source lines, received {len(lines)}")
    return lines
