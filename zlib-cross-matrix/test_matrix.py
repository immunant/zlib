"""Regression tests for the Linux acceptance runner, using the C driver only."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
DRIVER = HERE.parent / "build/matrix/zlib-reference"
MATRIX = HERE / "cross-zlib-matrix.py"


class Matrix(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run(["make", "-C", HERE, "reference"], check=True)

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name)
        self.inputs = self.path / "inputs"
        self.inputs.mkdir()
        (self.inputs / "sample").write_bytes(b"identical payload" * 128)

    def matrix(self, *extra):
        return subprocess.run(
            [
                sys.executable,
                MATRIX,
                self.inputs,
                "--reference-driver",
                DRIVER,
                "--formats",
                "gzip",
                "--sample-configs",
                "1",
                "--seed",
                "1",
                "--keep-failures",
                self.path / "failures",
                *extra,
            ],
            text=True,
            capture_output=True,
        )

    def test_wrong_library(self):
        original = subprocess.check_output([DRIVER, "--identity"], text=True).strip()
        shutil.copyfile(original, self.path / "libz.so.1")
        result = subprocess.run(
            [DRIVER, "--identity"],
            env=dict(os.environ, LD_LIBRARY_PATH=str(self.path)),
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Expected deflateInit2_", result.stderr)

    def test_reference_as_target(self):
        result = self.matrix("--target-driver", DRIVER)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("identical to reference", result.stderr)

    def test_manifest_mismatch(self):
        (self.inputs / "SHA1SUM").write_text("0" * 40 + "  sample\n")
        result = self.matrix("--mode", "c-only")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum mismatch", result.stderr)

    def test_changed_gzip_timestamp(self):
        # Force a byte mismatch without changing the decoded data.
        fake = self.path / "changed"
        fake.write_text(f"""#!/usr/bin/env python3
import subprocess, sys
if sys.argv[1] == "--identity":
    print(__file__)
else:
    data = bytearray(subprocess.check_output([{str(DRIVER)!r}, *sys.argv[1:]]))
    if sys.argv[1] == "compress":
        data[4] ^= 1
    sys.stdout.buffer.write(data)
""")
        fake.chmod(0o755)
        result = self.matrix("--target-driver", fake)
        self.assertEqual(result.returncode, 1)
        self.assertIn("compressed bytes differ", result.stderr)
        self.assertIn("FAILED: 1 checks", result.stderr)
        self.assertNotIn("FAIL decompress", result.stderr)
        (failure,) = (self.path / "failures").iterdir()
        self.assertEqual(
            (failure / "input").read_bytes(), (self.inputs / "sample").read_bytes()
        )
        reference = bytearray((failure / "reference.bin").read_bytes())
        reference[4] ^= 1
        self.assertEqual((failure / "compressed").read_bytes(), reference)

        # Exercise partial matrix selection independently of Rust availability.
        result = self.matrix("--target-driver", fake, "--mode", "inflate")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("compression runs:      1\n", result.stdout)
        self.assertIn("decompression runs:    6\n", result.stdout)
        result = self.matrix("--target-driver", fake, "--mode", "deflate")
        self.assertEqual(result.returncode, 1)
        self.assertIn("compression runs:      2\n", result.stdout)
        self.assertIn("decompression runs:    6\n", result.stdout)


if __name__ == "__main__":
    unittest.main()
