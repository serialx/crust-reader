"""rename.py BUILD EMULATOR_JSON OUT NAME : the Files screens (list, options, delete, rename keyboard) in one theme.
capture.py of the harness with a heap mark after each picture and the ordered panel bytes."""
import json, subprocess, sys
from pathlib import Path
sys.path.insert(0, 'test/ui_screens')
import capture
build, identity, out, name = sys.argv[1:]
machine, o, d, _ = name.split('-', 3)
plugin = json.loads(Path(identity).read_text())['wire_plugin']
plain = capture.steps_for
capture.steps_for = lambda *a, **k: [x for s in plain(*a, **k) for x in ([s, 'heap:' + s[5:]] if s.startswith('shot:') else [s])]
class Popen(subprocess.Popen):
    def __init__(self, args, *rest, **kwargs):
        if isinstance(args, list) and args[1:2] == ['run'] and '--out' in args:
            case = Path(str(args[args.index('--out') + 1])).resolve().parent
            args = args + ['--qemu-arg=-plugin', f'--qemu-arg={plugin},out={case}/wire.txt']
        super().__init__(args, *rest, **kwargs)
subprocess.Popen = Popen
sys.argv = ['capture.py', '--build', build, '--emulator-identity', identity, '--out', out, '--machines', machine,
            '--orientations', o[1:], '--dark', d[1:], '--themes', name[-1], '--groups', 'files',
            '--gdb', str(Path(__file__).resolve().parent.parent / 'keep/gdb-wrapper')]
capture.main()
