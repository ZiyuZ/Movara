"""Acceptance tests for scenario persistence and local and remote injection."""

from __future__ import annotations

import json
import subprocess
from dataclasses import replace
from pathlib import Path
from unittest.mock import Mock, call

import numpy as np
import pytest

from movara import (
    Action,
    EnvironmentSpec,
    EventSpec,
    HazardSpec,
    LocalSession,
    RemoteSession,
    ScenarioConfig,
    SignalControllerConfig,
    Target,
    Trigger,
    _native,
)


@pytest.fixture
def scenario() -> ScenarioConfig:
    return ScenarioConfig(
        name='雨天路障',
        seed=2026,
        dt=0.04,
        environment=EnvironmentSpec(19.0, -68.0, 'Rain', 0.6, 350.0, 0.85, 0.7, 0.0),
        hazards=[
            HazardSpec('Cone', 30.0, -4.0, 0.0, 0.25),
            HazardSpec('FallenCargo', 41.0, -4.0, 0.0, 0.0),
        ],
    )


@pytest.mark.parametrize(
    'traffic_model', ['IdmStandard', 'IdmCautious', 'IdmAggressive', 'Krauss', 'Gipps', 'CarlaTm']
)
def test_scenario_json_round_trip(tmp_path: Path, scenario: ScenarioConfig, traffic_model: str) -> None:
    scenario = replace(scenario, traffic_model=traffic_model)
    path = tmp_path / 'scenario.json'
    scenario.to_json(path)
    data = json.loads(path.read_text(encoding='utf-8'))
    assert set(data) == {'name', 'seed', 'dt', 'environment', 'hazards', 'traffic_model'}
    assert data['name'] == '雨天路障'
    assert data['traffic_model'] == traffic_model
    assert ScenarioConfig.from_json(path) == scenario


def test_scenario_json_loads_old_files_with_default_traffic_model(
    tmp_path: Path, scenario: ScenarioConfig
) -> None:
    path = tmp_path / 'scenario.json'
    scenario.to_json(path)
    data = json.loads(path.read_text(encoding='utf-8'))
    del data['traffic_model']
    path.write_text(json.dumps(data), encoding='utf-8')
    assert ScenarioConfig.from_json(path).traffic_model == 'IdmStandard'

    data['traffic_model'] = 'krauss'
    path.write_text(json.dumps(data), encoding='utf-8')
    with pytest.raises(ValueError, match='traffic_model'):
        ScenarioConfig.from_json(path)


def test_sandstorm_night_scenario_json_round_trip(tmp_path: Path, scenario: ScenarioConfig) -> None:
    environment = EnvironmentSpec(-12.0, 160.0, 'Sandstorm', 0.85, 85.0, 0.85, 0.0, 0.0)
    scenario = replace(scenario, environment=environment)
    path = tmp_path / 'scenario.json'
    scenario.to_json(path)
    assert json.loads(path.read_text(encoding='utf-8'))['environment']['weather'] == 'Sandstorm'
    assert ScenarioConfig.from_json(path) == scenario

    with pytest.raises(ValueError, match='precip_intensity'):
        replace(environment, precip_intensity=1.01)


@pytest.mark.parametrize(
    ('section', 'field', 'value'),
    [
        ('scenario', 'dt', 0.0),
        ('scenario', 'dt', -0.1),
        ('scenario', 'dt', float('nan')),
        ('scenario', 'seed', -1),
        ('scenario', 'traffic_model', 'InvalidModel'),
        ('scenario', 'traffic_model', None),
        ('environment', 'cloud_cover', 1.01),
        ('environment', 'weather', 'InvalidWeather'),
        ('environment', 'fog_visibility_m', 0.0),
        ('environment', 'sun_elevation_deg', -91.0),
        ('hazard', 'kind', 'InvalidHazard'),
        ('hazard', 'yaw', float('inf')),
    ],
)
def test_invalid_scenario_parameters(
    scenario: ScenarioConfig, section: str, field: str, value: object
) -> None:
    spec = {'scenario': scenario, 'environment': scenario.environment, 'hazard': scenario.hazards[0]}
    with pytest.raises(ValueError, match=field):
        replace(spec[section], **{field: value})


def test_scenario_json_validates_nested_data(tmp_path: Path, scenario: ScenarioConfig) -> None:
    path = tmp_path / 'scenario.json'
    scenario.to_json(path)
    data = json.loads(path.read_text(encoding='utf-8'))
    data['hazards'][0]['kind'] = 'InvalidHazard'
    path.write_text(json.dumps(data), encoding='utf-8')
    with pytest.raises(ValueError, match='kind'):
        ScenarioConfig.from_json(path)

    data['environment']['client_render_setting'] = True
    path.write_text(json.dumps(data), encoding='utf-8')
    with pytest.raises(ValueError, match='client_render_setting'):
        ScenarioConfig.from_json(path)


