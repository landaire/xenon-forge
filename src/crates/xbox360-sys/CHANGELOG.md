# Changelog

## 0.3.0

Breaking:

- The module `lib_index` with `XBOXKRNL`, `XAM` and `XBDM` is gone. Every import names its library itself.

New:

- The imports of the kernel and XAM are generated from descriptions of all their exports.
- Imports of modules other than the kernel, XAM and XBDM.
- The crate needs no other files of its repository to build.
