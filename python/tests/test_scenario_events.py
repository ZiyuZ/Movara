"""Verify serde, event execution, and the TCP event commands."""

import json
import subprocess
from pathlib import Path

import pytest

from movara import (
    Action,
    EnvironmentSpec,
    EventPhase,
    EventSpec,
    HazardSpec,
    LaneSide,
    LocalSession,
    RemoteSession,
    ScenarioConfig,
    Target,
    TargetResolution,
    Trigger,
    TriggerEdge,
)

FOG = EnvironmentSpec(35.0, 45.0, 'Fog', 0.0, 28.0, 0.9, 0.4, 0.0)


@pytest.fixture
def xodr(tmp_path: Path) -> Path:
    path = tmp_path / 'test.xodr'
    path.write_text(
        """<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="12" length="180" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="180"><line/></geometry></planView>
        <lanes><laneSection s="0">
            <left><lane id="1" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane></left>
            <right>
                <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
                <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
                <lane id="-3" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
            </right>
        </laneSection></lanes></road></OpenDRIVE>""",
        encoding='utf-8',
    )
    return path


def test_scheduled_vehicle_entry(xodr: Path) -> None:
    world = LocalSession.from_opendrive(xodr, target_vehicle_count=0, dt=0.1)
    lane = next(row['index'] for row in world.traffic_lanes() if row['motor_entry'])
    assert not world.traffic_diagnostics()
    with pytest.raises(ValueError, match='lane_index'):
        world.try_enter_vehicle(999)
    first = world.try_enter_vehicle(lane)
    assert first is not None
    assert world.try_enter_vehicle(lane) is None
    assert [row['vehicle_id'] for row in world.traffic_diagnostics()] == [first]
    for _ in range(100):
        world.step()
        second = world.try_enter_vehicle(lane)
        if second is not None:
            assert second == first + 1
            break
    else:
        pytest.fail('entry remained blocked')


@pytest.mark.parametrize(
    'preset', ['IdmStandard', 'IdmCautious', 'IdmAggressive', 'Krauss', 'Gipps', 'CarlaTm', 'MovaraNative']
)
def test_scenario_applies_native_traffic_model(xodr: Path, preset: str) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=2)
    session.set_traffic_model('Gipps')
    config = ScenarioConfig('traffic', 42, 0.02, FOG, [], traffic_model=preset)
    config.apply_to_session(session)
    assert session.traffic_model == preset
    session.step()


@pytest.mark.parametrize('model', ['IdmStandard', 'Krauss', 'Gipps', 'CarlaTm', 'MovaraNative'])
def test_traffic_diagnostics_do_not_change_motion(xodr: Path, model: str) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=6)
    reference = LocalSession.from_opendrive(xodr, target_vehicle_count=6)
    for world in (session, reference):
        world.set_traffic_model(model)
    lanes = session.traffic_lanes()
    assert lanes[0]['key']['road_id'] == '12'
    assert lanes[0]['motor_successors'] == []
    start = {row['vehicle_id']: row for row in session.traffic_diagnostics()}
    assert all(row['step'] is None for row in start.values())
    for _ in range(5):
        session.step()
        reference.step()
        rows = session.traffic_diagnostics()
        assert any(row['step']['leader_id'] for row in rows)
        for row in rows:
            step = row['step']
            before = start[row['vehicle_id']]
            assert step['start_speed'] == before['speed_mps']
            actual = row['station_m'] - before['station_m']
            removed = step['travel_limited_m'] + step['path_limited_m'] + step['swept_clipped_m']
            assert actual + removed == pytest.approx(step['requested_travel_m'])
            assert (row['tm_control'] is not None) == (model == 'CarlaTm')
        start = {row['vehicle_id']: row for row in rows}
    assert session.snapshot_dict() == reference.snapshot_dict()


