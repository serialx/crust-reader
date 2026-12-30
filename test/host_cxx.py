"""Compile the host oracles' C++ sources through the host build's optional cache."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
from compiler_cache import find_ccache


def build(command):
    cache = find_ccache()
    if not cache:
        subprocess.run(command, check=True)
        return
    env = dict(os.environ, CCACHE_BASEDIR=str(ROOT), CCACHE_COMPILERCHECK='content')
    compiler, *args = map(str, command)
    cached = [cache, compiler]
    if '-g' in args:
        # Keep the worktree out of the debug compilation directory and cache key.
        cached.append(f'-fdebug-prefix-map={ROOT}=.')
    if '-c' in args:
        subprocess.run([*cached, *args], check=True, env=env)
        return

    # These drivers pass common flags and plain source/object/archive paths
    # followed by -o EXE. Compile one unit per key, then link in input order.
    if args[-2] != '-o':
        raise ValueError('expected -o EXE at the end of the host oracle command')
    inputs = [arg for arg in args[:-2] if not arg.startswith('-') and arg.endswith(('.cpp', '.c', '.a', '.o'))]
    flags = [arg for arg in args[:-2] if arg not in inputs]
    with tempfile.TemporaryDirectory() as directory:
        link = []
        for index, source in enumerate(inputs):
            if source.endswith(('.a', '.o')):
                link.append(source)
                continue
            obj = Path(directory) / f'{index}.o'
            subprocess.run([*cached, *flags, '-c', source, '-o', obj], check=True, env=env)
            link.append(obj)
        subprocess.run([compiler, *flags, *link, *args[-2:]], check=True)


if __name__ == '__main__':
    try:
        build(sys.argv[1:])
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
