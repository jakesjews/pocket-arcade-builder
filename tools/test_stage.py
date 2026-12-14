import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path

from tools.stage import plan, stage


class StagingTests(unittest.TestCase):
    def test_plan_matches_version_and_skips_uninstalled(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            core = root / "Cores" / "EmDav.SSV" / "core.json"
            core.parent.mkdir(parents=True)
            core.write_text(
                '{"core":{"metadata":{"version":"0.2.2","platform_ids":["ssv"]}}}'
            )
            requested = plan(root, None)
            self.assertIn("st010.zip", requested)
            self.assertIn("vasara.zip", requested)
            self.assertNotIn("sfex.zip", requested)
            self.assertFalse((root / "Assets").exists())
            core.write_text(core.read_text().replace("0.2.2", "future"))
            with self.assertRaises(ValueError):
                plan(root, "EmDav.SSV")

    def test_no_overwrite_or_unrelated_archives(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "inputs" / "demo.zip"
            with zipfile.ZipFile(root / dest.name, "w") as out:
                out.writestr("../unused", b"data")
            with self.assertRaises(ValueError):
                stage(str(root), dest, {0})
            self.assertFalse(dest.exists())
            wanted = {zlib.crc32(b"data")}
            stage(str(root), dest, wanted)
            self.assertEqual(dest.read_bytes(), (root / dest.name).read_bytes())
            dest.write_bytes(b"old")
            with self.assertRaises(FileExistsError):
                stage(str(root), dest, wanted)
            self.assertEqual(dest.read_bytes(), b"old")