@pytest.mark.parametrize('model', ['MovaraNative', 'SocialForce', 'CollisionFreeSpeed'])
def test_pedestrian_model_and_visibility(xodr: Path, model: str) -> None:
    session = LocalSession.from_opendrive(
        xodr, target_vehicle_count=1, target_pedestrian_count=8, pedestrian_model=model
    )
    assert session.pedestrian_model == model
    snapshot = session.snapshot_dict()
    walkers = [entity for entity in snapshot['entities'] if entity['kind'] == 'Pedestrian']
    assert len(walkers) == 8
    array = session.snapshot_array()
    assert array.shape == (len(snapshot['entities']), 15)
    assert list(array[:, 0]) == [item['id'] for item in snapshot['entities']]
    assert list(array[:, -1]) == [item['speed'] for item in snapshot['entities']]
    assert (array[:, 1] == 2).sum() == 8
    car = session.traffic_diagnostics()[0]['vehicle_id']
    assert session.pedestrian_occluder(car, walkers[0]['id']) is None
    with pytest.raises(ValueError):
        session.pedestrian_occluder(car, car)
    session.set_pedestrian_model('SocialForce')
    assert session.pedestrian_model == 'SocialForce'
    assert session.snapshot_dict() == snapshot
    with pytest.raises(ValueError):
        session.set_pedestrian_model('Unknown')
    with pytest.raises(ValueError):
        LocalSession.from_opendrive(xodr, target_pedestrian_count=-1)
    session.step()


def test_native_actions_are_atomic_and_acceleration_expires(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=3, target_pedestrian_count=0)
    car, other, _ = session.traffic_diagnostics()
    action = {'vehicle_id': car['vehicle_id'], 'acceleration_mps2': -3.0}
    with pytest.raises(ValueError, match='MovaraNative'):
        session.step_with_actions([action])
    session.set_traffic_model('MovaraNative')
    # Isolate action expiry from pressure build-up.
    session.set_native_config({'braking': {'brake_response_time_s': 0.0}})
    initial = session.snapshot_dict()
    for invalid in (
        action,
        {**action, 'vehicle_id': 9999},
        {**action, 'vehicle_id': other['vehicle_id'], 'next_lane_index': 100},
        {**action, 'acceleration_mps2': float('nan')},
        {**action, 'unknown': 1},
    ):
        with pytest.raises(ValueError):
            session.step_with_actions([action, invalid])
        assert session.snapshot_dict() == initial
    session.step_with_actions([action, {**action, 'vehicle_id': other['vehicle_id']}])
    assert session.tick == 1
    assert session.sim_time == pytest.approx(0.02)
    first, second, last = session.traffic_diagnostics()
    for row in (first, second):
        step = row['step']
        assert step['agent_action']['acceleration_mps2'] == -3.0
        assert row['speed_mps'] <= step['start_speed'] - 0.059
    assert last['step']['agent_action'] is None
    session.step()
    assert all(row['step']['agent_action'] is None for row in session.traffic_diagnostics())
    with pytest.raises(ValueError):
        LocalSession().step_with_actions([action])


def test_per_vehicle_tm_settings_and_route(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=1)
    with pytest.raises(ValueError, match='CarlaTm'):
        session.tm_state(1)
    session.set_traffic_model('CarlaTm')
    session.configure_tm_vehicle(
        1, desired_speed_kmh=18, distance_to_leading_vehicle=3, auto_lane_change=False
    )
    session.set_tm_route(1, [])
    assert session.tm_state(1)['control'] is None
    with pytest.raises(ValueError, match='either'):
        session.configure_tm_vehicle(1, percentage_speed_difference=20, desired_speed_kmh=18)
    with pytest.raises(ValueError):
        session.configure_tm_vehicle(1, ignore_lights_percentage=101)
    with pytest.raises(ValueError):
        session.set_tm_route(1, [999])
    with pytest.raises(ValueError):
        session.tm_state(999)
    session.step()
    state = session.tm_state(1)
    assert state['route'] == [] and state['junction'] is None
    assert state['control']['target_mps'] == 5
    assert state['control']['brake'] > 0
    session.configure_tm_vehicle(1, percentage_speed_difference=20)
    session.step()
    slower = session.tm_state(1)['control']['target_mps']
    session.configure_tm_vehicle(1)
    session.step()
    assert slower == pytest.approx(0.8 * session.tm_state(1)['control']['target_mps'])


