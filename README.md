# Xenon Forge

> [!NOTE]  
> This project was entirely developed by AI agents, but human-guided by someone who knows a fair amount about the Xbox 360 and the toolchain components involved. This README was written by a human. Most other documentation was not, but this will hopefully change over time.

Xenon Forge is a buck2/LLVM-based toolchain for Xbox 360. This repo was originally intended as a PoC for getting Rust running on Xbox 360, but has since evolved into a generic toolchain.

The toolchain has three main custom things to it:

1. The Xbox 360 Xenon processor is a 64-bit processor running in 32-bit mode. LLVM doesn't really support this today, its PPC64 support is generally pretty broken, and LLVM only emits ELF32 for PPC32 binaries. To get the binaries running on an Xbox 360, we statically rewrite from ELF32 to PE then pack that as an XEX2 using [`xex-link`](/src/crates/xex-link).
2. **Optional**: For Rust, [we must patch `stdlib`](/toolchain/rust-std-xbox360) to enlighten the standard library about Rust APIs (filesystem, networking, etc.)
3. **Optional**: For proper Xenon processor support, [we have a fork of LLVM](https://github.com/llvm/llvm-project/compare/main...landaire-contrib:llvm-project:xbox360-abi-upstream-complete) which fixes some bugs in the PPC backend, adds support for PPC64-ILP32 (modeled off how MSVC emits code for Xenon), and also adds support for VMX128 instructions.

In order to use this toolchain you ONLY need [`buck2`](https://buck2.build/) for the build system, and a Rust compiler. In general, `buck2` will take care of resolving all dependencies (even the compilers), so all you need to do is run `bin/buck2` to get started.

In general I have attempted to provide prebuilt binaries (built by GitHub actions) for most components to reduce the annoyances put on you.

## Usage

This repo is intended to be consumed by other `buck2` projects as an external cell, and is not meant to be directly modified. See [`xenon-forge-template`](https://github.com/landaire/xenon-forge-template) for a project you _should_ clone and start hacking on.

As outlined [below](#components), there are quite a few components to this toolchain. The good news is: you don't have to worry about installing any of it! The build system will handle pulling _most_ dependencies on its own.

> [!NOTE]  
> **For Windows users**: this has only been tested on Windows 11 which is known to provide `tar.exe`. Older versions of Windows certainly do not, so some of these commands may not work. It is recommended that you read the [bootstrap script](/bootstrap.ps1) and fix it up to resolve `dotslash` if it doesn't work on its own. Once you resolve `dotslash` everything else should "just work".

In general, you need to use `buck2` for building. I recommend just using `bin/buck2` / `bin/buck2.cmd` as this will download the `2026-10-15` version which the project has been tested against (newer versions might have some breakage).

### Nix

If you are a `nix` user, you can use `nix develop` to set up all requirements automatically. If you use `devenv`, run `devenv allow`. Otherwise, see below.

### Non-Nix

You will need, somewhere in your `$PATH` on Unix:

- x86_64 Linux: no compiler; the clang of the pinned PPC64 LLVM compiles host C and links host executables against the C library development files and the GCC runtime objects of the host (on Fedora the `glibc-devel` and `gcc` packages)
- Other Linux hosts: `c++` (a compiler such as `gcc` or `clang`)
- macOS: Xcode command-line tools and `c++`

On Windows:

- Visual Studio Build Tools
    - Desktop development with C++
    - MSVC x64/x86 or ARM64 tools matching the host
    - Windows 10/11 SDK
- Long paths enabled
- PowerShell
- Internet access for the first build

> [!CAUTION]
> Running any of the build commands will likely download hash-pinned dependencies. See the [bootstrap scripts](/bootstrap.ps1), the [`buck2` dotdlash config](/toolchains/buck2), and [prebuilt toolchain download](https://github.com/landaire/xenon-forge/blob/c936579923a06ce3b2338cf205b4f40308c8e23c/buck/custom_toolchain.bzl#L42-L55).

On a Unix system run:

```
bin/buck2 build //src/examples/hello:hello --show-output
```

On Windows:

```
bin/buck2.cmd build //src/examples/hello:hello --show-output
```

### Build modes and code generation

Builds are in `dev` mode by default: C and C++ compile with `-O0 -g` and console Rust with `-Copt-level=0`. `release` optimizes (`-O2`, `-Copt-level=z`) and keeps debug information in the ELF; `release-no-symbols` drops it. The standard library crates are optimized in every mode. Add the mode to the target, and `ppc64-ilp32` for the PPC64-ILP32 code generation:

```
bin/buck2 build '//src/examples/hello:hello?release'
bin/buck2 build '//src/examples/hello:hello?release+ppc64-ilp32'
```

### Using it from another project

[`xenon-forge-template`](https://github.com/landaire/xenon-forge-template) has all of this already. To start with an empty folder instead:

1. Copy `bin/`, `bootstrap.sh`, `bootstrap.ps1` and `toolchains/buck2` from this repository. `bin/buck2` then downloads Buck2. Skip this if you have Buck2 installed.
2. Create `.buckconfig`:

   ```ini
   [cells]
     root = .
     prelude = prelude
     toolchains = toolchains
     xbox360 = xenon-forge
     rustc_bootstrap = rustc-bootstrap
     none = none

   [cell_aliases]
     config = prelude
     ovr_config = prelude
     fbcode = none
     fbsource = none
     buck = none

   [external_cells]
     prelude = bundled
     xbox360 = git
     rustc_bootstrap = git

   [external_cell_xbox360]
     git_origin = https://github.com/landaire/xenon-forge
     # The commit of xenon-forge to use.
     commit_hash = <commit>

   # Take this commit from the .buckconfig of xenon-forge.
   [external_cell_rustc_bootstrap]
     git_origin = https://github.com/landaire-contrib/buck2-rustc-bootstrap
     commit_hash = 04c6183b2dac106a7771b464a0aa6565ad6bc9dd

   [parser]
     target_platform_detector_spec = target:root//...->prelude//platforms:default \
       target:prelude//...->prelude//platforms:default \
       target:toolchains//...->prelude//platforms:default \
       target:xbox360//...->prelude//platforms:default \
       target:rustc_bootstrap//...->prelude//platforms:default

   [build]
     execution_platforms = xbox360//platforms:execution

   [project]
     ignore = .git, .tools
   ```

3. Create `toolchains/BUCK`:

   ```starlark
   load("@xbox360//buck:toolchains.bzl", "xbox360_toolchains")

   xbox360_toolchains()
   ```

4. Create `PACKAGE`, which enables the [build modes](#build-modes-and-code-generation):

   ```starlark
   load("@xbox360//buck:modes.bzl", "xbox360_modifiers")

   xbox360_modifiers()
   ```

5. Create a title, `BUCK` and `main.c`:

   ```starlark
   load("@xbox360//buck:xex.bzl", "xbox360_title")

   xbox360_title(
       name = "title",
       srcs = ["main.c"],
   )
   ```

   ```c
   #include <xbox360/xboxkrnl.h>

   int main(int argc, char **argv)
   {
       DbgPrint("Hello from the console\n");
       return 0;
   }
   ```

6. Build it with `bin/buck2 build //:title --show-output`.

In a project that uses Buck2 already, add the parts that it lacks. The cell must have the name `xbox360`. Buck2 accepts one call that sets modifiers, so pass yours along: `xbox360_modifiers(aliases = {"asan": "//platforms:asan[on]"})`.

### Titles, DLLs and system modules

There is a rule for each kind of XEX, all from `buck/xex.bzl`:

| Rule | What it builds | Where it runs | Default address |
| --- | --- | --- | --- |
| `xbox360_title` | A game or application | Its own process | `0x82000000` |
| `xbox360_title_dll` | A DLL that a title loads | The process of the title | `0x88000000`, or `0x98000000` if relocatable |
| `xbox360_system_module` | A module that stays loaded when a title ends | The system process | `0x91c00000` |

All three are the same file format. The `module_flags` in the XEX decide which one it is; the rule sets them. A target with `crate_root` is a Rust crate, and one without is C, C++ and assembly.

```starlark
load("@xbox360//buck:xex.bzl", "xbox360_title_dll")

xbox360_title_dll(
    name = "plugin",
    srcs = ["plugin.c"],
)
```

`manifest` names the module's `xex.toml`, which sets [the other metadata](#xex-link). Two modules that are loaded at the same time need different load addresses.

#### Relocatable modules

The console always loads a module at the address in its XEX, and refuses it when something else is there. With `relocatable = True`, a DLL or system module also carries the list of what depends on its address, and `xex_rebase` moves it without the source:

```starlark
load("@xbox360//buck:xex.bzl", "xbox360_title_dll", "xex_rebase")

xbox360_title_dll(
    name = "plugin",
    srcs = ["plugin.c"],
    relocatable = True,
)

xex_rebase(
    name = "plugin-moved",
    load_address = 0x99000000,
    xex = ":plugin",
)
```

Both addresses must be multiples of `0x10000` from `0x90000000` to `0x9fffffff`. See [`src/examples/cdll`](/src/examples/cdll).

The console's own system ignores the list. To move a module while the console runs, you need a system that uses it; [`xex-relocations`](/src/crates/xex-relocations) describes the format.

#### The Xbox 360 SDK

`compiler = "xdk"` builds a C or C++ module with the compiler, headers and libraries of an Xbox 360 SDK that you have installed, on Windows or with [Wine](https://www.winehq.org/). Name it in `.buckconfig.local`:

```ini
[xbox360]
  xdk_root = /path/to/XDK
```

The first build prints a second line to add, which pins the files of that SDK. `wine` and `wineprefix` name another Wine and prefix than the default ones. Without `xdk_root`, `buck2 build //...` skips these targets. See [`src/examples/xdk`](/src/examples/xdk).

- `xdk_libraries` lists the libraries to link, `["xapilib.lib", "xboxkrnl.lib"]` by default. `linker_flags` go to the SDK's linker. `_module` in [`buck/xex.bzl`](/buck/xex.bzl) describes what else differs.
- `relocatable` works here too, unless you pass `/FIXED` to the linker.
- `buck2 run` runs titles and loads system modules, as with the other compiler. There is no `[debug]` flavor.
- A target that uses such a module, for example an `xex_rebase`, needs `target_compatible_with = XDK_COMPATIBLE_WITH` from `@xbox360//buck:xdk.bzl`. Without an SDK, `buck2 build //...` then skips it as well.

### Kernel and hypervisor expansions

An expansion is a small signed package that a running console adds to its kernel, its hypervisor or both. `xbox360_expansion` builds one from an assembly source for each part:

```starlark
load("@xbox360//buck:expansion.bzl", "xbox360_expansion")

xbox360_expansion(
    name = "counter",
    expansion_id = 0x434E5452,
    kernel_src = "kernel.S",
    kernel_data_size = 16,
)
```

A title installs it with `ExExpansionInstall` and calls it with `ExExpansionCall`. It stays until the console restarts, and at most four fit. The package is signed with the development key, which **no console accepts as it comes**: a retail console and a development kit both need a hypervisor that is patched, or replaced, to accept it. See [`src/examples/expansion`](/src/examples/expansion).

The tool that packs it is downloaded for x86_64 Linux, arm64 macOS and x86_64 Windows. Give a target that uses the package, for example the title that installs it, `target_compatible_with = EXPANSION_COMPATIBLE_WITH` from `@xbox360//buck:expansion.bzl`. On other hosts, `buck2 build //...` then skips it as well.

### C and C++

C and C++ titles define `int main(int argc, char **argv)`, and DLLs and system modules define `BOOL DllMain(HANDLE, DWORD, PVOID)`. The C runtime that calls it comes with the rule; `crt = []` leaves it out. `compiler_flags` add to the flags of the mode. Modules get the link script that xex-link derives from their `xex.toml` unless they set `link_script`. See [`src/examples/chello`](/src/examples/chello).

Every C and C++ module and `xbox360_c_library` uses the C library [`//src/sdk:libc`](/src/sdk/libc) unless it sets `libc = []`. Sources still compile with `-ffreestanding -fno-builtin`; the calls clang emits for struct copies and initializers resolve to the library. It has:

- `<string.h>`: `memcpy`, `memmove`, `memset`, `memcmp`, `memchr`, `strlen`, `strnlen`, `strcmp`, `strncmp`, `strcpy`, `strncpy`, `strcat`, `strncat`, `strchr`, `strrchr`, `strstr`, `strspn`, `strcspn`, `strpbrk`, `strdup`, `strndup`.
- `<stdlib.h>`: `malloc`, `calloc`, `realloc`, `free`, `abs`, `labs`, `llabs`, `strtol`, `strtoll`, `strtoul`, `strtoull`, `atoi`, `atol`, `atoll`, `qsort`, `bsearch`. No `errno` exists: out of range conversions give the limit of the type.
- `<stdio.h>`: `snprintf` and `vsnprintf` with the C standard's return value and termination. The kernel's `_vsnprintf` formats each conversion: `d i o u x X` with `hh h l ll j z t`, `c s p`, `e E f g G` (also with `l` and `L`), `n` and `%%`. Other conversions, such as `%a` or wide characters, make the result -1. Exponents have three digits and `%p` prints eight uppercase hex digits, as the kernel formats them.
- From clang: `<stddef.h>`, `<stdint.h>`, `<stdarg.h>`, `<stdbool.h>`, `<limits.h>`, `<float.h>`.

`malloc` allocates with `ExAllocatePoolWithTag` (tag `'libc'`) from the pool of the calling thread's process: on a title thread the title pool, whose pages are the title's memory and which the kernel resets when the title ends; on a system thread the system pool. Blocks are 8-byte aligned. Each function is in its own section and weak: a title links only what it calls and imports only the kernel exports those need (`ExAllocatePoolWithTag`, `ExFreePool`, `ExQueryPoolBlockSize`, `_vsnprintf`, `_vscprintf`), and a definition of its own replaces the library's. Rust's `compiler_builtins` defines its mem functions weak as well, so C and Rust objects link together. See [`src/examples/libc`](/src/examples/libc); `buck2 test //src/sdk:libc-test` runs the library's tests on the host.

C and C++ compile with the clang of the pinned LLVM, which Buck2 downloads on x86_64 Linux, arm64 macOS and x86_64 Windows; clang from `PATH` is not used. On other hosts, name a clang with the PowerPC target with the `ppc32_clang` argument of `xbox360_toolchains`.

C titles of the ILP32 code generation (`?ppc64-ilp32`) can use `__try` and `__except` with `-fborland-extensions`: clang emits a function table entry per function, xex-link writes them sorted as the image's exception directory and `//src/sdk:crt` provides the language handler. A guarded block catches exceptions of the functions it calls, not of its own instructions. See [`src/examples/cseh`](/src/examples/cseh).

A module exports a function by ordinal with `XBOX360_EXPORT(ordinal, function)` at file scope and an `[exports]` table in its `xex.toml`. The export saves r14-r31 in full 64 bits, as console callers expect, and calls `function`, which takes at most eight 32-bit integer or pointer arguments. See [`src/examples/cdll`](/src/examples/cdll), a DLL whose exports another module finds with `XexGetProcedureAddress`.

### USB drivers

A USB driver is a system module that registers with the kernel. There are types that hold what the kernel and the USB controller use, and give it back at the right time:

- For C++, [`<xbox360/driver/usb.hpp>`](/src/sdk/include/xbox360/driver/usb.hpp).
- For Rust, the crate [`xbox360-driver`](/src/crates/xbox360-driver).

Both have timers, threads of a module, locks, and messages and data that other threads give a driver. In C++ those are in [`usb_threads.hpp`, `thread.hpp`, `lock.hpp` and `spin_lock.hpp`](/src/sdk/include/xbox360/driver) beside it.

In C, call the kernel's functions in `<xbox360/xboxkrnl/usbd.h>`. Its records take the routines of the driver from `XBOX360_SET_ENTRY` of `<xbox360/callback.h>`.

`xbox360_usb_driver_test` runs a driver in C or C++ on your computer. A simulated kernel plugs devices in, pulls them out and ends transfers, in every order. The test fails when the driver breaks a rule of the kernel:

```starlark
load("@xbox360//buck:usb_driver_test.bzl", "xbox360_usb_driver_test")

xbox360_usb_driver_test(
    name = "driver-test",
    srcs = ["driver.cpp"],
    devices = 4,
)
```

### Advanced Usage

You can set some settings in your `.buckconfig.local` file (create it if it doesn't exist) that allow for advanced build steps:

```toml
[xbox360]
  console_xbdm = "console_name_or_ip"
  xbdm_tool = "/path/to/xeedee"
```

And the following optional keys:

```toml
[xbox360]
  deploy_directory = "DEVKIT:\\MyTitle"

  kd_tool = "/path/to/openxbdm-kd"
  console_kd_target = "192.0.2.10"

  gdb_tool = "/path/to/powerpc-gdb"
  gdb_listen = "127.0.0.1:2159"
```

`xbdm_tool` and `kd_tool` are optional when `xeedee` and `openxbdm-kd` are on your `PATH`, or on Linux x86_64, macOS arm64, and Windows x86_64, where Buck2 downloads them from a pinned [openxbdm](https://github.com/landaire/openxbdm) release (`xbox360//buck:xeedee`, `xbox360//buck:openxbdm-kd`). On other hosts, set them to run titles.

This will allow you to build, deploy, and run directly to your console:

```shell
bin/buck2 run //src/examples/hello:hello

# With arguments
bin/buck2 run //src/examples/hello:hello -- first "second argument"

# Debug
bin/buck2 run //src/examples/stdhello:stdhello[debug]
```

A system module is copied to `DEVKIT:\DMEXT` and loaded with XBDM `dbgextld` instead, without arguments. A title DLL cannot run by itself: run a title that loads it. Only titles have the `[debug]` and `[vscode]` flavors.

XBDM holds one system module, until the console restarts: running it again does not start it again, and running another fails.

If running the `[debug] flavor:

1. Uploads the XEX.
2. Starts `openxbdm-kd` with 32-bit registers and a load stop.
3. Waits until the KD GDB server is armed.
4. Launches the title through `xeedee`.
5. Waits until the title is mapped and stopped before its entry point.
6. Opens GDB with the title ELF, source mappings, big-endian mode, and the PowerPC architecture.

You can also debug from something like VS Code using:

```shell
bin/buck2 build //src/examples/stdhello:stdhello[vscode] --show-output
```

#### Tests on the console

An `xbox360_devkit_test` runs a title on your console as a `buck2 test`. It follows the title's debug output and passes on a line you name. It fails on a line that starts with one of the `failure_prefixes`, on an exception, or when the title ends first.

The tests run only when you ask for them, so that `buck2 test //...` neither builds their titles nor touches a console:

```toml
[xbox360]
  console_xbdm = "console_name_or_ip"
  run_devkit_tests = true
```

Without `run_devkit_tests`, every devkit test reports a skip without contacting the console. With it, a test is still skipped without `console_xbdm` or when the console does not answer.

```starlark
load("@xbox360//buck:xex.bzl", "xbox360_devkit_test")

xbox360_devkit_test(
    name = "library-check-devkit-test",
    failure_prefixes = ["FAIL "],
    ready = "DONE",
    title = ":library-check",
)
```

The console is a Buck2 [local resource](https://buck2.build/docs/rule_authors/local_resources/) (`xbox360//buck:devkit`) with one instance, so these tests take turns. Set `reboot = True` for a title that does not end by itself. The console then restarts into its default title after the test.

Across Buck2 daemons and other programs, a test holds a host lock from the upload of its title until the console restarts: an exclusive lock (`flock` outside Windows) of the file `devkit_lock`, `/tmp/xbox360-devkit.lock` by default (`%LOCALAPPDATA%\xbox360-devkit.lock` on Windows). A script that uses the console can take the same lock with `flock /tmp/xbox360-devkit.lock <command>`. A test waits up to `devkit_lock_timeout` seconds (3600 by default) for it, and then fails with the lock's holder in its message:

```toml
[xbox360]
  devkit_lock = "/tmp/devkit.lock"
  devkit_lock_timeout = 600
```

Every `xbox360_devkit_test` has the label `devkit`, so a test selection can leave them out by the target attribute `labels`.

### PPC64 ILP32

Add `?ppc64-ilp32` to a target to select the custom Rust and LLVM toolchain:

```shell
bin/buck2 build '//src/examples/hello:hello?ppc64-ilp32' --show-output
```

Buck2 downloads a checksum-pinned prebuilt toolchain on Linux x86_64, macOS arm64, and Windows x86_64. Set `xbox360.ppc64_toolchain = source` in `.buckconfig.local` to build it from source instead.

## Components

- [`xex-link`](/src/crates/xex-link) converts an ELF to XEX
- [`xbox360-asm-rewrite`](/src/crates/xbox360-asm-rewrite) contains multiple features, but is mostly used for rewriting some suboptimal assembly patterns LLVM emits (such as using common functions for saving/restoring GPRs)
- [rust-std-xbox360](/toolchain/rust-std-xbox360) enlightens the Rust stdlib to be Xenon-aware
- [/src/crates/xbox360*](/src/crates) provides Xbox 360 SDK support to Rust. Currently at this time includes GPU, video, XAM, and direct system `extern` APIs for invoking threads, networking, etc. without `stdlib`.
- [/src/sdk](/src/sdk) is the C SDK: headers for the kernel and XAM imports, the thunk library that C, C++ and Rust link to call them, and a small C runtime. The Rust bindings are generated from the same headers.
- [LLVM fork](https://github.com/llvm/llvm-project/compare/main...landaire-contrib:llvm-project:xbox360-abi-upstream-complete) (see below)[#llvm-fork].

External tools (hash-pinned downloads) include:

- [dotslash](https://github.com/meta/dotslash): handles downloading of hash-pinned tools from GitHub releases
- [buck2](https://github.com/facebook/buck2): our build system.
- [openxbdm](https://github.com/landaire/openxbdm) (xeedee/openxbdm-kd etc.): for communicating with the console on deployments.
- [acceleration](https://github.com/landaire/acceleration) (`xbox360//buck:xex2ool`, `shadowboot`, `xflash`, `fatxtool`, `xexpansion`, `acceleration`): prebuilt Xbox 360 file format and packaging CLI tools downloaded on Linux x86_64, macOS arm64, and Windows x86_64.
- LLVM fork IF `ppc64` is targeted
- [Various Rust crates](/third-party/rust/BUCK) for 1P crates / other tooling

### xex-link

Since LLVM at this time doesn't know how to emit a PowerPC Portable Executable (PE), we must emit an ELF and do the conversion process ourself.

LLVM obviously does not, and likely will never (for legal reasons (encryption keys)), emit an XEX either. xex-link handles the conversion of an ELF -> PE -> XEX all in one step.

Example usage:

```shell
xex-link input.elf output.xex \
  --manifest xex.toml \
  --resource SHADER=<artifact path> \
  --resource FONT=<artifact path>
```

`--kind title-dll` or `--kind system-module` makes a module of that kind; the build rules pass it. `xex-link link-script link.x --manifest xex.toml` writes the GNU ld script that the ELF is linked with: code one page above `load_address` (the first page holds the headers), and code, read-only data and writable data each on their own pages (4 KB with `SMALL_PAGES`, otherwise 64 KB). Zero-initialized data follows the data. `xex-link` puts the import table behind it, the export table behind the code and the resources behind the read-only data; a part for which these pages have no room gets pages of its own. The title rules use it unless a target sets `link_script`, as [`src/examples/stdhello`](/src/examples/stdhello) does.

As part of our build integration, xex-link reads a manifest (`xex.toml` in the project's directory) which contains attributes that will make their way into the XEX header:

```toml
title_id = 0x00000000       # integer
media_id = 0x00000000       # integer
load_address = 0x82000000   # image base the ELF was linked at; default from the kind
# page_size = 0x10000       # 0x1000 (SMALL_PAGES) or 0x10000; default from load_address
version = "0.0.0.0"         # title and export table version: a.b.c.d or "0xHEX"
base_version = "0.0.0.0"    # minimum loader version, same format
image_flags = []            # ImageFlags names or "0xHEX"
module_flags = ["TITLE"]    # ModuleFlags names or "0xHEX"; default from the kind, with which it must agree
compress = false            # LZX-compress the image (Normal, 64 KB window)
tls_slots = 64              # TLS_INFO slots, 0 omits the header; default 64 for a title, none otherwise
# bounding_path = '\Device\Harddisk0\Partition1\DEVKIT\FlashEx\xbdm.xex'
# encrypt = "devkit"        # encrypt with the "devkit" or "retail" master key

[imports]
version = "2.0.21173.0"     # imported module version
min_version = "2.0.1861.0"  # minimum imported module version

# Emits an export table; required when the ELF declares exports.
# [exports]
# module = "xbdm.xex"       # system module id: xboxkrnl.exe, xam.xex, or xbdm.xex
# library_id = 0x12345678   # or the id of another module; at most one of the two
# min_version = "2.0.1861.0" # oldest compatible version in the export table
```

Exports are declared in C with `XBOX360_EXPORT(ordinal, function)` and in Rust with `xbox360_sys::export_raw!`. `XexGetProcedureAddress` resolves an export from the table's first ordinal, slot count and addresses only; it never reads the module id or the versions. Those are checked only when another XEX imports the module by name: the loader then requires the export table's id to equal the importer's import library id (else `C0000225`) and compatible versions. The id is a fixed number per module, not a hash of its name. A system module takes its id from `module`; another module, such as a third-party DLL, sets `library_id`, which its importers must use too; with neither key the id is 0 and the exports are reachable only through `XexGetProcedureAddress`. To load a DLL with `XexLoadImageFromMemory`, `module_flags` must contain `DLL` exactly when the load flags do.

The load address must match the image base the ELF was linked at and must be a multiple of `0x10000`. The loader ties the page size to the load address: images load only in 0x80000000-0x9FFFFFFF, with 64 KB pages in 0x80000000-0x8FFFFFFF (titles, at 0x82000000 by default) and 4 KB pages in 0x90000000-0x9FFFFFFF, where the console's system modules are. A development kit refused other combinations with "Load address violation" (0xC000007B). Without `page_size` or `SMALL_PAGES` in `image_flags`, xex-link takes the page size from the load address and sets `SMALL_PAGES` for 4 KB pages. A page size set either way is kept; xex-link warns when the loader is known to refuse it, or when the load address is outside 0x80000000-0x9FFFFFFF. Pick a system module address no other module uses: on a development kit, xbdm.xex is at 0x91F00000.

xex-link also handles embedding of data in the XEX, but this does not get declared in the `xex.toml` since the build system must be aware of the dependencies. Instead, the target declares the `resources`:

```starlark
resources = {
    "SHADER": ":compiled_shader",
    "FONT": "font.bin",
}
```

### LLVM Fork

Our [LLVM fork](https://github.com/llvm/llvm-project/compare/main...landaire-contrib:llvm-project:xbox360-abi-upstream-complete) adds the `powerpc64-unknown-xbox360-ilp32` target of titles, VMX128 support and the `powerpc64-unknown-xbox360` hypervisor target with 64-bit pointers. It is optional; the default PPC32 target remains supported.

LLVM auto-vectorizes scalar loops that the SDK compiler leaves scalar:

| Compiler configuration          | Kernels with generated SIMD, out of 44 |
| ------------------------------- | -------------------------------------: |
| SDK C compiler `/O2`            |                                      0 |
| Clang `-O3 -mno-altivec`        |                                      0 |
| Clang `-O3 -mno-vmx128`         |                                     25 |
| Clang `-O3`, VMX128             |                                     25 |
| Clang `-O3 -ffast-math`, VMX128 |                                     26 |
| Rust `-O3`, VMX128              |                                     24 |

On 1024-element compiler-generated C kernels, the scalar-to-AltiVec-to-VMX128 progression depends on the workload:

![Scalar, classic AltiVec, and VMX128 compute speed](docs/vmx128-compute-comparison.svg)

Vector loads improve cached copies over scalar code; large copies are memory-bound:

![Scalar, classic AltiVec, and VMX128 copy throughput](docs/vmx128-copy-speed.svg)

See [the full VMX128 measurements](/docs/vmx128-measurements.md) for methodology and raw results.

### Rust stdlib

The `stdlib` for Rust works, but does add some bloat to your binary. Below are some measurements I took from my [`openxbdm`](https://github.com/landaire/openxbdm) project which is `no_std` compared against the same library using `std`:

![Loaded image of openxbdm by section](docs/std-size-image.svg)

![XEX file of openxbdm](docs/std-size-xex.svg)

| Standard library         | Panic strategy    | `.text` | `.data` | `.bss` | `.xthunks` | Loaded image | XEX file |
| ------------------------ | ----------------- | ------: | ------: | -----: | ---------: | -----------: | -------: |
| None (`no_std`)          | `immediate-abort` | 695,724 | 140,146 | 68,912 |      3,648 |      909,250 |  356,352 |
| `std`                    | `immediate-abort` | 695,716 | 140,146 | 68,928 |      7,248 |      912,858 |  360,448 |
| `std` for system modules | `immediate-abort` | 695,716 | 140,146 | 68,928 |      7,248 |      912,858 |  360,448 |
| None (`no_std`)          | `abort`           | 718,884 | 140,594 | 68,912 |      3,648 |      932,858 |  364,544 |
| `std`                    | `abort`           | 748,492 | 173,594 | 77,188 |      7,376 |    1,007,470 |  391,168 |
| `std` for system modules | `abort`           | 748,492 | 173,594 | 77,188 |      7,376 |    1,007,470 |  391,168 |
