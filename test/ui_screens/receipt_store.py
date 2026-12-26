"""Machine-local, immutable parent captures. Serialize a miss through publication."""
import contextlib
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts'))
from gate_store import clone, digest, inventory, key_digest


class Receipts:
    def __init__(self, directory):
        self.root = directory.resolve() / 'v1'
        self.root.mkdir(parents=True, exist_ok=True)

    @contextlib.contextmanager
    def hold(self, name, wait=True):
        # A bounded number of persistent lock files. Never unlink an open lock.
        with (self.root / (name[:3] + '.lock')).open('a') as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | (0 if wait else fcntl.LOCK_NB))
            except BlockingIOError:
                yield False
                return
            yield True

    def restore(self, key, dest):
        """Caller holds the key. Verify the actual copy before exposing it."""
        path = self.root / key_digest(key)
        if not path.is_dir():
            return None
        try:
            index = path / 'index.json'
            checksum = digest(index)
            if checksum != (path / 'sha256').read_text():
                raise ValueError('index digest mismatch')
            meta = json.loads(index.read_bytes())
            if meta['key'] != key or not meta['files'] or (path / 'data').is_symlink():
                raise ValueError('invalid key or inventory')
            with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
                copy = Path(tmp) / 'copy'
                clone(path / 'data', copy)
                if inventory(copy) != meta['files']:
                    raise ValueError('missing or damaged files')
                copy.rename(dest)
            os.utime(path)
            return checksum
        except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
            print(f'Refusing receipt {path}: {error}', file=sys.stderr)
            return None

    def publish(self, key, src):
        """Replace a damaged entry only after a successful new capture, under hold()."""
        dest = self.root / key_digest(key)
        with tempfile.TemporaryDirectory(dir=self.root) as tmp:
            entry = Path(tmp) / 'entry'
            entry.mkdir()
            clone(src, entry / 'data')
            files = inventory(src)
            if inventory(entry / 'data') != files:
                raise ValueError('receipt changed during publication')
            index = entry / 'index.json'
            index.write_text(json.dumps(dict(key=key, files=files), sort_keys=True))
            checksum = digest(index)
            (entry / 'sha256').write_text(checksum)
            if dest.exists():
                dest.rename(Path(tmp) / 'old')
            entry.rename(dest)
            return checksum

    def gc(self, limit):
        """Limit logical file bytes, oldest access first. Skip active captures."""
        entries = []
        for path in self.root.iterdir():
            if not re.fullmatch('[0-9a-f]{64}', path.name) or path.is_symlink():
                continue
            with contextlib.suppress(FileNotFoundError):
                stamp = path.stat().st_mtime_ns
                size = sum(p.stat().st_size for p in path.rglob('*') if p.is_file())
                entries.append((stamp, path, size))
        total = sum(size for _, _, size in entries)
        for stamp, path, size in sorted(entries):
            if total <= limit:
                break
            with self.hold(path.name, wait=False) as held:
                if held and path.is_dir() and path.stat().st_mtime_ns == stamp:
                    shutil.rmtree(path)
                    total -= size
        return total