def test_model_changes_only_reseed_speeds_before_first_step(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=16)
    initial = session.snapshot_dict()['entities']
    session.set_traffic_model('IdmCautious')
    assert session.snapshot_dict()['entities'] != initial
    session.set_traffic_model('IdmStandard')
    assert session.snapshot_dict()['entities'] == initial
    session.step()
    moving = session.snapshot_dict()['entities']
    session.set_traffic_model('Gipps')
    assert session.snapshot_dict()['entities'] == moving


def test_non_default_traffic_requires_network() -> None:
    session = LocalSession()
    config = ScenarioConfig('traffic', 42, 0.02, FOG, [], traffic_model='Krauss')
    with pytest.raises(ValueError, match='OpenDRIVE'):
        config.apply_to_session(session)


def event_payloads(result: dict, name: str) -> dict:
    return {
        event[name]['event_id']: event[name]
        for event in result['events']
        if isinstance(event, dict) and name in event
    }


def test_event_serde_and_scenario_compatibility(tmp_path: Path) -> None:
    event = EventSpec(
        'brake',
        Trigger.all_of(
            [Trigger.after_event('fog', EventPhase.TRIGGERED, 1.5), Trigger.not_(Trigger.manual())]
        ),
        Target.lead_vehicle(max_distance_m=60.0, resolution=TargetResolution.EXISTING_OR_SPAWN),
        Action.hard_brake(7.5, 0.0, 4.0),
        edge=TriggerEdge.LEVEL,
        max_fires=None,
    )
    expected = {
        'id': 'brake',
        'trigger': {
            'AllOf': [
                {'AfterEvent': {'event_id': 'fog', 'phase': 'Triggered', 'delay_s': 1.5}},
                {'Not': 'Manual'},
            ]
        },
        'target': {
            'role': 'LeadVehicle',
            'filter': {'min_distance_m': None, 'max_distance_m': 60.0, 'ahead_only': False},
            'resolution': 'ExistingOrSpawn',
        },
        'action': {'HardBrake': {'decel_mps2': 7.5, 'target_speed_mps': 0.0, 'hold_s': 4.0}},
        'edge': 'Level',
        'max_fires': None,
        'cooldown_s': 0.0,
    }
    assert event.to_dict() == expected
    assert EventSpec.from_dict(json.loads(json.dumps(expected))) == event
    minimal = {
        'id': 'manual',
        'trigger': 'Manual',
        'target': {'role': 'WorldLocation'},
        'action': {'SignalOverride': {'junction_id': 1, 'override_mode': 'HoldAllRed'}},
    }
    assert EventSpec.from_dict(minimal).max_fires == 1
    assert Target.entity_by_id(7)['role'] == {'EntityById': 7}

    path = tmp_path / 'scenario.json'
    legacy = ScenarioConfig('legacy', 42, 0.02, FOG, []).to_dict()
    assert 'events' not in legacy
    assert ScenarioConfig.from_dict(legacy).events == []
    scenario = ScenarioConfig('experiment', 42, 0.02, FOG, [], events=[event, minimal])
    scenario.to_json(path)
    assert json.loads(path.read_text(encoding='utf-8'))['events'] == [expected, minimal]
    assert ScenarioConfig.from_json(path).events == [event, EventSpec.from_dict(minimal)]


