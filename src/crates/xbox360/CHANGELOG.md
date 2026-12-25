# Changelog

## 0.3.0

Breaking:

- `console::ConsoleType` is now `console::KitType`.
- `time::FileTime::INTERVALS_PER_SECOND` is private.
- The raw bindings in `sys` are those of `xbox360-sys` 0.3.0.

New:

- `dashlaunch`: the installed DashLaunch and the kernel functions that it patches.
- `directory`: directory listings.
- `expansion`: installing and calling kernel and hypervisor expansions.
- `memory`, `physical_memory` and `virtual_memory`: allocators for physical and virtual memory. `pool::PoolAllocator` implements `Allocator`.
- `module::resource`: the files that a XEX embeds.
- `smc`: messages to the system management controller, for temperatures, fan speeds, the ring of light and the reason for power-up.
- `sync::CriticalSection`, and `atomic::AtomicU64`.
- `xam`: media, music, network, notifications, profiles, resources, titles and downloads.

The modules are now crates of their own (`xbox360-atomic`, `xbox360-status`, `xbox360-sync`, `xbox360-system`, `xbox360-thread`, `xbox360-time` and `xbox360-xam`), which `xbox360` exports under the same names as before.
