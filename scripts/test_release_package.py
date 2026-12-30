"""Offline regression tests for release manifests (Python 3.11+)."""

import hashlib
import importlib.util
import json
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    'release_builder', Path(__file__).with_name('build_rust_release.py')
)
builder = importlib.util.module_from_spec(spec)
spec.loader.exec_module(builder)


class ReleaseTests(unittest.TestCase):
    def test_manifest_includes_transitive_checksums(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.lock').write_text(
                'version = 4\n[[package]]\nname = "transitive"\nversion = "1.2.3"\nchecksum = "abc"\n',
                encoding='utf-8',
            )
            with patch.object(builder, 'ROOT', root):
                result = json.loads(builder.dependency_manifest())
            self.assertEqual(result['format'], 'cargo-lock')
            self.assertEqual(result['packages'][0]['checksum'], 'abc')

    def test_archive_version_hashes_and_reproducibility(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.toml').write_text(
                '[workspace.package]\nversion = "0.1.0"\n', encoding='utf-8'
            )
            (root / 'Cargo.lock').write_text('version = 4\n', encoding='utf-8')
            exe = root / 'test.exe'
            (root / 'assets/ui').mkdir(parents=True)
            (root / 'assets/ui/LUCIDE-LICENSE.txt').write_text('lucide-license', encoding='utf-8')
            (root / 'assets/ui/LOOM-HINT-LICENSE.txt').write_text('hint-license', encoding='utf-8')
            (root / 'assets/E7M-LICENSE.txt').write_text('e7m-license', encoding='utf-8')
            exe.write_bytes(b'test executable')
            dist = root / 'release' / 'portable'
            archive = root / 'release' / 'portable.zip'
            with (
                patch.object(builder, 'ROOT', root),
                patch.object(builder, 'DIST', dist),
                patch.object(builder, 'ZIP_PATH', archive),
            ):
                builder.package(exe)
                first = archive.read_bytes()
                builder.package(exe)
                self.assertEqual(first, archive.read_bytes())
            with zipfile.ZipFile(archive) as package:
                names = set(package.namelist())
                self.assertIn(builder.EXE_NAME, names)
                self.assertEqual(builder.EXE_NAME, 'E7-Loom.exe')
                self.assertEqual(builder.DIST.name, 'E7-Loom-portable')
                self.assertEqual(builder.ZIP_PATH.name, 'E7-Loom-portable.zip')
                version_info = json.loads(package.read('version.json'))
                self.assertEqual(version_info['name'], 'E7-Loom')
                self.assertEqual(version_info['version'], '0.1.0')
                self.assertIn(b'lucide-license', package.read('LICENSE.txt'))
                self.assertIn(b'hint-license', package.read('LICENSE.txt'))
                self.assertIn(b'e7m-license', package.read('LICENSE.txt'))
                lines = package.read('SHA256SUMS.txt').decode('ascii').splitlines()
                self.assertEqual(len(lines), 5)
                for line in lines:
                    digest, name = line.split('  ', 1)
                    self.assertEqual(digest, hashlib.sha256(package.read(name)).hexdigest())
            expected = hashlib.sha256(archive.read_bytes()).hexdigest()
            self.assertTrue(archive.with_suffix('.zip.sha256').read_text().startswith(expected))


if __name__ == '__main__':
    unittest.main()