def test_all_trigger_variants_register_on_opendrive(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=1)
    zone = {'Circle': {'center': {'x': 1.0, 'y': 0.0}, 'radius_m': 10.0}}
    lead = Target.lead_vehicle()
    triggers = [
        Trigger.manual(),
        Trigger.at_time(1.0),
        Trigger.after_delay(1.0),
        Trigger.enter_zone(zone, z_range=(-1.0, 1.0)),
        Trigger.leave_zone(zone),
        Trigger.reach_road_station('12', 100.0, lane_id=-1),
        Trigger.near_junction(1, 30.0),
        Trigger.speed_range(min_mps=8.0),
        Trigger.standstill_duration(1.0, 0.1),
        Trigger.traveled_distance(20.0),
        Trigger.relative_distance(lead, 8.0, longitudinal_only=True),
        Trigger.time_to_collision(lead, 2.0),
        Trigger.time_headway(lead, 2.0),
        Trigger.signal_state_is(1, 'NorthSouth', 'Red'),
        Trigger.weather_matches(min_precip=0.2),
        Trigger.after_event('0', EventPhase.SKIPPED),
        Trigger.all_of([Trigger.at_time(2.0)]),
        Trigger.any_of([Trigger.not_(Trigger.at_time(2.0))]),
    ]
    events = [
        EventSpec(str(i), trigger, Target.world(), Action.weather_transition(FOG, 0.1))
        for i, trigger in enumerate(triggers)
    ]
    assert session.register_events(events) == len(triggers)


def test_builtin_scenario_registers_weather_chain_signal_and_hazard(tmp_path: Path) -> None:
    session = LocalSession()
    junction_id = session.snapshot_dict()['junction_signals'][0]['junction_id']
    events: list[EventSpec | dict] = [
        EventSpec('fog', Trigger.manual(), Target.world(), Action.weather_transition(FOG, 0.04)),
        EventSpec(
            'hazard',
            Trigger.after_event('fog'),
            Target.world(),
            Action.spawn_hazard(
                'Cone',
                pose={'position': {'x': 80.0, 'y': 7.0, 'z': 0.0}, 'yaw': 0.0, 'pitch': 0.0, 'roll': 0.0},
            ),
        ),
        EventSpec(
            'signal',
            Trigger.after_event('hazard', EventPhase.TRIGGERED),
            Target.world(),
            Action.signal_override(junction_id, 'HoldAllRed', 1.0),
        ),
        EventSpec('cancelled', Trigger.at_time(0.0), Target.world(), Action.weather_transition(FOG, 0.0)),
        EventSpec(
            'missing', Trigger.at_time(0.0), Target.entity_by_id(999), Action.hard_brake(7.0, 0.0, 0.4)
        ),
    ]
    initial = EnvironmentSpec(56.0, 35.0, 'Clear', 0.0, 2000.0, 0.15, 0.0, 0.0)
    path = tmp_path / 'scenario.json'
    ScenarioConfig('chain', 42, 0.02, initial, [], events=events).to_json(path)
    ScenarioConfig.from_json(path).apply_to_session(session)
    assert session.cancel_event('cancelled') is True
    assert session.trigger_event('fog') is True
    first = session.step()
    assert event_payloads(first, 'ScenarioEventSkipped')['missing']['reason'] == 'NoQualifyingTarget'
    assert set(event_payloads(first, 'ScenarioEventTriggered')) == {'fog'}
    triggered = set()
    completed = set()
    for _ in range(10):
        step = session.step()
        triggered.update(event_payloads(step, 'ScenarioEventTriggered'))
        completed.update(event_payloads(step, 'ScenarioEventCompleted'))
    assert triggered == {'hazard', 'signal'}
    assert 'fog' in completed
    snap = session.snapshot_dict()
    assert snap['environment']['fog_visibility_m'] == 28.0
    assert [hazard['kind'] for hazard in snap['hazards']] == ['Cone']
    assert snap['junction_signals'][0]['override_mode'] == 'HoldAllRed'


