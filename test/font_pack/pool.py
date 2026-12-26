"""Overlap Ubuntu slices without changing pointer equality or the final bound."""

from collections import defaultdict


def unique(pictures):
    if not pictures or not pictures[-1]:
        raise ValueError("the last glyph must set the pool extent")
    # Each chain owns (bytes, original index -> offset within the chain).
    chains = {i: (p, {i: 0}) for i, p in enumerate(pictures) if p}
    last = len(pictures) - 1
    for width in range(max(map(len, pictures)) - 1, 0, -1):
        prefixes = defaultdict(list)
        for i, (data, _) in chains.items():
            if len(data) > width:
                prefixes[data[:width]].append(i)
        for i in list(chains):
            while i in chains:
                data, starts = chains[i]
                if len(data) <= width or last in starts:
                    break
                shift = len(data) - width
                options = prefixes[data[-width:]]
                occupied = set(starts.values())
                for j in reversed(options):
                    if j != i and occupied.isdisjoint(shift + x for x in chains[j][1].values()):
                        break
                else:
                    break
                options.remove(j)
                tail, more = chains.pop(j)
                starts.update((index, shift + x) for index, x in more.items())
                chains[i] = data + tail[width:], starts

    blob = bytearray()
    offsets = [0] * len(pictures)
    for data, starts in sorted(chains.values(), key=lambda item: last in item[1]):
        for i, x in starts.items():
            offsets[i] = len(blob) + x
        blob.extend(data)
    for i in reversed(range(last)):
        if not pictures[i]:
            offsets[i] = offsets[i + 1]
    return bytes(blob), offsets
