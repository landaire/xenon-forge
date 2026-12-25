"""Tests of import_xdk.py and run_xdk.py with a small stand-in for an SDK."""

import contextlib
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import import_xdk
import run_xdk

SDK = {
    "bin/win32/1033/clui.dll": "messages",
    "bin/win32/cl.exe": "compiler",
    "bin/win32/imagexex.exe": "packer",
    "bin/win32/link.exe": "linker",
    "bin/win32/pix.exe": "not a tool of builds",
    "include/xbox/xtl.h": "header",
    "lib/xbox/xapilib.lib": "library",
    "lib/xbox/xapilibd.lib": "debug variant",
}
COPIED = sorted(set(SDK) - {"bin/win32/pix.exe", "lib/xbox/xapilibd.lib"})


def tree(directory):
    return {path.relative_to(directory).as_posix(): path.read_text() for path in directory.rglob("*") if path.is_file()}


class ImportXdk(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name).resolve()
        self.root = self.directory / "installed" / "XDK"
        for name, text in SDK.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)

    def run_import(self, output, *options):
        result = import_xdk.main([*options, str(self.root), str(output)])
        self.assertEqual(tree(self.root), SDK, "the installed SDK changed")
        return result

    def test_copies_the_files_of_the_digest(self):
        message = self.run_import(self.directory / "first")
        digest = message.rpartition("xdk_root_sha256 = ")[2]

        output = self.directory / "first"
        self.assertEqual(self.run_import(output, "--sha256", digest), 0)
        self.assertEqual(sorted(tree(output)), COPIED)
        self.assertIn("does not match", self.run_import(self.directory / "second", "--sha256", "0" * 64))

    def test_a_failed_import_can_run_again(self):
        output = self.directory / "copy"
        self.assertIn("is not set", self.run_import(output))
        self.assertFalse(output.exists())
        with mock.patch.object(import_xdk, "copy", side_effect=[OSError("no space")]), self.assertRaises(OSError):
            self.run_import(output)
        self.assertFalse(output.exists())
        self.assertIn("is not set", self.run_import(output))

    def test_finds_directories_with_capitals(self):
        for lower, name in [("bin/win32", "Win32"), ("bin", "Bin"), ("include/xbox", "Xbox"), ("lib", "Lib")]:
            path = self.root / lower
            path.rename(path.with_name(name))
        files = import_xdk.sdk_files(self.root)
        self.assertEqual(sorted(files), COPIED)
        self.assertEqual(files["include/xbox/xtl.h"], self.root / "include/Xbox/xtl.h")

    def test_refuses_an_output_that_overlaps_the_sdk(self):
        link = self.directory / "link"
        link.symlink_to(self.root, target_is_directory=True)
        for output in [self.root, self.root / "new", self.root / "bin", self.root.parent, link, link / "new"]:
            with self.subTest(output):
                self.assertIn("overlaps", self.run_import(output))
                self.assertFalse((self.root / "new").exists())

    def test_keeps_the_files_of_another_directory(self):
        output = self.directory / "documents"
        output.mkdir()
        (output / "letter").write_text("text")
        self.assertIn("exists", self.run_import(output))
        self.assertIn("exists", self.run_import(output / "letter"))
        self.assertEqual(tree(output), {"letter": "text"})


class Environment(unittest.TestCase):
    def test_leaves_out_what_changes_the_tools(self):
        host = {
            "HOME": "/home/user",
            "CL": "/O1",
            "VS_UNICODE_OUTPUT": "1234",
            "WINEARCH": "win32",
            "WINEPREFIX": "/home/user/games",
            "XEDK": "C:\\XDK",
        }
        with mock.patch.dict(os.environ, host, clear=True), contextlib.ExitStack() as stack:
            stack.enter_context(mock.patch.object(run_xdk.sys, "platform", "linux"))
            default = run_xdk.environment(None)
            configured = run_xdk.environment("/opt/prefix")

        self.assertEqual(default.keys(), {"HOME", "WINEDEBUG", "WINEDLLOVERRIDES"})
        self.assertEqual(configured, default | {"WINEPREFIX": "/opt/prefix"})


if __name__ == "__main__":
    unittest.main()
