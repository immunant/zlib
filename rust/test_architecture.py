"""Regression tests for the core and native interface checks."""

from pathlib import Path
import unittest

from architecture import check_calls, check_core, dependencies


class Boundary(unittest.TestCase):
    def test_prohibition(self):
        check_core(Path("lib.rs"), "#![forbid(unsafe_code)]")
        with self.assertRaises(ValueError):
            check_core(Path("lib.rs"), "// #![forbid(unsafe_code)]")

    def test_core(self):
        path = Path("module.rs")
        for text in (
            "fn f(p: *const u8) {}",
            "struct Cursor { p: * /* comment */ mut u8 }",
            "let p = &raw const data;",
            "data.as_mut_ptr()",
            "unsafe extern \"C\" {}",
            "extern { fn f(); }",
            "libc::free(data)",
            "use crate::z_stream as Alias;",
            "struct gzFile_s {}",
            "struct GzHeader {}",
        ):
            with self.subTest(text=text), self.assertRaises(ValueError):
                check_core(path, text)
        check_core(path, "// *mut u8\nlet chunk = &raw[1..];")

    def test_abi_calls(self):
        path = Path("one_shot.rs")
        exports = {"deflate", "compress"}
        for call in (
            "crate::deflate(s, 4)",
            "compress(dest, n)",
            "super::deflate::deflate(s, 4)",
            "crate :: deflate :: one_shot :: compress(dest, n)",
        ):
            with self.assertRaises(ValueError):
                check_calls(path, call, exports)
        check_calls(path, 'extern "C" fn compress() { Codec::compress(6) }', exports)

    def test_dependency_direction(self):
        metadata = {
            "workspace_members": ["core", "ffi"],
            "packages": [
                {"id": "core", "name": "zlib-core"},
                {"id": "ffi", "name": "zlib-ffi"},
                {"id": "other", "name": "other"},
                {"id": "native", "name": "libc"},
            ],
            "resolve": {
                "nodes": [
                    {"id": "ffi", "dependencies": ["core", "native"]},
                    {"id": "core", "dependencies": ["other"]},
                    {"id": "other", "dependencies": []},
                    {"id": "native", "dependencies": []},
                ]
            },
        }
        dependencies(metadata)
        for forbidden in ("ffi", "native"):
            metadata["resolve"]["nodes"][2]["dependencies"] = [forbidden]
            with self.assertRaises(ValueError):
                dependencies(metadata)


if __name__ == "__main__":
    unittest.main()
