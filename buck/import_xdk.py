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

OUTPUT must not exist. It is removed again when the script fails.
"""

import argparse
import hashlib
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


def find_directory(root, directory):
    """The path of `directory`, in lower case, below `root`, whose names may
    have capitals."""
    for name in directory.split("/"):
        root = next((path for path in root.iterdir() if path.name.lower() == name), root / name)
    return root


def sdk_files(root):
    """The files to copy, by their paths in lower case, as the names in an SDK
    differ in case between releases."""
    files = {}

    def add(directory, wanted, recursive=False):
        path = find_directory(root, directory)
        found = {file for file in (path.rglob("*") if recursive else path.iterdir()) if file.is_file()}
        names = {file.name.lower() for file in found}
        for file in found:
            if wanted(file.name.lower(), names):
                files[f"{directory}/{file.relative_to(path).as_posix().lower()}"] = file

    add(TOOL_DIRECTORY, lambda name, _: TOOLS.fullmatch(name))
    add(MESSAGE_DIRECTORY, lambda name, _: True)
    add(HEADER_DIRECTORY, lambda name, _: True, recursive=True)
    add(LIBRARY_DIRECTORY, lambda name, names: name.endswith(".lib") and not is_variant(name, names))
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


def import_files(files, output, expected, root):
    """Copies `files` into the new directory `output`. Returns the message of a
    wrong digest, or 0."""
    listing = "".join(f"{copy(files[path], output / path)}  {path}\n" for path in sorted(files))
    digest = hashlib.sha256(listing.encode()).hexdigest()
    if digest == expected:
        return 0

    reason = "does not match these files" if expected else "is not set"
    return (
        f"[xbox360] xdk_root_sha256 {reason}. To build with the SDK in {root}, "
        f"set in .buckconfig.local:\n\n[xbox360]\n  xdk_root_sha256 = {digest}"
    )


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--sha256")
    parser.add_argument("root", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args(arguments)

    root, output = options.root.resolve(), options.output.resolve()
    if output == root or root in output.parents or output in root.parents:
        return f"the output {output} overlaps the SDK in {root}"
    try:
        files = sdk_files(options.root)
    except OSError as error:
        return f"[xbox360] xdk_root is {options.root}, which is not an installed Xbox 360 SDK: {error}"
    missing = [path for path in REQUIRED if path not in files]
    if missing:
        return f"[xbox360] xdk_root is {options.root}, which has no {', '.join(missing)}"

    try:
        output.mkdir(parents=True)
    except FileExistsError:
        return f"the output {output} exists"
    # From here on the directory is this script's own.
    result = None
    try:
        result = import_files(files, output, options.sha256, options.root)
    finally:
        if result != 0:
            shutil.rmtree(output)
    return result


if __name__ == "__main__":
    sys.exit(main())
