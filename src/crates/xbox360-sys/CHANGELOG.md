# Changelog

## 0.3.0 (not released yet)

Breaking:

- The module `lib_index` with `XBOXKRNL`, `XAM` and `XBDM` is gone. Every import names its library itself.
- The macros `import_thunk!`, `import_thunk_stack!` and `import_variable!` are gone. `xbox360-bindgen` generates the thunks of your own imports, `thunks_asm!` assembles them, and `declare_import!` and `declare_import_variable!` declare them.
- `KeQueryPerformanceFrequency` and `KeGetPMWRegister` return a `u64`.
- `KeInsertQueueDpc`, `MmIsAddressValid` and `RtlTryEnterCriticalSection` return a `Boolean`, no longer a `Boolean8`.
- These functions return nothing: `HalOpenCloseODDTray`, `HalSendSMCMessage`, `KeSetPMWRegister`, `KeSetPRVRegister`, `MmDbgReleaseAddress`, `NetDll_XHttpShutdown`, `RtlInitializeCriticalSectionAndSpinCount`, `VdWriteDVERegisterUlong` and `XeKeysGetStatus`.
- `IoSynchronousDeviceIoControlRequest` has no last argument (`bool`).
- `DbgPrint` is variadic: `unsafe extern "C" fn(*const u8, ...) -> u32`.
- `KeContextFromKframes` takes a `*mut KtrapFrame` and a `*mut Context`, and returns nothing.
- `HardwareBootFlags::FROM_DISC` is now `HardwareBootFlags::CDROM_SYSTEM_ROOT`.
- `load64`, `store64`, `fetch_add64` and `compare_exchange64` of `interlocked` are Rust functions, no longer `extern "C"`.

New:

- The imports of the kernel and XAM are generated from descriptions of all their exports.
- Imports of modules other than the kernel, XAM and XBDM.
- The crate needs no other files of its repository to build.
