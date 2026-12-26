"""Compare the original and production readers on the SIZE-O corpus and all patterns.

The optional host dictionary is read in place. No generated word list is checked in.
Run from any directory with the repository Rust toolchain and RUSTC_BOOTSTRAP=1.
"""
import argparse
from pathlib import Path
import random
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LAYOUT = ROOT / "rust/crates/xp-layout"
FROZEN = HERE / "frozen/data/hyph"


def children(blob):
    # Original Hypher byte transitions. Keep path multiplicity through shared nodes.
    root = int.from_bytes(blob[:4], "big")
    nodes = {}
    todo = [root]
    while todo:
        a = todo.pop()
        if a in nodes:
            continue
        header = blob[a]
        p = a + 1
        stride = max((header >> 5) & 3, 1)
        size = header & 31
        if size == 31:
            size = blob[p]
            p += 1
        terminal = bool(header & 128)
        p += 2 * terminal
        labels = blob[p:p+size]
        p += size
        edges = []
        for label in labels:
            delta = int.from_bytes(blob[p:p+stride], "big", signed=stride < 3)
            child = a + delta - ((1 << 23) if stride == 3 else 0)
            edges.append((label, child))
            todo.append(child)
            p += stride
        nodes[a] = terminal, edges
    return root, nodes


def walks(root, nodes, rng):
    # SIZE-O words.py uses one random stream across the sorted languages.
    for _ in range(60000):
        word = bytearray()
        while len(word) < rng.randint(6, 24):
            a = root
            for _ in range(rng.randint(2, 9)):
                edges = nodes[a][1]
                if not edges:
                    break
                label, a = rng.choice(edges)
                if word and label == 46:
                    break
                word.append(label)
        try:
            yield word.replace(b".", b"").decode()
        except UnicodeDecodeError:
            pass


def patterns(root, nodes):
    todo = [(root, b"")]
    while todo:
        a, path = todo.pop()
        terminal, edges = nodes[a]
        if terminal:
            yield path.decode()
        for label, child in edges:
            todo.append((child, path + bytes([label])))


def corpus(file, dictionary):
    rng = random.Random(1)
    words = []
    if dictionary.is_file():
        words = [s.strip().lower() for s in dictionary.read_text().splitlines() if s.strip().isalpha()]
    gold = {}
    for path in sorted((ROOT / "test").rglob("*yphen*")):
        if path.is_file() and path.stat().st_size < 5_000_000:
            for word in re.findall(r"[^\W\d_]{3,40}", path.read_text(errors="ignore")):
                gold[word.lower()] = None
    total = 0
    for path in sorted(FROZEN.glob("*.bin")):
        tag = path.stem
        root, nodes = children(path.read_bytes())
        sample = words[::3 if tag in ("de", "en") else 40]
        original = list(walks(root, nodes, rng)) + list(gold) + sample
        total += len(original)
        extra = {"", "a", "я", "1", "a"*65534, "ab"*34, "ab"*35, "я"*68,
                 "élégance", "e\u0301le\u0301gance", "co\u00adoperate", "can't", "abc’deF", "ab23cd"}
        n = 0
        for pattern in patterns(root, nodes):
            n += 1
            for i in range(len(pattern)+1):
                extra.update((pattern[:i], pattern[i:]))
            w = pattern.strip(".")
            pad = "аба" if tag in ("ru", "uk") else "aba"
            extra.update((pad+w+pad, w.capitalize(), w+"[12]", w+"'"+pad))
        print(tag, len(original), "SIZE-O,", n, "patterns,", len(extra), "generated", flush=True)
        for word in original + sorted(extra):
            file.write((tag + word + "\n").encode())
    print(total, "SIZE-O words", flush=True)


def run(tmp, dictionary):
    inputs = tmp / "words"
    with inputs.open("wb") as file:
        corpus(file, dictionary)
    subprocess.run(["cargo", "--config", "profile.release.lto=false", "build", "--locked", "--release", "-p", "xp-core",
                    "--target-dir", str(tmp / "target")], cwd=ROOT / "rust", check=True)
    libs = tmp / "target/release"
    source = (HERE / "compare.rs").read_text().replace("frozen/", str(HERE / "frozen")+"/")
    source = source.replace("../../rust/crates/xp-layout/", str(tmp / "layout")+"/")
    (tmp / "main.rs").write_text(source)
    shutil.copytree(LAYOUT / "src/hyphen", tmp / "layout/src/hyphen")
    shutil.copytree(LAYOUT / "data/hyph", tmp / "layout/data/hyph")
    trie = tmp / "layout/src/hyphen/trie.rs"
    clean = trie.read_text()
    compiler = ["rustc", "--edition=2021", "-O", "-C", "overflow-checks=yes", "-C", "panic=abort",
                "--extern", f"xp_core={libs}/libxp_core.rlib", "-L", f"dependency={libs}/deps", "main.rs"]
    for fault in [None, "0", "1"]:
        if fault is not None:
            # Plant faults inside the candidate's score accumulation only.
            broken, n = re.subn(r"scores\[boundary\] = [^;]+;", f"scores[boundary] = {fault};", clean)
            assert n == 1
            trie.write_text(broken)
        subprocess.run(compiler, cwd=tmp, check=True)
        with inputs.open("rb") as file:
            result = subprocess.run([tmp / "main"], stdin=file, stderr=subprocess.PIPE)
        if fault is None:
            if result.returncode:
                raise RuntimeError(result.stderr.decode())
        else:
            assert result.returncode and b"break mismatch" in result.stderr, result.stderr
            print("detected planted score", fault)

    # Expose only the scratch copy for independent checked-read probes.
    module = trie.parent / "mod.rs"
    module.write_text(module.read_text().replace("mod data;", "pub mod data;")
                      .replace("mod trie;", "pub mod trie;"))
    data = trie.parent / "data.rs"
    data.write_text(data.read_text().replace("const fn valid(", "pub const fn valid("))
    shutil.copyfile(HERE / "damage.rs", trie.parent / "damage.rs")
    trie.write_text(clean + '\n#[path = "damage.rs"] mod damage;\npub use damage::probe;\n')
    tables = sorted((LAYOUT / "data/hyph").glob("*.bin"))
    for i, original in enumerate(tables):
        blob = bytearray(original.read_bytes())
        if i % 2:
            del blob[len(blob)//2:]
        else:
            blob[-8] ^= 1
        (tmp / "layout/data/hyph" / original.name).write_bytes(blob)
    shutil.copyfile(HERE / "damaged_main.rs", tmp / "main.rs")
    subprocess.run(compiler, cwd=tmp, check=True)
    subprocess.run([tmp / "main", *tables], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dictionary", type=Path, default=Path("/usr/share/dict/words"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as scratch:
        run(Path(scratch), args.dictionary)
