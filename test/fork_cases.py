"""Run isolated oracle children without loading the same executable for every case."""
from contextlib import contextmanager, suppress
import os
import select
import signal
import struct
import subprocess
import tempfile


@contextmanager
def fork_cases(binary, *, env=None, merge_stderr=False):
    # A child can emit more than a pipe buffer before the parent reports its
    # wait status. Reuse seekable captures, independently of the case directory.
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        streams = [out] if merge_stderr else [out, err]
        command = [binary, '--fork-cases', str(out.fileno()), str(streams[-1].fileno())]
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              pass_fds=tuple(f.fileno() for f in streams), env=env, start_new_session=True) as server:
            def run(args, *, cwd='.', timeout):
                fields = [os.fsencode(arg) for arg in [cwd, *args]]
                if any(b'\0' in field for field in fields):
                    raise ValueError('embedded NUL in oracle request')
                data = b'\0'.join(fields) + b'\0'
                for stream in streams:
                    stream.seek(0)
                    stream.truncate()
                server.stdin.write(struct.pack('=I', len(data)) + data)
                server.stdin.flush()
                if not select.select([server.stdout], [], [], timeout)[0]:
                    os.killpg(server.pid, signal.SIGKILL)
                    raise subprocess.TimeoutExpired([binary, *args], timeout)
                status = server.stdout.readline()
                if not status:
                    raise RuntimeError(f'{binary} stopped before reporting a case result')
                for stream in streams:
                    stream.seek(0)
                return subprocess.CompletedProcess([binary, *args], os.waitstatus_to_exitcode(int(status)),
                                                   out.read(), None if merge_stderr else err.read())

            yield run
            # Closing can retry a buffered write after the server rejected a request.
            with suppress(BrokenPipeError):
                server.stdin.close()
            if server.wait():
                raise subprocess.CalledProcessError(server.returncode, command)