@pytest.mark.parametrize(
    ('target', 'action', 'kind'),
    [
        (
            Target.lead_vehicle(resolution='ExistingOrSpawn'),
            Action.hard_brake(7.0, 2.0, 0.4),
            'BackgroundVehicle',
        ),
        (
            Target.adjacent_vehicle(resolution='ExistingOrSpawn'),
            Action.cut_in(LaneSide.EITHER, target_speed_mps=8.0, post_brake_mps2=4.0),
            'BackgroundVehicle',
        ),
        (
            Target.roadside_pedestrian(
                min_distance_m=18.0, max_distance_m=45.0, resolution='ExistingOrSpawn'
            ),
            Action.sudden_cross(3.2),
            'Pedestrian',
        ),
    ],
)
def test_opendrive_actor_events_spawn_safely(xodr: Path, target: dict, action: dict, kind: str) -> None:
    session = LocalSession.from_opendrive(
        xodr,
        target_vehicle_count=1,
        events=[
            EventSpec('cancelled', Trigger.at_time(0.0), Target.world(), Action.weather_transition(FOG, 0.0)),
        ],
    )
    assert session.cancel_event('cancelled') is True
    assert session.register_events([EventSpec('actor', Trigger.manual(), target, action)]) == 1
    assert session.trigger_event('actor') is True
    result = session.step()
    triggered = event_payloads(result, 'ScenarioEventTriggered')
    assert set(triggered) == {'actor'}
    snap = session.snapshot_dict()
    entity = next(entity for entity in snap['entities'] if entity['id'] == triggered['actor']['target_id'])
    assert entity['kind'] == kind
    if kind == 'BackgroundVehicle':
        assert triggered['actor']['spawned_ephemeral']
    if 'HardBrake' in action:
        assert entity['brake_light']
    if 'CutIn' in action:
        assert entity['left_blinker'] or entity['right_blinker']
    if 'SuddenCross' in action:
        assert entity['pedestrian_behavior']['SuddenCross']['speed'] == 3.2
    ego = next(entity for entity in snap['entities'] if entity['kind'] == 'EgoVehicle')
    assert abs(entity['pose']['position']['x'] - ego['pose']['position']['x']) > 5.0


def test_remote_event_lifecycle(tmp_path: Path) -> None:
    server = Path(__file__).resolve().parents[2] / '.cache' / 'target' / 'debug' / 'movara-server.exe'
    path = tmp_path / 'scenario.json'
    action = Action.weather_transition(FOG, 0.0)
    startup = EventSpec('startup', Trigger.manual(), Target.world(), action)
    ScenarioConfig('remote', 42, 0.02, FOG, [], events=[startup]).to_json(path)
    with subprocess.Popen(
        [str(server), '--bind', '127.0.0.1:0', '--lockstep', '--scenario', str(path)],
        stdout=subprocess.PIPE,
        text=True,
    ) as proc:
        try:
            assert proc.stdout is not None
            line = proc.stdout.readline().strip()
            prefix = 'MOVARA_SERVER_LISTENING '
            assert line.startswith(prefix), line
            host, port = line.removeprefix(prefix).rsplit(':', 1)
            with RemoteSession(host, int(port)) as session:
                assert session.trigger_event('startup')
                assert set(event_payloads(session.step(), 'ScenarioEventTriggered')) == {'startup'}
                assert (
                    session.register_events(
                        [
                            EventSpec('fog', Trigger.manual(), Target.world(), action),
                            EventSpec('cancelled', Trigger.at_time(0.0), Target.world(), action).to_dict(),
                        ]
                    )
                    == 2
                )
                assert session.cancel_event('cancelled')
                assert session.trigger_event('fog')
                assert set(event_payloads(session.step(), 'ScenarioEventTriggered')) == {'fog'}
                assert session.snapshot_dict()['environment']['fog_visibility_m'] == 28.0
        finally:
            proc.terminate()
            proc.wait(timeout=5)


