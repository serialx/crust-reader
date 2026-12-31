"""Exercise the fork server and the compiler driver used by host oracles."""
import fcntl
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest

from fork_cases import fork_cases


class HostHelpers(unittest.TestCase):
    def setUp(self):
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()

    def test_requests(self):
        with fork_cases(PROGRAM, env=dict(os.environ, PROBE='first')) as run:
            with self.assertRaises(TypeError):
                run([], env={}, timeout=5)
            with self.assertRaisesRegex(ValueError, 'embedded NUL'):
                run(['a\0b'], timeout=5)
            large = run(['large'], timeout=5)
            self.assertEqual(large.stdout, b'x' * 200000)
            self.assertEqual(large.stderr, b'stderr')
            for cwd in (self.work, Path.cwd()):
                result = run(['ok'], cwd=cwd, timeout=5)
                self.assertEqual(result.returncode, 0)
                self.assertEqual(result.stdout, os.fsencode(f'ok 1 first {cwd}'))
                self.assertEqual(result.stderr, b'stderr')
            empty = run([], timeout=5)
            self.assertEqual((empty.returncode, empty.stdout, empty.stderr), (17, b'', b''))
            self.assertEqual(run(['signal'], timeout=5).returncode, -signal.SIGTERM)
            self.assertEqual(run(['again'], timeout=None).stdout, os.fsencode(f'again 1 first {Path.cwd()}'))

    def test_merged(self):
        with fork_cases(PROGRAM, env=dict(os.environ, PROBE='second'), merge_stderr=True) as run:
            result = run(['ok'], cwd=self.work, timeout=5)
            self.assertEqual(result.stdout, os.fsencode(f'ok 1 second {self.work}stderr'))
            self.assertIsNone(result.stderr)

    def test_timeout(self):
        with self.assertRaises(subprocess.TimeoutExpired), fork_cases(PROGRAM) as run:
            run(['slow'], cwd=self.work, timeout=1)
        # The child holds this lock until it dies. It can exit slightly after the server.
        with (self.work / 'running').open() as file:
            self.assertEqual(file.read(), 'ready')
            for _ in range(100):
                try:
                    fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    return
                except BlockingIOError:
                    time.sleep(0.01)
            self.fail('child still running after timeout')

    def test_request_limits(self):
        for args in (['x' * 65536], ['x'] * 127):
            with self.subTest(count=len(args)), self.assertRaises(subprocess.CalledProcessError) as error:
                with fork_cases(PROGRAM) as run:
                    # The server can reject the size before the pipe accepts the whole request.
                    with self.assertRaises((RuntimeError, BrokenPipeError)):
                        run(args, timeout=5)
            self.assertEqual(error.exception.returncode, 2)

    def test_broken_request_pipe(self):
        with self.assertRaises(subprocess.CalledProcessError) as error, fork_cases(PROGRAM) as run:
            # Wait for EOF after the server rejects too many arguments.
            with self.assertRaises(RuntimeError):
                run(['x'] * 127, timeout=5)
            # Closing stdin will retry this buffered write.
            with self.assertRaises(BrokenPipeError):
                run(['again'], timeout=5)
        self.assertEqual(error.exception.returncode, 2)

    def test_compiler(self):
        driver = Path(__file__).resolve().with_name('host_cxx.py')
        command = [sys.executable, driver, 'c++', '-std=c++20', 'main.cpp', '-o', 'probe']
        source = self.work / 'main.cpp'
        for cache in ('0', ''):
            with self.subTest(cache=cache):
                options = dict(cwd=self.work, env=dict(os.environ, CRUST_CCACHE=cache))
                for code in (17, 23):
                    source.write_text(f'int main() {{ return {code}; }}\n')
                    subprocess.run(command, check=True, **options)
                    self.assertEqual(subprocess.run([self.work / 'probe']).returncode, code)
                source.write_text('#error deliberate_compile_failure\n')
                for _ in range(2):
                    failed = subprocess.run(command, capture_output=True, **options)
                    self.assertNotEqual(failed.returncode, 0)
                    self.assertIn(b'deliberate_compile_failure', failed.stderr)


if __name__ == '__main__':
    PROGRAM = Path(sys.argv.pop(1)).resolve()
    unittest.main()