def test_apply_requires_matching_session(scenario: ScenarioConfig) -> None:
    for session in (
        LocalSession(dt=scenario.dt, seed=scenario.seed + 1),
        LocalSession(dt=scenario.dt * 2, seed=scenario.seed),
    ):
        with pytest.raises(ValueError, match='dt and seed'):
            scenario.apply_to_session(session)


def test_scenario_methods_require_native_rebuild(
    monkeypatch: pytest.MonkeyPatch, scenario: ScenarioConfig
) -> None:
    session = LocalSession(dt=scenario.dt, seed=scenario.seed)
    monkeypatch.setattr(session, '_sim', object())
    for inject in (
        lambda: session.set_environment_preset('Rain', 'Dusk'),
        lambda: session.set_environment_params(19.0, -68.0, 'Rain', 0.6, 350.0, 0.85, 0.7, 0.0),
        lambda: session.spawn_hazard('Cone', 30.0, -4.0, 0.0, 0.25),
        session.clear_hazards,
        lambda: scenario.apply_to_session(session),
    ):
        with pytest.raises(RuntimeError, match='^Native extension requires rebuild via maturin develop$'):
            inject()


def test_apply_checks_required_native_methods_before_mutating(
    monkeypatch: pytest.MonkeyPatch, scenario: ScenarioConfig
) -> None:
    session = LocalSession(dt=scenario.dt, seed=scenario.seed)
    native = Mock(spec=['set_environment_params', 'clear_hazards'])
    monkeypatch.setattr(session, '_sim', native)
    with pytest.raises(RuntimeError, match='requires rebuild'):
        scenario.apply_to_session(session)
    assert native.mock_calls == []


def test_apply_forwards_environment_and_replaces_hazards_in_order(
    monkeypatch: pytest.MonkeyPatch, scenario: ScenarioConfig
) -> None:
    session = LocalSession(dt=scenario.dt, seed=scenario.seed)
    native = Mock(spec=['set_environment_params', 'clear_hazards', 'spawn_hazard'])
    monkeypatch.setattr(session, '_sim', native)
    scenario.apply_to_session(session)
    assert native.mock_calls == [
        call.set_environment_params(
            sun_elevation_deg=19.0,
            sun_azimuth_deg=-68.0,
            weather='Rain',
            precip_intensity=0.6,
            fog_visibility_m=350.0,
            cloud_cover=0.85,
            road_wetness=0.7,
            snow_cover=0.0,
        ),
        call.clear_hazards(),
        call.spawn_hazard(kind='Cone', x=30.0, y=-4.0, z=0.0, yaw=0.25),
        call.spawn_hazard(kind='FallenCargo', x=41.0, y=-4.0, z=0.0, yaw=0.0),
    ]


def test_local_environment_and_hazard_snapshots(scenario: ScenarioConfig) -> None:
    methods = ('set_environment_preset', 'set_environment_params', 'spawn_hazard', 'clear_hazards')
    available_methods = [method for method in methods if hasattr(_native.NativeSimulation, method)]
    if not available_methods:
        pytest.skip('Native extension requires rebuild via maturin develop')
    assert tuple(available_methods) == methods

    session = LocalSession(dt=scenario.dt, seed=scenario.seed, empty=True)
    session.set_environment_preset('Fog', 'Dusk')
    environment = session.snapshot_dict()['environment']
    assert environment['fog_visibility_m'] == pytest.approx(65.0)
    assert environment['sun_elevation_deg'] == pytest.approx(6.0)

    session.set_environment_preset('Sandstorm', 'Night')
    environment = session.snapshot_dict()['environment']
    assert environment['precipitation'] == {'Sandstorm': {'intensity': 0.85}}
    assert environment['sun_elevation_deg'] == -12.0
    assert environment['sand_cover'] == 0.75

    session.set_environment_params(33.0, 45.0, 'Snow', 0.5, 190.0, 0.8, 0.0, 0.4)
    environment = session.snapshot_dict()['environment']
    assert environment['precipitation']['Snow']['intensity'] == pytest.approx(0.5)
    assert environment['snow_cover'] == pytest.approx(0.4)

    hazard_id = session.spawn_hazard('Debris', 12.0, 3.0, 0.0, 0.5)
    (hazard,) = session.snapshot_dict()['hazards']
    assert hazard['id'] == hazard_id
    assert hazard['kind'] == 'Debris'
    assert hazard['pose']['position'] == {'x': 12.0, 'y': 3.0, 'z': 0.0}
    assert hazard['pose']['yaw'] == pytest.approx(0.5)

    scenario.apply_to_session(session)
    snapshot = session.snapshot_dict()
    environment = snapshot['environment']
    assert environment['precipitation']['Rain']['intensity'] == pytest.approx(0.6)
    for field in (
        'sun_elevation_deg',
        'sun_azimuth_deg',
        'fog_visibility_m',
        'cloud_cover',
        'road_wetness',
        'snow_cover',
    ):
        assert environment[field] == pytest.approx(getattr(scenario.environment, field))
    assert [hazard['kind'] for hazard in snapshot['hazards']] == ['Cone', 'FallenCargo']
    assert len({hazard['id'] for hazard in snapshot['hazards']}) == 2
    for hazard, spec in zip(snapshot['hazards'], scenario.hazards, strict=True):
        assert hazard['pose']['position'] == {'x': spec.x, 'y': spec.y, 'z': spec.z}
        assert hazard['pose']['yaw'] == pytest.approx(spec.yaw)

    session.apply_scenario(scenario)
    assert [hazard['kind'] for hazard in session.snapshot_dict()['hazards']] == ['Cone', 'FallenCargo']
    session.clear_hazards()
    assert session.snapshot_dict()['hazards'] == []
    assert session.tick == 0


