"""Decode public PNGs through the C3 viewer's packed output."""
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(root / 'scripts'), str(root / 'test/image_golden')]
import generate_device_control_fixtures as fixtures
import png_cases

cases = {
    'pattern': fixtures.png(128, 96, fixtures.pattern_pixels()),
    'single-row': png_cases.png(height=1),
    'small-rgb': png_cases.png(),
    'palette': png_cases.png(color=3),
    'alpha': png_cases.png(color=6),
    'odd-gray': fixtures.png(129, 300, bytes(range(129)) * 300),
    'large-gray': fixtures.png(1056, 1584, bytes([85, 255]) * (528 * 1584)),
}
with tempfile.TemporaryDirectory() as directory:
    failed = []
    for name, data in cases.items():
        path = Path(directory) / (name + '.png')
        path.write_bytes(data)
        if subprocess.run([sys.argv[1], 'ViewerPng', path]).returncode:
            failed.append(name)
    if failed:
        sys.exit('Failed viewer PNGs: ' + ', '.join(failed))
