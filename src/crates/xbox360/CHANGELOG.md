# Changelog

## 0.3.0 (not released yet)

Breaking:

- `console::ConsoleType` is now `console::KitType`, with a variant `Retail`. Its `from_hardware_flags` returns an `Option`, `None` when no flag names a kit.
- `time::FileTime::INTERVALS_PER_SECOND` is private.
- `time::TimebaseFrequency::hertz` returns a `NonZeroU64`.
- The crate needs Rust 1.100.
- The raw bindings in `sys` are those of `xbox360-sys` 0.3.0.

New:

- `dashlaunch`: the installed DashLaunch and the kernel functions that it patches.
- `directory`: directory listings.
- `expansion`: installing and calling kernel and hypervisor expansions.
- `physical_memory` and `virtual_memory`: allocators for physical and virtual memory. `pool::PoolAllocator` implements `Allocator`.
- `memory::synchronize_executable`, for code that a title writes.
- `module::resource`: the files that a XEX embeds.
- `smc`: messages to the system management controller, for temperatures, fan speeds, the ring of light and the reason for power-up.
- `sync::CriticalSection`, and `atomic::AtomicU64`.
- `xam`: asynchronous calls, media, music, network, notifications, profiles, resources, system settings and titles.

The modules are now crates of their own (`xbox360-atomic`, `xbox360-status`, `xbox360-sync`, `xbox360-system`, `xbox360-thread`, `xbox360-time` and `xbox360-xam`), which `xbox360` exports under the same names as before.
