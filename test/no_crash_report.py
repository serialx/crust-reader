#!/usr/bin/env python3
"""Run a command whose crashing children do not start the system crash reporter.

Several host tests abort on purpose. The kernel then hands the process to
ReportCrash (macOS) or to the program in core_pattern (Linux), which costs far
more than the test. Exit codes and signals stay the same. The setting covers
this command and its children only and needs no privileges.
"""
import ctypes
import os
import resource
import sys

EXC_MASK_CRASH = 1 << 13  # mach/exception_types.h
EXCEPTION_DEFAULT = 1  # mach/exception_types.h


def disable_reports():
    if sys.platform == "darwin":
        # Children inherit the task's exception ports. No port, no report.
        libc = ctypes.CDLL(None)
        task = ctypes.c_uint32.in_dll(libc, "mach_task_self_")
        if libc.task_set_exception_ports(task, EXC_MASK_CRASH, 0, EXCEPTION_DEFAULT, 0):
            return False
    elif sys.platform == "linux":
        # fs/coredump.c: a pipe in core_pattern ignores the limit, except the
        # value 1, which aborts the dump before the helper starts.
        try:
            resource.setrlimit(resource.RLIMIT_CORE, (1, resource.getrlimit(resource.RLIMIT_CORE)[1]))
        except (OSError, ValueError):
            return False
    return True


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("usage: no_crash_report.py COMMAND [ARGUMENT ...]")
    if not disable_reports():
        print("no_crash_report: crash reports stay enabled", file=sys.stderr)
    os.execvp(sys.argv[1], sys.argv[1:])