def test_native_config_selection_and_validation(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=2)
    first, second = [car['vehicle_id'] for car in session.traffic_diagnostics()]
    default = session.native_config()
    assert default['braking']['mass_kg'] == 1450
    assert default['braking']['brake_response_time_s'] == 0.16
    assert session.native_config(second) == default
    session.set_native_config(
        {'braking': {'mass_kg': 2400}, 'perception': {'range_m': 7.5}}, vehicle_id=first
    )
    session.set_traffic_model('MovaraNative')
    custom = session.native_config(first)
    assert custom['braking']['mass_kg'] == 2400
    assert custom['perception']['range_m'] == 7.5
    assert session.native_config() == session.native_config(second) == default
    custom['braking']['mass_kg'] = 1
    assert session.native_config(first)['braking']['mass_kg'] == 2400
    before = session.snapshot_dict()
    for invalid in (
        {'braking': {'mass_kg': 0}},
        {'braking': {'emergency_decel': float('nan')}},
        {'braking': {'brake_response_time_s': -0.01}},
        {'braking': {'unrecognized': 1}},
        {'braking': []},
        {'perception': {'range_m': -1}},
        {'perception': {'fov_rad': 7}},
        {'perception': {'sample_period_s': -1}},
        {'perception': {'reaction_delay_s': -1}},
        {'unknown': {}},
    ):
        with pytest.raises(ValueError):
            session.set_native_config(invalid)
        assert session.native_config() == default
        assert session.native_config(first)['braking']['mass_kg'] == 2400
    for invalid_id in (-1, 2**64, True, 99999):
        with pytest.raises(ValueError):
            session.native_config(invalid_id)
        with pytest.raises(ValueError):
            session.set_native_config({}, vehicle_id=invalid_id)
        with pytest.raises(ValueError):
            session.native_observations(invalid_id)
    with pytest.raises(ValueError):
        LocalSession().native_config()
    with pytest.raises(ValueError):
        LocalSession.from_opendrive(xodr, heterogeneity=1.1)
    with pytest.raises(ValueError):
        LocalSession.from_opendrive(xodr, cruise_speed_mps=0.0)
    assert session.snapshot_dict() == before
    session.set_native_config({'perception': {'reaction_delay_s': 0.25}})
    assert session.native_config() == session.native_config(first) == session.native_config(second)
    assert session.native_config()['braking'] == default['braking']
    assert session.native_config()['perception']['reaction_delay_s'] == 0.25


@pytest.mark.parametrize('preset', ['Krauss', 'IdmStandard', 'Gipps', 'CarlaTm'])
def test_reference_models_ignore_native_settings(xodr: Path, preset: str) -> None:
    reference = LocalSession.from_opendrive(xodr, target_vehicle_count=6)
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=6)
    session.set_native_config({'braking': {'mass_kg': 3600}, 'perception': {'range_m': 0.1}})
    for world in (session, reference):
        world.set_traffic_model(preset)
    for _ in range(6):
        assert session.step() == reference.step()
        assert session.traffic_diagnostics() == reference.traffic_diagnostics()
    assert session.snapshot_dict() == reference.snapshot_dict()
    assert session.native_impacts() == []
    assert all(car['step']['native'] is None for car in session.traffic_diagnostics())


def test_native_pressure_and_observations(xodr: Path) -> None:
    session = LocalSession.from_opendrive(
        xodr, target_vehicle_count=2, target_pedestrian_count=0, cruise_speed_mps=12, heterogeneity=0
    )
    session.set_traffic_model('MovaraNative')
    first, second = session.traffic_diagnostics()
    session.set_native_config({'braking': {'mass_kg': 1500, 'brake_response_time_s': 0.16}})
    result = session.step_with_actions([{'vehicle_id': first['vehicle_id'], 'acceleration_mps2': -8.0}])
    assert result['impacts'] == session.snapshot_dict()['impacts'] == []
    after = session.traffic_diagnostics()[0]
    physics = after['step']['native']
    assert physics['physical_limit_mps2'] == pytest.approx(8.0)
    assert physics['brake_fraction'] == pytest.approx(0.125)
    assert physics['peak_decel_mps2'] == pytest.approx(1.0)
    assert after['speed_mps'] == pytest.approx(first['speed_mps'] - 0.01)
    observations = session.native_observations(first['vehicle_id'])
    assert second['vehicle_id'] in [row['id'] for row in observations]
    assert session.tick == 1
    observations.clear()
    assert session.native_observations(first['vehicle_id'])


