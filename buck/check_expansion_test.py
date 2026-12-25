"""Tests of check_expansion.py with small ELF files."""

import struct
import unittest

import check_expansion
from check_expansion import SHF_ALLOC, SHF_WRITE, SHT_REL, SHT_RELA

SHT_PROGBITS = 1
SHF_EXECINSTR = 4


def elf(*sections):
    """An ELF file with the headers of `sections`: name, type, flags and size."""
    header_size = 0x40
    names = b"\0"
    entries = []
    for name, kind, flags, size in [*sections, (".shstrtab", 3, 0, 0)]:
        entries.append((len(names), kind, flags, 0, header_size, size, 0, 0, 0, 0))
        names += name.encode() + b"\0"
    header = bytearray(header_size)
    header[:6] = b"\x7fELF\x02\x02"
    struct.pack_into(">Q", header, 0x28, header_size + len(names))
    struct.pack_into(">HHH", header, 0x3A, header_size, len(entries), len(entries) - 1)
    return bytes(header) + names + b"".join(struct.pack(">IIQQQQIIQQ", *entry) for entry in entries)


class CheckExpansion(unittest.TestCase):
    CODE = (".text", SHT_PROGBITS, SHF_ALLOC | SHF_EXECINSTR, 16)

    def test_accepts_code_without_addresses(self):
        # The linker writes the last ones into every position-independent file.
        dynamic = (".dynamic", 6, SHF_ALLOC | SHF_WRITE, 0x60)
        empty = (".rela.dyn", SHT_RELA, SHF_ALLOC, 0)
        debug = (".rela.debug_info", SHT_RELA, 0, 24)
        self.assertIsNone(check_expansion.problem(elf(self.CODE, dynamic, empty, debug)))

    def test_refuses_an_address(self):
        for kind in (SHT_RELA, SHT_REL):
            message = check_expansion.problem(elf(self.CODE, (".rela.dyn", kind, SHF_ALLOC, 24)))
            self.assertIn("address of its own", message)

    def test_refuses_writable_data(self):
        writable = (".text", SHT_PROGBITS, SHF_ALLOC | SHF_EXECINSTR | SHF_WRITE, 16)
        self.assertIn("writable data", check_expansion.problem(elf(writable)))


if __name__ == "__main__":
    unittest.main()
