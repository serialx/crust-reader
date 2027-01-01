"""Check the FAT32 partition of an emulator capture with the host's read-only checker."""
import errno
import os
from pathlib import Path
import struct
import subprocess
import tempfile


def partition(file):
    boot = file.read(512)
    if len(boot) != 512 or boot[510:] != b"\x55\xaa":
        raise ValueError("missing card signature")
    size = os.fstat(file.fileno()).st_size
    if boot[82:90] == b"FAT32   ":
        return 0, size
    start, sectors = struct.unpack_from("<II", boot, 454)
    if boot[450] not in {0x0B, 0x0C} or not start or not sectors or (start + sectors) * 512 > size:
        raise ValueError("expected a FAT32 partition inside the card")
    return start * 512, sectors * 512


def extract(image, volume):
    # The emulator makes a sparse disk with an MBR. fsck_msdos takes
    # a volume, so copy allocated ranges at their partition offsets.
    with image.open("rb", buffering=0) as src, volume.open("xb", buffering=0) as dst:
        start, size = partition(src)
        dst.truncate(size)
        end = start + size
        cursor = start
        while cursor < end:
            try:
                cursor = src.seek(cursor, os.SEEK_DATA)
            except OSError as error:
                if error.errno == errno.ENXIO:
                    break
                raise
            if cursor >= end:
                break
            boundary = min(end, src.seek(cursor, os.SEEK_HOLE))
            src.seek(cursor)
            dst.seek(cursor - start)
            while cursor < boundary:
                data = src.read(min(1024 * 1024, boundary - cursor))
                if not data or dst.write(data) != len(data):
                    raise OSError("short copy of card partition")
                cursor += len(data)


def check(image):
    with tempfile.TemporaryDirectory(dir=image.parent) as scratch:
        volume = Path(scratch) / "volume.img"
        extract(image, volume)
        return subprocess.run(["/sbin/fsck_msdos", "-n", volume], capture_output=True, text=True, timeout=90)
