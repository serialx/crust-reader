#!/usr/bin/env python3
"""Pack raw Hypher tries for the flash reader in xp-layout.

Upstream: https://github.com/typst/hypher/tree/main/tries
Hypher code is MIT/Apache-2.0. See licenses/hyphenation.txt for patterns.
See docs/hyphenation-trie-format.md for the on-device format.
"""

import argparse
from collections import Counter
import heapq
from pathlib import Path
import struct
from typing import NamedTuple


class Node(NamedTuple):
    labels: bytes
    children: tuple
    scores: bytes


def parse(blob):
    """Intern identical subtrees, visiting children before parents."""
    def span(start, size):
        if start < 4 or start + size > len(blob):
            raise ValueError("Invalid Hypher offset")
        return blob[start:start + size]

    def read(addr):
        head = span(addr, 1)[0]
        pos = addr + 1
        stride = max(1, head >> 5 & 3)
        count = head & 31
        if count == 31:
            count = span(pos, 1)[0]
            pos += 1
        scores = b""
        if head & 128:
            desc = int.from_bytes(span(pos, 2), "big")
            scores = span(desc >> 4, desc & 15)
            pos += 2
        labels = span(pos, count)
        if len(set(labels)) != count:
            raise ValueError("Duplicate transition")
        pos += count
        children = []
        for _ in labels:
            delta = int.from_bytes(span(pos, stride), "big", signed=stride < 3)
            children.append(addr + delta - ((1 << 23) if stride == 3 else 0))
            pos += stride
        return Node(labels, tuple(children), scores)

    root = int.from_bytes(blob[:4], "big")
    indices, intern, active = {}, {}, {}
    stack = [(root, False)]
    while stack:
        addr, finish = stack.pop()
        if finish:
            labels, children, scores = active.pop(addr)
            key = Node(labels, tuple(indices[c] for c in children), scores)
            indices[addr] = intern.setdefault(key, len(intern))
        elif addr in active:
            raise ValueError("Cycle in Hypher trie")
        elif addr not in indices:
            active[addr] = read(addr)
            stack.append((addr, True))
            stack.extend((c, False) for c in active[addr].children)
    return list(intern), indices[root]


def lengths(freq):
    heap = [(n, i, [s]) for i, (s, n) in enumerate(sorted(freq.items()))]
    heapq.heapify(heap)
    result = Counter()
    serial = len(heap)
    if serial == 1:
        return Counter({heap[0][2][0]: 1})
    while len(heap) > 1:
        a, _, left = heapq.heappop(heap)
        b, _, right = heapq.heappop(heap)
        result.update(left + right)
        heapq.heappush(heap, (a + b, serial, left + right))
        serial += 1
    return result


