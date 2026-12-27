"""Tests of USB drivers on the host."""

load(":c_host_test.bzl", "xbox360_c_host_test")

_SDK = "xbox360//src/sdk"

# C++ as on the console, without its library.
_CXX_FLAGS = [
    "-fno-exceptions",
    "-fno-rtti",
    "-fno-threadsafe-statics",
]

# The types for the host stand in front of those for the console.
_INCLUDES = [
    "-I$(location {}/tests/usb:headers)/include".format(_SDK),
    "-I$(location {}/tests/usb:headers)".format(_SDK),
    "-I$(location {}:headers)/include".format(_SDK),
]

def xbox360_usb_driver_test(
        name: str,
        srcs: list[str],
        devices: int,
        steps: int = 5,
        compiler_flags: list[str] = [],
        **kwargs):
    """Runs the driver in `srcs`, C or C++ sources that define `DllMain`, with a simulation of the
    kernel's USB functions (src/sdk/tests/usb/simulation.c). It makes the calls of the kernel in
    every order, `steps` one after the other, and fails when the driver breaks a rule: an offer
    without one answer, a transfer that is changed or freed while it runs, a call for a device that
    is gone. `devices` is how many devices the driver serves at a time. The test does not start the
    console, so the driver may use no other functions than those of
    src/sdk/tests/usb/include/xbox360/xboxkrnl.h."""
    xbox360_c_host_test(
        name = name,
        srcs = srcs + [_SDK + "/tests/usb:simulation.c"],
        compiler_flags = [
            "-O1",
            "-g",
            "-DDEVICES={}".format(devices),
            "-DSTEPS={}".format(steps),
        ] + _INCLUDES + _CXX_FLAGS + compiler_flags,
        **kwargs
    )

def _misuse_test_impl(ctx: AnalysisContext) -> list[Provider]:
    command = cmd_args(
        ctx.attrs._clang[RunInfo],
        ctx.attrs.flags,
        "-fsyntax-only",
        "-ferror-limit=0",
        ["-Xclang", "-verify", "-Xclang", "-verify-ignore-unexpected=note"],
        ctx.attrs.src,
    )
    return [
        DefaultInfo(),
        RunInfo(args = command),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [command],
        ),
    ]

_misuse_test = rule(
    impl = _misuse_test_impl,
    attrs = {
        "flags": attrs.list(attrs.arg()),
        "src": attrs.source(),
        "_clang": attrs.exec_dep(providers = [RunInfo], default = "toolchains//:clang-ppc64"),
    },
)

def xbox360_misuse_test(
        name: str,
        src: str,
        includes: list[str],
        language: str = "c++",
        flags: list[str] = [],
        **kwargs):
    """Checks that each line of the source `src` with an `expected-error` comment does not compile
    as `language`, "c" or "c++", with that error, and that everything else does."""
    _misuse_test(
        name = name,
        src = src,
        flags = ["-x" + language] + (_CXX_FLAGS if language == "c++" else []) + includes + flags,
        **kwargs
    )

def xbox360_callback_misuse_test(name: str, src: str, language: str, console: bool):
    """xbox360_misuse_test for <xbox360/callback.h>. With `console` it compiles 32-bit code of the
    console, in which the lines with a `console-error` comment do not compile either."""
    xbox360_misuse_test(
        name = name,
        src = src,
        includes = _INCLUDES,
        language = language,
        flags = (["-std=gnu++20"] if language == "c++" else []) +
                (["--target=powerpc-unknown-none-eabi", "-Xclang", "-verify=console"] if console else []),
    )

def xbox360_usb_misuse_test(name: str, src: str, **kwargs):
    """xbox360_misuse_test for USB drivers."""
    xbox360_misuse_test(name = name, src = src, includes = _INCLUDES, **kwargs)
