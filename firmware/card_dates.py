"""Compare raw SdFat creation, access and modification fields in emulator images."""
import re


def number(data):
    return int.from_bytes(data, "little")


def fat_entries(rows):
    parts = []
    for e in rows:
        if e[0] == 0xe5:
            parts.clear()
        elif e[11] == 15:
            if e[0] & 64:
                parts.clear()
            parts.insert(0, e[1:11] + e[14:26] + e[28:])
        else:
            if parts:
                name = b"".join(parts).decode("utf-16le").split("\0")[0].rstrip("\uffff")
                parts.clear()
            else:
                name = ".".join(p.decode("cp437").strip() for p in [e[:8], e[8:11]]).rstrip(".") or "."
                if e[:2] == b"..":
                    name = ".."
            if not e[11] & 8:
                # Hundredths, creation time/date, access date, modify time/date.
                child = number(e[26:28] + e[20:22]) if e[11] & 16 else None
                yield name, (e[13:20] + e[22:26]).hex(), child, 0


def exfat_entries(rows):
    for e in rows:
        if e[0] != 0x85:
            continue
        if e[1] < 2:
            raise ValueError("missing exFAT name")
        stream = next(rows, b"")
        if stream[:1] != b"\xc0":
            raise ValueError("missing exFAT stream")
        name = b"".join(next(rows, b"")[2:] for _ in range(e[1] - 1))
        if len(name) < 2 * stream[3]:
            raise ValueError("short exFAT name")
        child = number(stream[20:24]) if e[4] & 16 else None
        length = number(stream[24:32]) if stream[1] & 2 else 0
        # All three time/date pairs, two hundredths and three UTC offsets.
        yield name[:2 * stream[3]].decode("utf-16le"), e[8:25].hex(), child, length


def dates(image):
    with image.open("rb") as card:
        def read(at, n):
            card.seek(at)
            data = card.read(n)
            if len(data) != n:
                raise ValueError("short card image")
            return data

        start = 0
        boot = read(0, 512)
        if boot[3:11] != b"EXFAT   " and boot[11:13] != b"\0\2":
            start = number(boot[454:458]) * 512
            boot = read(start, 512)
        fixed = 0
        if boot[3:11] == b"EXFAT   " and boot[108] == 9:
            width, end, decode = 4, 0xfffffff8, exfat_entries
            block = 512 << boot[109]
            fat = start + number(boot[80:84]) * 512
            data = start + number(boot[88:92]) * 512
            root = number(boot[96:100])
        elif boot[11:13] == b"\0\2" and boot[13]:
            fixed = number(boot[17:19]) * 32
            width, end, decode = (2, 0xfff8, fat_entries) if fixed else (4, 0xffffff8, fat_entries)
            block = boot[13] * 512
            fat = start + number(boot[14:16]) * 512
            tables = number(boot[22:24] if fixed else boot[36:40]) * boot[16]
            data = fat + tables * 512 + fixed
            root = 0 if fixed else number(boot[44:48])
        else:
            raise ValueError("unsupported card image")

        seen = set()

        def blocks(cluster, length):
            if cluster == 0 and fixed:
                yield read(data - fixed, fixed)
                return
            while 2 <= cluster < end:
                if cluster in seen:
                    raise ValueError("reused directory cluster")
                seen.add(cluster)
                yield read(data + (cluster - 2) * block, block)
                if length:
                    if length <= block:
                        return
                    cluster += 1
                    length -= block
                else:
                    cluster = number(read(fat + width * cluster, width)) & (end | 7)

        def rows(cluster, length):
            for sector in blocks(cluster, length):
                for i in range(0, len(sector), 32):
                    if not sector[i]:
                        return
                    yield sector[i:i + 32]

        result = {}

        def visit(cluster, length, path):
            for name, stamp, child, size in decode(rows(cluster, length)):
                full = path + "/" + name.casefold()
                # Screenshot names contain millis since boot.
                key = re.sub(r"^/screenshots/screenshot-\d+\.bmp$", "/screenshots/screenshot-*.bmp", full)
                result.setdefault(key, []).append(stamp)
                if child and name not in (".", ".."):
                    visit(child, size, full)

        visit(root, 0, "")
        return result


def differences(reference, candidate):
    return sorted(k for k in reference.keys() | candidate.keys() if reference.get(k) != candidate.get(k))