class Code:
    """Canonical Huffman codes. Flatten weights until every code fits 15 bits."""
    def __init__(self, freq):
        if len(freq) > 1 << 15:
            raise ValueError("Too many symbols")
        sizes = lengths(freq)
        while max(sizes.values(), default=0) > 15:
            freq = {symbol: (n + 1) // 2 + 1 for symbol, n in freq.items()}
            sizes = lengths(freq)
        self.symbols = sorted(freq, key=lambda s: (sizes[s], -freq[s], s))
        counts = Counter(sizes.values())
        self.header = struct.pack("<16H", *(counts[i] for i in range(16)))
        self.codes = {}
        previous = number = 0
        for symbol in self.symbols:
            size = sizes[symbol]
            number <<= size - previous
            self.codes[symbol] = number, size
            number += 1
            previous = size

    def width(self, symbol):
        return self.codes[symbol][1]


class Bits:
    def __init__(self):
        self.data = bytearray()
        self.value = self.width = 0

    def put(self, value, width):
        if not 0 <= value < 1 << width:
            raise ValueError("Field out of range")
        self.value = self.value << width | value
        self.width += width
        while self.width >= 8:
            self.width -= 8
            self.data.append(self.value >> self.width)
            self.value &= (1 << self.width) - 1

    def finish(self):
        self.put(0, -self.width % 8)
        return bytes(self.data)


def positions(order, fixed, siblings):
    # A larger relative jump can lengthen an earlier record and in turn
    # widen another jump. Widths only grow, so this reaches a fixed point.
    widths = {n: 1 for n in order if siblings[n]}
    offsets = {}
    while True:
        end = 0
        for n in order:
            offsets[n] = end
            end += fixed[n] + (5 + widths[n] if n in widths else 0)
        changed = False
        for n, width in widths.items():
            delta = offsets[siblings[n][0]] - offsets[n]
            if delta.bit_length() > width:
                widths[n] = delta.bit_length()
                changed = True
        if not changed:
            return offsets, widths, end


def pack(blob, wide_at=20, skip_limit=500):
    nodes, root = parse(blob)
    wide = {i for i, node in enumerate(nodes) if len(node.labels) >= wide_at}
    # Nearly every byte goes through the root and the next two levels
    # (including both bytes of a Cyrillic letter). Give hot branches a
    # smaller degree threshold irrespective of the rest of the graph.
    front = {root, *nodes[root].children}
    for byte, target in zip(nodes[root].labels, nodes[root].children):
        if byte >= 128:
            front.update(nodes[target].children)
    wide.update(n for n in front if len(nodes[n].labels) >= max(5, wide_at // 2))
    indexed = {c for i in wide for c in nodes[i].children}
    narrow = [node for i, node in enumerate(nodes) if i not in wide]
    incoming = Counter(c for node in narrow for c in node.children)
    shared = {c for c, count in incoming.items() if count > 1 or c in indexed}
    freq = Counter(label for node in narrow for label in node.labels)
    for node in nodes:
        for label in node.labels:
            freq.setdefault(label, 1)
    labels = Code(freq)
    ranks = {label: i for i, label in enumerate(labels.symbols)}
    scores = Code(Counter(node.scores for node in nodes if node.scores))
    degrees = [255 if i in wide else len(node.labels) for i, node in enumerate(nodes)]
    fans = Code(Counter(degrees))
    pointer = 20
    for _ in range(32):
        refs = Code({c: incoming[c] for c in shared})
        siblings, fixed = [], []
        for i, (letters, targets, levels) in enumerate(nodes):
            size = 2 + fans.width(degrees[i]) + (scores.width(levels) if levels else 0)
            if i in wide:
                siblings.append([])
                size += len(ranks) + pointer * len(letters)
            else:
                siblings.append([c for c in targets if c not in shared])
                size += sum(labels.width(x) + 1 + (refs.width(c) if c in shared else 0)
                            for x, c in zip(letters, targets))
            fixed.append(size)

        # Only children of a single compact parent can be implicit. Group
        # these siblings consecutively, then lay out their descendants.
        order = []
        for first in [root] + refs.symbols + sorted(indexed - shared):
            stack = [[first]]
            while stack:
                group = stack.pop()
                order.extend(group)
                stack.extend(siblings[n] for n in reversed(group) if siblings[n])
        if len(order) != len(nodes) or len(set(order)) != len(nodes):
            raise ValueError("Incomplete node order")
        offsets, widths, end = positions(order, fixed, siblings)
        far = {c for group in siblings for c in group[1:]
               if offsets[c] - offsets[group[0]] > skip_limit}
        if not far and pointer == end.bit_length():
            break
        shared.update(far)
        pointer = end.bit_length()
    else:
        raise ValueError("Layout failed to converge")
    if pointer > 25 or len(ranks) > 254:
        raise ValueError("Trie too large")

    body = Bits()
    for n in order:
        letters, targets, levels = nodes[n]
        body.put(bool(levels), 1)
        body.put(bool(siblings[n]), 1)
        body.put(*fans.codes[degrees[n]])
        if levels:
            body.put(*scores.codes[levels])
        if n in wide:
            ranked = sorted((ranks[x], c) for x, c in zip(letters, targets))
            body.put(sum(1 << (len(ranks) - 1 - i) for i, _ in ranked), len(ranks))
            for _, c in ranked:
                body.put(offsets[c], pointer)
            continue
        if siblings[n]:
            body.put(widths[n], 5)
            body.put(offsets[siblings[n][0]] - offsets[n], widths[n])
        for x, c in zip(letters, targets):
            body.put(*labels.codes[x])
            body.put(c in shared, 1)
            if c in shared:
                body.put(*refs.codes[c])

    pointers = Bits()
    for n in refs.symbols:
        pointers.put(offsets[n], pointer)
    index, tape = bytearray(), bytearray()
    for levels in scores.symbols:
        index.extend(struct.pack("<H", len(tape)))
        tape.append(len(levels))
        tape.extend(levels)
    tables = b"".join(code.header for code in (labels, refs, scores, fans))
    parts = [tables, bytes(labels.symbols), bytes(fans.symbols), pointers.finish(),
             index, tape, body.finish()]
    result = bytearray(32)
    for i, part in enumerate(parts):
        struct.pack_into("<I", result, 4 * i, len(result))
        result.extend(part)
    result[28:30] = bytes([pointer, len(ranks)])
    # Zero padding gives the last symbol a full four-byte lookahead.
    result.extend(bytes(3))
    check = len(result)
    for byte in result:
        check = (check * 16777619 ^ byte) & 0xffffffff
    return bytes(result) + struct.pack("<I", check)


def write_trie(source: Path, destination: Path) -> None:
    blob = pack(source.read_bytes())
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(blob)
    print(f"wrote {destination} ({len(blob)} bytes)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", action="append", required=True)
    parser.add_argument("--output", action="append", required=True)
    args = parser.parse_args()
    if len(args.input) != len(args.output):
        parser.error("input/output counts must match")
    for source, destination in zip(args.input, args.output):
        write_trie(Path(source), Path(destination))


if __name__ == "__main__":
    main()
