"""Acceptance tests for signal control through both simulation backends."""

from __future__ import annotations

import json
import subprocess
from collections.abc import Iterator
from dataclasses import asdict, replace
from pathlib import Path

import pytest

from movara import EnvironmentSpec, LocalSession, RemoteSession, ScenarioConfig, SignalControllerConfig


@pytest.fixture(params=['local', 'remote'])
def session(request: pytest.FixtureRequest) -> Iterator[LocalSession | RemoteSession]:
    if request.param == 'local':
        yield LocalSession()
        return

    server = Path(__file__).resolve().parents[2] / '.cache' / 'target' / 'debug' / 'movara-server.exe'
    assert server.is_file(), f'missing built server binary: {server}'
    with subprocess.Popen(
        [str(server), '--bind', '127.0.0.1:0', '--lockstep'], stdout=subprocess.PIPE, text=True
    ) as proc:
        try:
            assert proc.stdout is not None
            line = proc.stdout.readline().strip()
            prefix = 'MOVARA_SERVER_LISTENING '
            assert line.startswith(prefix), f'unexpected server output: {line}'
            host, port = line.removeprefix(prefix).rsplit(':', 1)
            with RemoteSession(host, int(port)) as remote:
                yield remote
        finally:
            proc.terminate()
            proc.wait(timeout=5)


def test_signal_strategies_and_manual_control(session: LocalSession | RemoteSession) -> None:
    initial = session.snapshot_dict()['junction_signals']
    (junction,) = initial
    junction_id = junction['junction_id']

    for strategy in ('Actuated', 'GreenWave', 'MaxPressure', 'FixedTime'):
        config = SignalControllerConfig(
            strategy=strategy, min_green_s=5.0, max_green_s=25.0, progression_axis='Y'
        )
        session.set_signal_controller(config)
        assert asdict(config).items() <= session.snapshot_dict()['signal_controller'].items()

    timing = {'ns_green_s': 10.0, 'ew_green_s': 15.0, 'yellow_s': 2.0, 'all_red_s': 0.5, 'offset_s': 1.5}
    session.set_junction_signal(junction_id, **timing, override_mode='HoldNorthSouthGreen')
    session.step()
    (held,) = session.snapshot_dict()['junction_signals']
    assert held['junction_id'] == junction_id
    assert timing.items() <= held['timing'].items()
    assert held['override_mode'] == 'HoldNorthSouthGreen'
    assert held['phase'] == 'NorthSouthGreen'
    assert (held['north_south'], held['east_west']) == ('Green', 'Red')
    assert held['remaining_s'] is None

    session.advance_junction_signal_phase(junction_id)
    (advanced,) = session.snapshot_dict()['junction_signals']
    assert advanced['override_mode'] == 'Auto'
    assert advanced['phase'] == 'NorthSouthYellow'
    assert (advanced['north_south'], advanced['east_west']) == ('Yellow', 'Red')
    assert advanced['remaining_s'] == pytest.approx(2.0)


def test_scenario_signal_controller_json_and_apply(tmp_path: Path) -> None:
    session = LocalSession()
    scenario = ScenarioConfig(
        name='Signals',
        seed=42,
        dt=0.02,
        environment=EnvironmentSpec(56.0, 35.0, 'Clear', 0.0, 2_000.0, 0.15, 0.0, 0.0),
        hazards=[],
    )
    path = tmp_path / 'scenario.json'
    scenario.to_json(path)
    assert 'signal_controller' not in json.loads(path.read_text(encoding='utf-8'))
    assert ScenarioConfig.from_json(path) == scenario

    config = SignalControllerConfig(strategy='GreenWave', progression_speed_mps=17.0)
    configured = replace(scenario, signal_controller=config)
    configured.to_json(path)
    loaded = ScenarioConfig.from_json(path)
    assert loaded == configured
    loaded.apply_to_session(session)
    controller = session.snapshot_dict()['signal_controller']
    assert asdict(config).items() <= controller.items()

    scenario.apply_to_session(session)
    assert session.snapshot_dict()['signal_controller'] == controller
