"""Run with python3 -B -m unittest discover -s bench."""

import subprocess
import tempfile
import unittest
from pathlib import Path

import run


class Harness(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.library = run.reference()
        cls.temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.temp.cleanup)
        cls.path = Path(cls.temp.name)
        cls.worker = cls.path / "worker"
        subprocess.run(
            [
                "gcc",
                *run.WORKER_FLAGS,
                "-I",
                run.REF,
                run.BENCH / "worker.c",
                "-ldl",
                "-o",
                cls.worker,
            ],
            check=True,
        )

    def test_all_operations_and_allocator(self):
        inputs = run.inputs()
        source = run.CORPUS / "fields.c"
        self.assertIn(source, inputs)
        count = 0
        for name, args in run.cases(
            self.worker, self.library, [source], run.OPS, self.path
        ):
            with self.subTest(name=name):
                record = run.measure(
                    self.worker, [self.library] * 2, args, 2, dict(warmup=1, pairs=3)
                )
                self.assertTrue(all(n > 0 for n in record["rss_kib"]))
                self.assertEqual(list(map(len, record["elapsed_ns"])), [3, 3])
                if args[0] in ("deflate", "inflate"):
                    a, b = record["allocator_peak_bytes"]
                    self.assertEqual(a, b)
                    self.assertGreater(a, 0)
                count += 1
        self.assertEqual(count, 12)

    def test_supplemental_workloads(self):
        ops = [
            "uncompress",
            "inflate-back",
            "inflate-sync",
            "inflate-dict",
            "inflate-init",
            "deflate-init",
            "deflate-dict",
        ]
        cases = list(
            run.cases(
                self.worker, self.library, [run.CORPUS / "fields.c"], ops, self.path
            )
        )
        self.assertEqual(len(cases), 31)
        for name, args in cases:
            with self.subTest(name=name):
                record = run.measure(
                    self.worker, [self.library] * 2, args, 4, dict(warmup=1, pairs=2)
                )
                if args[0] == "uncompress":
                    self.assertIsNone(record["allocator_peak_bytes"])
                else:
                    a, b = record["allocator_peak_bytes"]
                    self.assertEqual(a, b)
                    self.assertGreater(a, 0)

    def test_bad_result_rejected(self):
        source = run.CORPUS / "fields.c"
        wrong = self.path / "wrong"
        wrong.write_bytes(bytes(8))
        result = subprocess.run(
            [self.worker, self.library, "crc32", "0", source, wrong],
            input=b"1\n0\n",
            capture_output=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"memcmp", result.stderr)

    def test_dependency_symbol_rejected(self):
        # dlsym(handle, name) can also return symbols from dependencies.
        source = run.CORPUS / "fields.c"
        proxy = self.path / "proxy.so"
        subprocess.run(
            [
                "gcc",
                "-shared",
                "-Wl,--no-as-needed",
                self.library,
                f"-Wl,-rpath,{run.REF}",
                "-o",
                proxy,
            ],
            check=True,
        )
        result = subprocess.run(
            [self.worker, proxy, "adler32", "0", source, source],
            input=b"1\n0\n",
            capture_output=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"st_ino", result.stderr)

    def test_paired_estimator(self):
        measurements = [100, 120, 90, 130, 80, 110]
        data = {
            1: dict(
                elapsed_ns=[measurements, [n * 2 for n in measurements]],
                runtime=2,
                memory=1.25,
            ),
            2: dict(elapsed_ns=[measurements, measurements], runtime=1, memory=1),
        }
        summary = run.summarize(data)
        self.assertAlmostEqual(summary["runtime"], 2**0.5)
        self.assertEqual(summary["peak_memory_max"], 1.25)
        for bound in summary["ci95"]:
            self.assertAlmostEqual(bound, 2**0.5)

    def test_alternating_order_bias(self):
        times = [[100, 115] * 16, [115, 100] * 16]
        case = dict(elapsed_ns=times, runtime=1, memory=1)
        self.assertEqual(run.summarize({1: case})["ci95"], [1, 1])

    def test_lifecycle(self):
        cases = list(
            run.cases(self.worker, self.library, [], ["inflate-init"], self.path)
        )
        self.assertEqual(len(cases), 11)
        for name, args in cases:
            with self.subTest(name=name):
                record = run.measure(
                    self.worker, [self.library] * 2, args, 1, dict(warmup=1, pairs=2)
                )
                self.assertIsNone(record["input"])
                self.assertEqual(record["allocator_peak_bytes"], (7160, 7160))
