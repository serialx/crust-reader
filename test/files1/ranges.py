"""Exercise the C3 index bound without a two-gigabyte host fixture."""
from pathlib import Path
import subprocess
import tempfile

import check


def larger():
    for size in (513, 1024, 4095, 16384):
        yield ["01.jpg" if i % 2 else "1.JPG" for i in range(size)]
        yield [str(min(i, size - i)) + ".bmp" for i in range(size)]
        yield ["x" + str(i) for i in range(size)]


def limits(work):
    # Compile the private range stack and its test together. No product hooks.
    body = (check.FILES / "storage/order.rs").read_text()
    begin = body.index("const INSERTION_LIMIT:")
    end = body.index("fn partition(")
    probe = work / "limits.rs"
    probe.write_text((check.HERE / "ranges.rs").read_text() + body[begin:end])
    subprocess.run(["rustc", "--edition=2021", probe, "-o", work / "limits-probe"],
                   cwd=check.ROOT / "rust", check=True)
    subprocess.run([work / "limits-probe"], check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        limits(path)
        check.native(path)
        check.harness(path)
        data = "".join(" ".join(names) + "\n" for names in larger()).encode()
        trace = subprocess.check_output([path / "probe"], input=data)
        if trace != (check.HERE / "trace.txt").read_bytes():
            raise AssertionError("card call order or result changed")
        print("12 additional board permutations through 16384 pointers")
