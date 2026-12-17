"""Runs commands one after another and fails when any of them fails.

Usage: run_all.py COMMAND [ARGUMENT...] [-- COMMAND [ARGUMENT...]]...

Every command runs, so that one test run reports each failure.
"""

import subprocess
import sys


def main():
    commands = [[]]
    for argument in sys.argv[1:]:
        if argument == "--":
            commands.append([])
        else:
            commands[-1].append(argument)
    if not all(commands):
        raise SystemExit(__doc__.strip())
    statuses = [subprocess.run(command).returncode for command in commands]
    return 0 if all(status == 0 for status in statuses) else 1


if __name__ == "__main__":
    sys.exit(main())
