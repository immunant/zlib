"""Check native link command generation without cross-building or running binaries."""

import tempfile
import unittest
from pathlib import Path

from check import IMPLEMENTED
from stage import ROOT, link_command


class Packaging(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.out = Path(folder.name)
        self.names = IMPLEMENTED | {"gzprintf", "gzvprintf"}

    def test_darwin(self):
        for arch in ("x86_64", "aarch64"):
            library, alias, cmd = link_command(
                f"{arch}-apple-darwin", self.out, self.out / "libz.a"
            )
            self.assertEqual(library.name, "libz.1.dylib")
            self.assertEqual(alias.name, "libz.dylib")
            self.assertEqual(
                cmd[cmd.index("-install_name") + 1], "/usr/local/lib/libz.1.dylib"
            )
            self.assertEqual(cmd[cmd.index("-compatibility_version") + 1], "1")
            self.assertEqual(cmd[cmd.index("-current_version") + 1], "1.3.2")
            symbols = Path(cmd[cmd.index("-exported_symbols_list") + 1])
            self.assertEqual(
                set(symbols.read_text().splitlines()),
                {"_" + name for name in self.names},
            )

    def test_windows(self):
        exports = ROOT / "win32/zlib.def"
        names = {
            name.strip()
            for name in exports.read_text().splitlines()
            if name.startswith(" ")
        }
        self.assertEqual(names, self.names | {"gzopen_w"})
        for target, archive, import_lib in (
            ("i686-pc-windows-gnu", "libz.a", "libz.dll.a"),
            ("x86_64-pc-windows-msvc", "z.lib", "zdll.lib"),
            ("aarch64-pc-windows-msvc", "z.lib", "zdll.lib"),
        ):
            library, alias, cmd = link_command(target, self.out, self.out / archive)
            self.assertEqual(library.name, "zlib1.dll")
            self.assertIsNone(alias)
            for path in (library, self.out / import_lib, self.out / archive, exports):
                self.assertTrue(any(arg.endswith(str(path)) for arg in cmd), path)


if __name__ == "__main__":
    unittest.main()
