"""Run independent GIF cases on three servers with private captures."""
import concurrent.futures
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from fork_cases import fork_cases


def isolated(binary, jobs, timeout):
    # A timeout kills the server group. Resume with the next case in a new server.
    pending = iter(jobs)
    while True:
        try:
            with fork_cases(binary) as run:
                for key, arguments in pending:
                    yield key, run(arguments, timeout=timeout)
            return
        except subprocess.TimeoutExpired as error:
            yield key, error


def run_cases(binary, jobs, consume, timeout=None):
    jobs = list(jobs)

    def batch(start):
        # Digest the frame immediately so batches never retain raw images.
        return [consume(key, result) for key, result in isolated(binary, jobs[start::3], timeout)]

    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        for results in pool.map(batch, range(3)):
            yield from results
