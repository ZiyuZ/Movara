"""Reproduce the 12 m/s straight-road braking examples with the local SDK."""

import json
import math
from hashlib import sha256
from importlib.metadata import version
from pathlib import Path
from tempfile import TemporaryDirectory

from movara import EnvironmentSpec, HazardSpec, LocalSession, ScenarioConfig

ROAD = """<OpenDRIVE><header revMajor="1" revMinor="8"/>
<road id="1" length="200" junction="-1">
<planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
<lanes><laneSection s="0"><right><lane id="-1" type="driving">
<width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="12" unit="m/s"/>
</lane></right></laneSection></lanes></road></OpenDRIVE>"""
CLEAR = EnvironmentSpec(56, 35, 'Clear', 0, 2000, 0.15, 0, 0)


def run(path: Path, dt: float, delay: float, limit: float, driver: str) -> dict:
    session = LocalSession.from_opendrive(
        path,
        dt=dt,
        seed=42,
        target_vehicle_count=1,
        target_pedestrian_count=0,
        cruise_speed_mps=12.0,
        heterogeneity=0.0,
    )
    vehicle = session.traffic_diagnostics()[0]['vehicle_id']
    initial = session.snapshot_array()[0].tolist()
    # Centers are separated by both half lengths plus the desired bumper gap.
    obstacle = HazardSpec('Debris', initial[4] + 2.2 + 12.0 + 0.55, initial[5], initial[6], 0.0)
    session.apply_scenario(ScenarioConfig('braking', 42, dt, CLEAR, [obstacle], traffic_model='MovaraNative'))
    session.set_native_config(
        {
            'braking': {'mass_kg': 1500.0, 'max_brake_force_n': 1500 * limit, 'brake_response_time_s': 0.0},
            'perception': {
                'reaction_delay_s': 0.0 if driver == 'range' else delay,
                'range_m': 6 if driver == 'range' else 120,
            },
        }
    )
    if not math.isclose(session.traffic_diagnostics()[0]['speed_mps'], 12):
        raise RuntimeError('Expected 12 m/s at departure')
    peak = 0.0
    for step in range(round(4 / dt)):
        if driver == 'external':
            # The external driver knows the scripted brake time.
            accel = -9.0 if step * dt >= delay else 0.0
            result = session.step_with_actions([{'vehicle_id': vehicle, 'acceleration_mps2': accel}])
        else:
            result = session.step()
        state = session.traffic_diagnostics()[0]
        physics = state['step']['native']
        peak = max(peak, physics['peak_decel_mps2'])
        if result['impacts'] or state['speed_mps'] == 0.0:
            break
    else:
        raise RuntimeError('No contact or stop within the observation period')
    impact = result['impacts'][0] if result['impacts'] else None
    free = 12 - 12 * delay
    expected_speed = math.sqrt(max(0.0, 12**2 - 2 * limit * free))
    expected_travel = 12 * delay + min(free, 12**2 / (2 * limit))
    expected_time = delay + (12.0 - expected_speed) / limit
    if bool(impact) != (expected_speed > 0):
        raise RuntimeError(f'Unexpected contact outcome for dt={dt}, delay={delay}, limit={limit}')
    measured_time = impact['time_s'] if impact else physics['stop_time_s']
    measured_speed = impact['relative_speed_mps'] if impact else 0.0
    travel = session.snapshot_array()[0, 4] - initial[4]
    # A first zero-speed sample alone does not guarantee a stable stop.
    hold_s = 0.0
    if impact is None:
        stopped_x = session.snapshot_array()[0, 4]
        for _ in range(round(10 / dt)):
            if driver == 'external':
                session.step_with_actions([{'vehicle_id': vehicle, 'acceleration_mps2': -9.0}])
            else:
                session.step()
            current = session.traffic_diagnostics()[0]
            stopped = current['step']['native']
            if (
                current['speed_mps'] != 0
                or session.snapshot_array()[0, 4] != stopped_x
                or not stopped['holding_stop']
                or stopped['brake_episode_id'] != physics['brake_episode_id']
                or stopped['brake_start_s'] != physics['brake_start_s']
                or stopped['first_brake_request_s'] != physics['first_brake_request_s']
                or stopped['stop_time_s'] != measured_time
            ):
                raise RuntimeError('The vehicle did not hold its stopping position')
        hold_s = round(10 / dt) * dt
    return {
        'dt': dt,
        'brake_episode_id': physics['brake_episode_id'],
        'brake_target_id': physics['brake_target_id'],
        'verified_hold_s': hold_s,
        'driver': driver,
        'seed': 42,
        'sdk_version': version('movara'),
        'road_sha256': sha256(path.read_bytes()).hexdigest(),
        'initial_vehicle': initial,
        'initial_gap_m': 12.0,
        'expected_brake_s': delay,
        'expected_travel_m': expected_travel,
        'expected_contact_speed_mps': expected_speed,
        'event_time_s': measured_time,
        'event_time_error_s': measured_time - expected_time,
        'config': session.native_config(vehicle),
        'observations': session.native_observations(vehicle),
        'first_brake_request_s': physics['first_brake_request_s'],
        'brake_start_s': physics['brake_start_s'],
        'peak_decel_mps2': peak,
        'impact': impact,
        'travel_m': float(travel),
        'travel_error_m': float(travel - expected_travel),
        'contact_speed_error_mps': measured_speed - expected_speed,
    }


def main() -> None:
    cache = Path(__file__).resolve().parents[2] / '.cache'
    cache.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=cache) as tmp:
        path = Path(tmp) / 'braking.xodr'
        path.write_text(ROAD, encoding='utf-8')
        for dt in (0.1, 0.02, 0.01):
            cases = [
                (d, t, b) for d in ('external', 'native') for t, b in [(0.0, 8.0), (0.5, 8.0), (0.0, 5.0)]
            ]
            for driver, delay, limit in [*cases, ('range', 0.5, 8.0)]:
                row = run(path, dt, delay, limit, driver)
                print(json.dumps(row, allow_nan=False))
                if (
                    abs(row['brake_start_s'] - delay) > 1e-8
                    or abs(row['first_brake_request_s'] - delay) > 1e-8
                    or abs(row['event_time_error_s']) > 1e-5
                    or abs(row['contact_speed_error_mps']) > 1e-4
                    or abs(row['travel_error_m']) > 1e-4
                ):
                    raise RuntimeError('Braking result outside straight-road reference tolerance')


if __name__ == '__main__':
    main()
