"""Checks that a section of an expansion package runs wherever it is copied.

Usage: check_expansion.py ELF OUTPUT

ELF is the section, linked as a position-independent file. The linker lists in
it, as dynamic relocations, every address that would have to change with the
place of the code. The console changes nothing, so any of them is an error. So
is writable data, for which the console has no place. OUTPUT is an empty file
that exists when the check passes.
"""

import struct
import sys
from pathlib import Path

SHT_RELA = 4
SHT_REL = 9
SHF_WRITE = 1
SHF_ALLOC = 2


def sections(elf):
    """The name, type, flags and size of each section of a big-endian ELF64 file."""
    if elf[:6] != b"\x7fELF\x02\x02":
        raise ValueError("not a big-endian ELF64 file")
    (table,) = struct.unpack_from(">Q", elf, 0x28)
    entry_size, count, names_index = struct.unpack_from(">HHH", elf, 0x3A)
    headers = [struct.unpack_from(">IIQQQQ", elf, table + index * entry_size) for index in range(count)]
    names = headers[names_index][4]
    for name, kind, flags, _, _, size in headers:
        start = names + name
        yield elf[start : elf.index(b"\0", start)].decode(), kind, flags, size


def problem(elf):
    """Why the console cannot run `elf`, or None."""
    for name, kind, flags, size in sections(elf):
        if name == ".text" and flags & SHF_WRITE:
            return "it has writable data, for which the console has no place; use kernel_data_size"
        if kind in (SHT_RELA, SHT_REL) and flags & SHF_ALLOC and size:
            return "it holds an address of its own, which the console does not relocate; compute it from the program counter"
    return None


def main():
    path, output = map(Path, sys.argv[1:])
    if message := problem(path.read_bytes()):
        return f"{path.stem} section: {message}"
    output.touch()
    return 0


if __name__ == "__main__":
    sys.exit(main())