@pytest.mark.parametrize(
    ('model', 'override'),
    [
        (None, False),
        (None, True),
        ('IdmStandard', False),
        ('IdmCautious', False),
        ('IdmAggressive', False),
        ('Krauss', False),
        ('Gipps', False),
        ('CarlaTm', False),
        ('MovaraNative', False),
        ('IdmCautious', True),
    ],
)
def test_server_scenario_matches_local_after_reset(
    tmp_path: Path, scenario: ScenarioConfig, model: str | None, override: bool
) -> None:
    root = Path(__file__).resolve().parents[2]
    server = root / '.cache/target/debug/movara-server.exe'
    path = tmp_path / 'scenario.json'
    scene = root / 'assets/examples/district.movara.json' if model else None
    fog = replace(scenario.environment, weather='Fog', precip_intensity=0.0, fog_visibility_m=28.0)
    scenario = replace(
        scenario,
        signal_controller=SignalControllerConfig(strategy='Actuated', max_green_s=22.0),
        traffic_model=model or 'IdmStandard',
        events=[EventSpec('fog', Trigger.manual(), Target.world(), Action.weather_transition(fog, 0.0))],
    )
    scenario.to_json(path)
    args = [str(server), '--bind', '127.0.0.1:0', '--lockstep', '--scenario', str(path)]
    if scene:
        args.extend(['--scene', str(scene)])
    if override:
        model = 'Gipps' if scene else 'IdmStandard'
        args.extend(['--dt', '0.03', '--seed', '83', '--traffic-model', model])
        scenario = replace(scenario, dt=0.03, seed=83, traffic_model=model)
    local = LocalSession(dt=scenario.dt, seed=scenario.seed, xodr_path=scene)
    local.apply_scenario(scenario)
    with subprocess.Popen(args, stdout=subprocess.PIPE, text=True) as proc:
        try:
            assert proc.stdout is not None
            line = proc.stdout.readline().strip()
            assert line.startswith('MOVARA_SERVER_LISTENING ')
            with RemoteSession(port=int(line.rsplit(':', 1)[1])) as remote:
                initial = remote.snapshot_dict()
                assert initial['environment'] == scenario.environment.to_state_dict()
                assert initial['signal_controller'] == local.snapshot_dict()['signal_controller']
                assert len(initial['hazards']) == len(scenario.hazards)
                for actual, spec in zip(initial['hazards'], scenario.hazards, strict=True):
                    assert actual['kind'] == spec.kind
                    assert actual['pose']['position'] == {'x': spec.x, 'y': spec.y, 'z': spec.z}
                    assert actual['pose']['yaw'] == spec.yaw
                for _ in range(10):
                    np.testing.assert_array_equal(local.snapshot_array(), remote.snapshot_array())
                    signals = local.snapshot_dict()['junction_signals']
                    assert signals == remote.snapshot_dict()['junction_signals']
                    local.step()
                    assert remote.step()['dt'] == scenario.dt
                assert remote.trigger_event('fog')
                remote.step()
                assert remote.snapshot_dict()['environment']['fog_visibility_m'] == 28.0
                remote.clear_hazards()
                assert remote.reset() == initial
                assert remote.trigger_event('fog')
                assert remote.step()['dt'] == scenario.dt
                assert remote.snapshot_dict()['environment']['fog_visibility_m'] == 28.0
        finally:
            proc.terminate()
            proc.wait(timeout=5)


