"""Reject damaged packages before constructing a local traffic session."""

import json
from pathlib import Path

import pytest

from movara import LocalSession


def test_scene_requires_manifest(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match='manifest'):
        LocalSession.from_scene(tmp_path / 'visual.scn')


def test_scene_validates_road_data_without_visual_assets(tmp_path: Path) -> None:
    manifest = tmp_path / 'scene.movara'
    key = '0' * 64
    info = {'format': 'movara.scene', 'version': 99, 'name': 'test', 'network': key}
    manifest.write_text(json.dumps(info), encoding='utf-8')
    with pytest.raises(RuntimeError, match='version'):
        LocalSession.from_scene(manifest)

    info['version'] = 1
    manifest.write_text(json.dumps(info), encoding='utf-8')
    (tmp_path / f'{key}.json').write_text('{}', encoding='utf-8')
    with pytest.raises(RuntimeError, match='checksum'):
        LocalSession.from_scene(manifest)
