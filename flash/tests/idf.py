"""Two independent NVS readers, with synthetic fixtures only."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("nvs_flash", type=Path, help="ESP-IDF components/nvs_flash")
parser.add_argument("--generator", type=Path, help="standalone nvs_partition_gen.py")
parser.add_argument("--python", default=sys.executable, help="Python for the generator")
args = parser.parse_args()
nvs = args.nvs_flash.resolve()
generator = args.generator or nvs / "nvs_partition_generator/nvs_partition_gen.py"
tool = nvs / "nvs_partition_tool"
sys.path.insert(0, str(tool))
from nvs_parser import NVS_Partition

values = {1: 255, 17: -128, 2: 65000, 18: -500, 4: 123456, 20: -7, 8: 456789, 24: -1234567890}
data = bytes(range(256)) * 17

with tempfile.TemporaryDirectory() as directory:
    base = Path(directory)
    shutil.copyfile(nvs / "nvs_partition_generator/part_old_blob_format.bin", base / "legacy.bin")
    (base / "data.bin").write_bytes(data)
    rows = ["key,type,encoding,value", "fixture,namespace,,"]
    for kind, value in values.items():
        fmt = ("i" if kind & 16 else "u") + str((kind & 15) * 8)
        rows.append(f"t{kind},data,{fmt},{value}")
    rows.extend(["name,data,string,reader", "blob,file,binary,data.bin"])
    (base / "in.csv").write_text("\n".join(rows) + "\n")
    subprocess.run([args.python, generator.resolve(), "generate", "in.csv", "idf.bin", "0x5000"],
                   check=True, cwd=base)
    subprocess.run(["rustup", "run", "1.101.0", "cargo", "test", "--offline", "--locked",
                    "-p", "crust-flash", "idf_interchange", "--", "--ignored"],
                   env=dict(os.environ, NVS_FIXTURES=directory), check=True,
                   cwd=Path(__file__).resolve().parents[1])
    result = base / "rust.bin"
    subprocess.run([sys.executable, tool / "nvs_tool.py", "-i", "-d", "none", result], check=True)
    partition = NVS_Partition("rust", bytearray(result.read_bytes()))
    numbers = {}
    parts = {}
    for page in partition.pages:
        if page.is_empty:
            continue
        assert page.header["crc"]["original"] == page.header["crc"]["computed"]
        for entry in page.entries:
            if entry.state != "Written":
                continue
            crc = entry.metadata["crc"]
            assert crc["original"] == crc["computed"]
            if entry.children:
                assert crc["data_original"] == crc["data_computed"]
                raw = b"".join(c.raw for c in entry.children)[:entry.data["size"]]
                if entry.key == "blob":
                    parts[entry.metadata["chunk_index"]] = raw
                else:
                    assert entry.key == "name" and raw == b"reader\0"
            elif entry.key == "blob":
                assert entry.data["value"] == [len(data), 2, 0]
            elif entry.key == "fixture":
                assert entry.data["value"] == 1
            else:
                numbers[int(entry.key[1:])] = entry.data["value"]
    assert numbers == values and parts[0] + parts[1] == data
    print("ESP-IDF read all eight integers, string and multi-page blob")
