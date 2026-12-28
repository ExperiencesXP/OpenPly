"""Offline tests for the reproducible research-data orchestrator."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock


MODULE_PATH = Path(__file__).resolve().parents[1] / "rebuild.py"
SPEC = importlib.util.spec_from_file_location("openply_rebuild", MODULE_PATH)
rebuild = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(rebuild)


class FakeResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_args):
        self.close()
        return False


class RebuildTests(unittest.TestCase):
    def test_data_root_honours_openply_data(self):
        with mock.patch.dict(os.environ, {"OPENPLY_DATA": "D:/tmp/openply-test"}):
            self.assertEqual(rebuild.data_root(), Path("D:/tmp/openply-test"))

    def test_verified_download_is_an_idempotent_cache_hit(self):
        payload = b"pinned source\n"
        digest = hashlib.sha256(payload).hexdigest()
        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "source.txt"
            destination.write_bytes(payload)

            def forbidden(*_args, **_kwargs):
                raise AssertionError("network must not be used for a verified cache hit")

            actual = rebuild.download(
                "https://example.invalid/source", destination, digest, opener=forbidden
            )
            self.assertEqual(actual, digest)
            self.assertEqual(destination.read_bytes(), payload)

    def test_gzip_compressor_uses_join_python_only_when_it_has_standard_zlib(self):
        join = Path("venv/bin/python")
        with mock.patch.object(rebuild, "uses_standard_zlib", return_value=True):
            self.assertEqual(rebuild.gzip_compressor(None, join), [str(join)])
        with mock.patch.object(rebuild, "uses_standard_zlib", return_value=False):
            with self.assertRaisesRegex(ValueError, "--gzip-python"):
                rebuild.gzip_compressor(None, join)
            self.assertEqual(
                rebuild.gzip_compressor("/opt/python3.12/bin/python3", join),
                ["/opt/python3.12/bin/python3"],
            )

    def test_uses_standard_zlib_checks_the_interpreter_probe(self):
        completed = mock.Mock(returncode=0)
        with mock.patch.object(rebuild.subprocess, "run", return_value=completed) as run:
            self.assertTrue(rebuild.uses_standard_zlib("python"))
        self.assertEqual(run.call_args.args[0][0], "python")
        self.assertFalse(run.call_args.kwargs["check"])

    def test_download_is_atomic_and_hash_checked(self):
        payload = b"new source\n"
        digest = hashlib.sha256(payload).hexdigest()
        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "nested" / "source.txt"
            actual = rebuild.download(
                "https://example.invalid/source",
                destination,
                digest,
                opener=lambda *_args, **_kwargs: FakeResponse(payload),
            )
            self.assertEqual(actual, digest)
            self.assertEqual(destination.read_bytes(), payload)

            other = Path(temporary) / "other.txt"
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                rebuild.download(
                    "https://example.invalid/bad",
                    other,
                    digest,
                    opener=lambda *_args, **_kwargs: FakeResponse(b"wrong"),
                )
            self.assertFalse(other.exists())
            self.assertFalse(list(other.parent.glob(f".{other.name}.part-*")))


if __name__ == "__main__":
    unittest.main()
