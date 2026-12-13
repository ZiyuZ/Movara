"""End-to-end checks for scripts/scene.py, independent of Godot and the native bindings."""

import json
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
EXAMPLES = HERE.parent / 'assets' / 'examples'


def read(path):
    return json.loads(path.read_text(encoding='utf-8'))


class SceneTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.project = Path(tmp.name) / 'district.movara.json'
        self.scene = Path(tmp.name) / 'district.scene.json'
        self.cli('init')

    def cli(self, command, edits=None, success=True):
        result = subprocess.run(
            [sys.executable, HERE / 'scene.py', self.project, command],
            input=json.dumps(edits),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0 if success else 2, result.stderr)
        if success:
            return json.loads(result.stdout)
        self.assertNotIn('Traceback', result.stderr)
        return result.stderr

    def test_district_reproducible(self):
        stats = self.cli('validate')
        self.assertEqual(stats['roads'], 6)
        self.assertTrue(all(stats.values()))
        for path in (self.project, self.scene):
            self.assertEqual(read(path), read(EXAMPLES / path.name))
        self.cli('init', success=False)
        project = read(self.project)
        project['roads'].reverse()
        self.project.write_text(json.dumps(project), encoding='utf-8')
        self.scene.unlink()
        self.cli('generate')
        self.cli('generate')
        self.assertEqual(read(self.scene), read(EXAMPLES / self.scene.name))

    def test_hand_edits_survive_road_changes(self):
        before = read(self.scene)
        house, neighbor = before['buildings'][:2]
        tree = before['trees'][0]
        self.cli(
            'apply',
            [
                dict(kind='buildings', id=house['id'], set=dict(height=12)),
                dict(kind='trees', id=tree['id'], delete=True),
                dict(kind='trees', id='linden', add=dict(position=[0, 0, 0], height=6, crown_diameter=4)),
            ],
        )
        self.cli(
            'apply',
            [
                dict(kind='roads', id=1, move=[0, 3]),
                dict(kind='trees', id='linden', move=[2, 3]),
            ],
        )
        after = read(self.scene)
        houses = {obj['id']: obj for obj in after['buildings']}
        trees = {obj['id']: obj for obj in after['trees']}
        self.assertEqual(houses[house['id']], dict(house, height=12))
        self.assertEqual(houses[neighbor['id']]['footprint'][0][1], neighbor['footprint'][0][1] + 3)
        self.assertNotIn(tree['id'], trees)
        self.assertEqual(trees['linden']['position'], [2, 3, 0])
        self.cli('validate')

    def test_invalid_batch_leaves_both_files_intact(self):
        original = self.project.read_bytes(), self.scene.read_bytes()
        for edit in [
            dict(kind='roads', id=1, move=[0, 112]),
            dict(kind='roads', id=3, move=[-100, 0]),
            dict(kind='roads', id=6, set=dict(bend=120)),
            dict(kind='roads', id=5, set=dict(ramp_length=99)),
            dict(kind='roads', id=5, set=dict(ramp_length=191)),
            dict(kind='buildings', id='r1-0-minus-b0', move=[0, 14]),
            dict(kind='plazas', id='test', add=dict(footprint=[[0, 0], [2, 2], [0, 2], [2, 0]], elevation=0)),
        ]:
            with self.subTest(edit=edit):
                self.cli('apply', [dict(kind='roads', id=2, set=dict(reverse=2)), edit], success=False)
                self.assertEqual(original, (self.project.read_bytes(), self.scene.read_bytes()))

    def test_generate_custom_grid(self):
        self.project.write_text(
            json.dumps(
                dict(
                    version=1,
                    grid=True,
                    roads=[dict(id=7, start=[0, 40], end=[0, -40], forward=2, reverse=1)],
                )
            ),
            encoding='utf-8',
        )
        self.scene.unlink()
        stats = self.cli('generate')
        self.assertGreater(stats['buildings'], 0)
        self.assertTrue(all(t['id'].startswith('r7-') for t in read(self.scene)['trees']))
        self.cli(
            'apply', [dict(kind='roads', id=8, add=dict(start=[-60, 0], end=[60, 0], forward=1, reverse=1))]
        )
        self.assertEqual(self.cli('validate')['roads'], 2)
