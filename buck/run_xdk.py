"""Runs the compiler or the linker of the Xbox 360 SDK, under Wine except on
Windows.

Usage: run_xdk.py [--wine WINE] [--wineprefix DIR] --xdk DIR compile ARGUMENT...
       run_xdk.py [--wine WINE] [--wineprefix DIR] --xdk DIR link PE XEX ARGUMENT...

`compile` runs cl.exe. `link` runs link.exe, which writes the PE file, and then
ImageXex, which makes the XEX of it. Paths are relative to the working
directory, which the tools see under Wine as well.
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# The linker writes the name of the file into it, so the name is fixed.
MODULE = "module"


def environment(wineprefix):
    # The tools read further options and paths from these variables, and Wine
    # opens windows on a display. The variables of Wine would change what it
    # runs and where, unseen by Buck2.
    unused = {
        *("CL", "_CL_", "LINK", "_LINK_"),
        *("INCLUDE", "EXTERNAL_INCLUDE", "LIB", "LIBPATH", "XEDK"),
        # Another place and another language for the messages.
        *("VS_UNICODE_OUTPUT", "VSLANG"),
        *("DISPLAY", "WAYLAND_DISPLAY"),
    }
    variables = {
        name: value
        for name, value in os.environ.items()
        if name.upper() not in unused and not name.upper().startswith("WINE")
    }
    if sys.platform != "win32":
        variables["WINEDEBUG"] = "-all"
        # Without the offers to install a browser engine and menu entries.
        variables["WINEDLLOVERRIDES"] = "mshtml,winemenubuilder.exe="
        if wineprefix:
            variables["WINEPREFIX"] = os.path.abspath(wineprefix)
    return variables


def run(options, tool, arguments):
    """Runs `tool` and returns whether it succeeded. Prints what it wrote only
    if it failed: cl.exe names every source."""
    program = str(options.xdk / "bin" / "win32" / tool)
    command = [program] if sys.platform == "win32" else [options.wine, program]
    # A file, because the server that Wine leaves running holds a pipe open.
    with tempfile.TemporaryFile() as output:
        try:
            result = subprocess.run(
                command + arguments,
                env=environment(options.wineprefix),
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=subprocess.STDOUT,
            )
        except FileNotFoundError:
            advice = "install Wine, or name it with `wine` in [xbox360] of .buckconfig.local"
            print(f"{command[0]} does not exist" + ("" if sys.platform == "win32" else f"; {advice}"), file=sys.stderr)
            return False
        if result.returncode:
            output.seek(0)
            sys.stderr.write(output.read().decode(errors="replace").replace("\r\n", "\n"))
            print(f"{tool} failed with status {result.returncode}", file=sys.stderr)
    return result.returncode == 0


def link(options, pe, xex, arguments):
    # The linker leaves other files beside its output.
    with tempfile.TemporaryDirectory(dir=os.environ.get("BUCK_SCRATCH_PATH")) as directory:
        module = os.path.relpath(os.path.join(directory, MODULE))
        if not run(options, "link.exe", arguments + [f"/OUT:{module}.exe"]):
            return False
        if not run(options, "imagexex.exe", ["/nologo", f"/IN:{module}.exe", f"/OUT:{module}.xex"]):
            return False
        shutil.move(module + ".exe", pe)
        shutil.move(module + ".xex", xex)
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--wine", default="wine")
    parser.add_argument("--wineprefix")
    parser.add_argument("--xdk", type=Path, required=True)
    parser.add_argument("command", choices=["compile", "link"])
    parser.add_argument("arguments", nargs=argparse.REMAINDER)
    options = parser.parse_args()

    if options.command == "compile":
        return 0 if run(options, "cl.exe", options.arguments) else 1
    pe, xex, *arguments = options.arguments
    return 0 if link(options, pe, xex, arguments) else 1


if __name__ == "__main__":
    sys.exit(main())
