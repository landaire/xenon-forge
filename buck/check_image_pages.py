"""Fails unless the image of a module has exactly the given pages.

Usage: check_image_pages.py XEX PAGE...

PAGE is code, data or read-only, in the order of the addresses. The first page
holds the headers of the image and is read-only.
"""

import struct
import sys

SECURITY_INFO = 0x10
PAGE_COUNT = 0x180
PAGES = 0x184
PAGE_LEN = 24
KINDS = {1: "code", 2: "data", 3: "read-only"}


def pages(xex):
    """The kinds of the image's pages, as the XEX header lists them for the loader."""
    if xex[:4] != b"XEX2":
        raise SystemExit("error: not a XEX file")
    (info,) = struct.unpack_from(">I", xex, SECURITY_INFO)
    (count,) = struct.unpack_from(">I", xex, info + PAGE_COUNT)
    kinds = []
    for index in range(count):
        # The kind is in the low 4 bits, and the number of pages above them.
        (word,) = struct.unpack_from(">I", xex, info + PAGES + index * PAGE_LEN)
        kinds += [KINDS.get(word & 0xF, "unknown")] * (word >> 4)
    return kinds


def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__.strip())
    _, path, *expected = sys.argv
    with open(path, "rb") as file:
        actual = pages(file.read())
    if actual != expected:
        print(f"error: the image of {path} has the pages {actual}, expected {expected}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
