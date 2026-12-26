"""Compare the native cover adapters and Rust on identical files and targets."""
from pathlib import Path
from statistics import median
import subprocess
import sys
import tarfile
import tempfile
from run import ROOT, unpack


def compare(a, b):
    # Renderer getters can be sampled once for a prepared plane.
    for key in ('status', 'frame', 'cache_exists', 'cache', 'cache_bytes'):
        if a[key] != b[key]:
            raise ValueError(key)


def check_faults(record):
    for key in ('status', 'frame', 'cache'):
        try:
            compare(record, {**record, key: None})
        except ValueError as error:
            assert str(error) == key
        else:
            raise RuntimeError(f'missed planted {key} error')


def main(old, new):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        with tarfile.open(ROOT / 'corpus.tar.gz') as archive:
            archive.extractall(root, filter='data')
        images = sorted(root.iterdir())
        for name in ('RGBA-37x29.png', 'rgb-801x601-2-0.jpg', 'gif-37x29-0-0.gif'):
            path = root / name
            data = path.read_bytes()
            for prefix, payload in [('cut', data[:len(data)//2]), ('bad', bytes(8) + data[8:])]:
                altered = root / (prefix + name)
                altered.write_bytes(payload)
                images.append(altered)
        samples = {old: [0]*3, new: [0]*3}
        totals = {old: 0, new: 0}
        cpu = {old: 0, new: 0}
        count = 0
        for image in images:
            for variant in range(14):
                for orientation in range(4):
                    target = orientation + 4 * (variant % 12)
                    results = []
                    for exe in (old, new):
                        run = subprocess.run([exe, image, root/'out.pxc', str(variant), str(target)],
                                             capture_output=True, check=True)
                        results.append(unpack(run.stdout))
                        for line in run.stderr.splitlines():
                            if line.startswith(b'PIC_CPU '):
                                ticks = list(map(int, line.split()[1:]))
                                assert len(ticks) == 3
                                cpu[exe] += median(ticks)
                            if line.startswith(b'PIC_NS '):
                                times = list(map(int, line.split()[1:]))
                                assert len(times) == 3
                                totals[exe] += median(times)
                                for i, ns in enumerate(times):
                                    samples[exe][i] += ns
                    try:
                        compare(*results)
                    except ValueError as error:
                        raise RuntimeError((image.name, variant, target, error)) from error
                    if count == 0:
                        check_faults(results[0])
                    count += 1
        print(count, 'matched, three planted changes caught')
        for exe, times in samples.items():
            assert min(times) > 0 and cpu[exe] > 0
            print(exe, times, 'median total ns', median(times), 'sum of per-input medians ns', totals[exe],
                  'sum of per-input CPU medians ns', cpu[exe])


if __name__ == '__main__':
    main(*sys.argv[1:])