def test_remote_environment_and_hazard_snapshots(scenario: ScenarioConfig) -> None:
    repo_root = Path(__file__).resolve().parents[2]
    server_exe = repo_root / '.cache' / 'target' / 'debug' / 'movara-server.exe'
    assert server_exe.exists(), f'missing built server binary: {server_exe}'

    with subprocess.Popen(
        [str(server_exe), '--bind', '127.0.0.1:0', '--lockstep'],
        stdout=subprocess.PIPE,
        text=True,
    ) as proc:
        try:
            assert proc.stdout is not None
            line = proc.stdout.readline().strip()
            prefix = 'MOVARA_SERVER_LISTENING '
            assert line.startswith(prefix), f'unexpected server output: {line}'
            host, port = line.removeprefix(prefix).rsplit(':', 1)
            with (
                RemoteSession(host, int(port), client_name='scenario-controller') as controller,
                RemoteSession(host, int(port), client_name='scenario-observer', role='Observer') as observer,
            ):
                controller.set_environment_preset('Fog', 'Dusk')
                env = observer.snapshot_dict()['environment']
                assert env == pytest.approx(
                    {
                        'sun_elevation_deg': 6.0,
                        'sun_azimuth_deg': 138.0,
                        'precipitation': 'None',
                        'fog_visibility_m': 65.0,
                        'cloud_cover': 0.65,
                        'road_wetness': 0.0,
                        'snow_cover': 0.0,
                        'sand_cover': 0.0,
                        'global_friction_scale': 1.0,
                    }
                )

                with pytest.raises(ValueError, match='weather'):
                    controller.set_environment_preset('sandstorm', 'Night')
                with pytest.raises(ValueError, match='sun'):
                    controller.set_environment_preset('Sandstorm', 'night')

                controller.set_environment_preset('Clear', 'Night')
                env = observer.snapshot_dict()['environment']
                assert env['fog_visibility_m'] == 1_200.0
                assert env['cloud_cover'] == 0.25

                controller.set_environment_preset('Sandstorm', 'Night')
                env = observer.snapshot_dict()['environment']
                assert env['precipitation'] == {'Sandstorm': {'intensity': 0.85}}
                assert env['sun_elevation_deg'] == -12.0
                assert env['sun_azimuth_deg'] == 160.0
                assert env['global_friction_scale'] == 0.60
                assert env['sand_cover'] == 0.75

                controller.set_environment_params(-12.0, 160.0, 'Sandstorm', 0.5, 110.0, 0.8, 0.0, 0.0)
                env = observer.snapshot_dict()['environment']
                assert env['precipitation'] == {'Sandstorm': {'intensity': 0.5}}
                assert env['sand_cover'] == pytest.approx(0.44)
                assert env['global_friction_scale'] == pytest.approx(0.824)

                controller.set_environment_preset('Snow', 'Noon')
                env = observer.snapshot_dict()['environment']
                assert env['precipitation'] == {'Snow': {'intensity': 0.7}}
                assert env['global_friction_scale'] == 0.42

                spec = scenario.environment
                controller.set_environment_params(
                    spec.sun_elevation_deg,
                    spec.sun_azimuth_deg,
                    spec.weather,
                    spec.precip_intensity,
                    spec.fog_visibility_m,
                    spec.cloud_cover,
                    spec.road_wetness,
                    spec.snow_cover,
                )
                env = observer.snapshot_dict()['environment']
                assert env['precipitation'] == {'Rain': {'intensity': 0.6}}
                assert env['global_friction_scale'] == pytest.approx(0.776)
                for field in (
                    'sun_elevation_deg',
                    'sun_azimuth_deg',
                    'fog_visibility_m',
                    'cloud_cover',
                    'road_wetness',
                    'snow_cover',
                ):
                    assert env[field] == pytest.approx(getattr(spec, field))

                hazard = scenario.hazards[0]
                hazard_id = controller.spawn_hazard(hazard.kind, hazard.x, hazard.y, hazard.z, hazard.yaw)
                (spawned,) = observer.snapshot_dict()['hazards']
                assert spawned['id'] == hazard_id
                assert spawned['kind'] == hazard.kind
                assert spawned['pose']['position'] == {'x': hazard.x, 'y': hazard.y, 'z': hazard.z}
                assert spawned['pose']['yaw'] == pytest.approx(hazard.yaw)

                controller.clear_hazards()
                snapshot = observer.snapshot_dict()
                assert snapshot['hazards'] == []
                assert snapshot['tick'] == 0
        finally:
            proc.terminate()
            proc.wait(timeout=5)