def test_native_impact_is_a_detached_one_step_record(xodr: Path) -> None:
    session = LocalSession.from_opendrive(
        xodr, target_vehicle_count=1, target_pedestrian_count=0, cruise_speed_mps=12, heterogeneity=0
    )
    car = session.snapshot_array()[0].tolist()
    obstacle = HazardSpec('Debris', car[4] + 2.2 + 0.55 + 1.0, car[5], car[6], 0.0)
    session.apply_scenario(ScenarioConfig('impact', 42, 0.02, FOG, [obstacle], traffic_model='MovaraNative'))
    session.set_native_config({'perception': {'range_m': 0.1}})
    assert session.snapshot_dict()['impacts'] == []
    for _ in range(10):
        result = session.step()
        if result['impacts']:
            break
    (impact,) = result['impacts']
    assert impact['relative_speed_mps'] > 0
    assert session.sim_time - 0.02 <= impact['time_s'] <= session.sim_time
    assert int(car[0]) in (impact['first'], impact['second'])
    snapshot = session.snapshot_dict()
    assert snapshot['impacts'] == session.native_impacts() == result['impacts']
    result['impacts'].clear()
    assert session.snapshot_dict() == snapshot
    assert session.snapshot_array()[0, 3] == 1.0
    assert session.step()['impacts'] == []
    assert session.snapshot_dict()['impacts'] == []
    assert len(snapshot['impacts']) == 1


def test_native_sampling_is_distinct_from_availability(xodr: Path) -> None:
    session = LocalSession.from_opendrive(xodr, target_vehicle_count=2, target_pedestrian_count=0)
    session.set_native_config({'perception': {'sample_period_s': 0.10, 'reaction_delay_s': 0.04}})
    session.set_traffic_model('MovaraNative')
    observer, neighbor = [row['vehicle_id'] for row in session.traffic_diagnostics()]
    assert session.native_observations(observer) == []
    for tick in (1, 2, 3):
        session.step()
        records = session.native_observations(observer)
        target = next(row for row in records if row['id'] == neighbor)
        assert target['visible']
        assert target['first_visible_s'] == pytest.approx(0.0)
        assert target['first_detected_s'] == pytest.approx(0.0)
        assert target['available'] == (tick == 3)
        physics = session.traffic_diagnostics()[0]['step']['native']
        assert physics['observation_time_s'] == (0.0 if tick == 3 else None)


def test_live_tuning_keeps_driver_history_and_brake_episode(xodr: Path) -> None:
    session = LocalSession.from_opendrive(
        xodr, target_vehicle_count=1, target_pedestrian_count=0, cruise_speed_mps=12, heterogeneity=0
    )
    session.set_traffic_model('MovaraNative')
    config = session.native_config()
    config['perception'].update(reaction_delay_s=0.2, fov_rad=1.57)
    config['braking'].update(brake_response_time_s=0.0, mass_kg=1500)
    session.set_native_config(config)
    vehicle_id = session.traffic_diagnostics()[0]['vehicle_id']
    session.step_with_actions([{'vehicle_id': vehicle_id, 'acceleration_mps2': -0.5}])
    assert session.traffic_diagnostics()[0]['step']['native']['brake_episode_id'] == 1
    for _ in range(49):
        session.step()

    x, y, z = session.snapshot_array()[0, 4:7]
    obstacle = session.spawn_hazard('Debris', x + 14.75, y, z, 0.0)
    for tick in range(120):
        if tick == 13:
            config['braking']['tire_mu_dry'] = 1.01
            session.set_native_config(config, vehicle_id=vehicle_id)
        assert session.step()['impacts'] == []
        info = session.traffic_diagnostics()[0]['step']['native']
        if tick >= 10:
            assert info['brake_episode_id'] == 2
            assert info['brake_target_id'] == obstacle
            assert info['first_brake_request_s'] == pytest.approx(1.2)
            assert info['brake_start_s'] == pytest.approx(1.2)
            assert info['physical_limit_mps2'] == pytest.approx(8)
            assert info['observation_time_s'] == pytest.approx(1 + (tick - 10) * 0.02)
            assert session.native_observations(vehicle_id)[0]['first_detected_s'] == pytest.approx(1)
    assert info['holding_stop']
    session.clear_hazards()
    for _ in range(25):
        session.step()
    assert session.traffic_diagnostics()[0]['speed_mps'] > 0
