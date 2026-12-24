"""Copies the parts of an installed Xbox 360 SDK that builds use into OUTPUT.

Usage: import_xdk.py [--sha256 DIGEST] ROOT OUTPUT

ROOT is the directory of the installed SDK, `[xbox360] xdk_root`. The copy has
the C and C++ compiler, the linker and ImageXex (bin/win32), the headers
(include/xbox) and the release libraries (lib/xbox). Debug, instrumented and
link-time code generation variants of a library stay out.

Buck2 sees only the settings, not the files behind them. DIGEST, `[xbox360]
xdk_root_sha256`, names the files, so that a build never uses others unnoticed.
It is the SHA-256 of the list of the copied files, one `sha256sum` line for
each, sorted by path. A missing or different digest fails with the right one.
"""

import argparse
import hashlib
import os
import re
import shutil
import sys
from pathlib import Path

# The programs that builds run, and the libraries that these load.
TOOLS = re.compile(
    r"(cl|link|imagexex|mspdbsrvx)\.exe|(c1|c1xx|c2|cklibver|tlbref|(atl|msdis|msobj|mspdb|msvcp|msvcr|pgodb)\w*)\.dll",
    re.IGNORECASE,
)
TOOL_DIRECTORY = "bin/win32"
# The messages of the compiler; without them it does not start.
MESSAGE_DIRECTORY = "bin/win32/1033"
HEADER_DIRECTORY = "include/xbox"
LIBRARY_DIRECTORY = "lib/xbox"
VARIANT_SUFFIXES = ("d", "i", "ltcg", "ltcgi")
REQUIRED = ["bin/win32/cl.exe", "bin/win32/link.exe", "bin/win32/imagexex.exe", "include/xbox/xtl.h"]


def is_variant(name, names):
    """Whether library `name` is a build variant of another one in `names`."""
    stem = name.removesuffix(".lib")
    return any(stem.endswith(suffix) and stem.removesuffix(suffix) + ".lib" in names for suffix in VARIANT_SUFFIXES)


def sdk_files(root):
    """The files to copy, by their paths in lower case, as the names in an SDK
    differ in case between releases."""
    files = {}

    def add(directory, path):
        files[(directory + "/" + path.relative_to(root / directory).as_posix()).lower()] = path

    for path in (root / TOOL_DIRECTORY).iterdir():
        if TOOLS.fullmatch(path.name):
            add(TOOL_DIRECTORY, path)
    for path in (root / MESSAGE_DIRECTORY).iterdir():
        if path.is_file():
            add(MESSAGE_DIRECTORY, path)
    for path in (root / HEADER_DIRECTORY).rglob("*"):
        if path.is_file():
            add(HEADER_DIRECTORY, path)
    libraries = {path.name.lower(): path for path in (root / LIBRARY_DIRECTORY).iterdir() if path.is_file()}
    for name, path in libraries.items():
        if name.endswith(".lib") and not is_variant(name, libraries):
            add(LIBRARY_DIRECTORY, path)
    return files


def copy(source, destination):
    """Copies `source` and returns the SHA-256 of its content."""
    digest = hashlib.sha256()
    destination.parent.mkdir(parents=True, exist_ok=True)
    with open(source, "rb") as reader, open(destination, "wb") as writer:
        while chunk := reader.read(1 << 20):
            digest.update(chunk)
            writer.write(chunk)
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--sha256")
    parser.add_argument("root", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()

    try:
        files = sdk_files(options.root)
    except OSError as error:
        return f"[xbox360] xdk_root is {options.root}, which is not an installed Xbox 360 SDK: {error}"
    missing = [path for path in REQUIRED if path not in files]
    if missing:
        return f"[xbox360] xdk_root is {options.root}, which has no {', '.join(missing)}"

    shutil.rmtree(options.output, ignore_errors=True)
    listing = "".join(f"{copy(files[path], options.output / path)}  {path}\n" for path in sorted(files))
    digest = hashlib.sha256(listing.encode()).hexdigest()
    if digest == options.sha256:
        return 0

    reason = "does not match these files" if options.sha256 else "is not set"
    return (
        f"[xbox360] xdk_root_sha256 {reason}. To build with the SDK in {options.root}, "
        f"set in .buckconfig.local:\n\n[xbox360]\n  xdk_root_sha256 = {digest}"
    )


if __name__ == "__main__":
    sys.exit(main())
