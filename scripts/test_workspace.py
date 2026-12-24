"""Check repository boundaries that cargo accepts but Movara does not."""

import json
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Workspace(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        workspace = json.loads(
            subprocess.check_output(
                ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
                cwd=ROOT,
            )
        )
        cls.packages = {p["name"]: p for p in workspace["packages"]}

    def test_headless_libraries(self):
        for name, allowed in (
            ("movara-core", set()),
            ("movara-scene", {"movara-core"}),
        ):
            direct = {
                d["name"]
                for d in self.packages[name]["dependencies"]
                if d["kind"] != "dev"
            }
            with self.subTest(package=name):
                self.assertLessEqual(direct & self.packages.keys(), allowed)
                self.assertFalse(direct & {"axum", "tokio", "reqwest", "pyo3"}, direct)

    def test_tracked_paths(self):
        files = (
            subprocess.check_output(
                ["git", "ls-files", "-z", "--", ".", ":!archive", ":!docs/archive"],
                cwd=ROOT,
            )
            .decode()
            .split("\0")
        )
        manifests = {
            str(Path(package["manifest_path"]).relative_to(ROOT))
            for package in self.packages.values()
        }
        self.assertEqual({f for f in files if f.endswith("/Cargo.toml")}, manifests)
        self.assertEqual(
            [f for f in files if Path(f).name == "Cargo.lock"], ["Cargo.lock"]
        )
        for path in files:
            self.assertFalse(path.startswith((".local/", ".cache/", "target/")), path)
            if path.startswith("docs/") and path.endswith(".md"):
                self.assertTrue(
                    path.startswith(("docs/zh/", "docs/en/", "docs/diagrams/")), path
                )
