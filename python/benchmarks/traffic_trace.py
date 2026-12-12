"""Export a deterministic, per-vehicle CSV trace from an OpenDRIVE map or Movara package."""

import argparse
import csv
import hashlib
import sys
from pathlib import Path

from movara import LocalSession


def trace(args: argparse.Namespace) -> None:
    load = LocalSession.from_scene if args.map.suffix == '.movara' else LocalSession.from_opendrive
    session = load(args.map, seed=args.seed, dt=args.dt, target_vehicle_count=args.vehicles)
    session.set_traffic_model(args.model)
    lanes = session.traffic_lanes()
    comparison = None
    if args.compare_scene:
        comparison = LocalSession.from_scene(
            args.compare_scene, seed=args.seed, dt=args.dt, target_vehicle_count=args.vehicles
        )
        comparison.set_traffic_model(args.model)
        if comparison.traffic_lanes() != lanes:
            raise ValueError('Lane keys, limits or connectivity differ between the inputs')
    with args.map.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    writer = None
    for _ in range(args.steps):
        session.step()
        vehicles = session.traffic_diagnostics()
        if comparison is not None:
            comparison.step()
            other = comparison.traffic_diagnostics()
            if other != vehicles:
                actual = {v['vehicle_id']: v for v in vehicles}
                expected = {v['vehicle_id']: v for v in other}
                for key in sorted(actual.keys() | expected.keys()):
                    if actual.get(key) != expected.get(key):
                        raise RuntimeError(
                            f'Tick {session.tick}, vehicle {key} differs. '
                            f'Source {actual.get(key)!r}, package {expected.get(key)!r}'
                        )
                raise RuntimeError(f'Tick {session.tick} vehicle order differs')
            if session.snapshot_array().tobytes() != comparison.snapshot_array().tobytes():
                raise RuntimeError(f'Tick {session.tick} road user states differ between source and package')
        for car in vehicles:
            step = car['step']
            control = car['tm_control'] or {}
            junction = car['tm_junction'] or {}
            row = {
                'map_sha256': digest,
                'model': session.traffic_model,
                'seed': args.seed,
                'dt_s': args.dt,
                'target_vehicles': args.vehicles,
                'tick': session.tick,
                'time_s': session.sim_time,
                'vehicle_id': car['vehicle_id'],
                'lane_index': car['lane_index'],
                **lanes[car['lane_index']]['key'],
                'station_m': car['station_m'],
                'speed_mps': car['speed_mps'],
                'accel_mps2': (car['speed_mps'] - step['start_speed']) / args.dt if step else None,
                'leader_id': step['leader_id'] if step else None,
                'leader_gap_m': step['leader_gap_m'] if step else None,
                'stop_reason': step['stop_reason'] if step else None,
                'stop_distance_m': step['stop_distance_m'] if step else None,
                'following_mps': step['following_speed'] if step else None,
                'nominal_mps': step['nominal_speed'] if step else None,
                'requested_mps': step['requested_speed'] if step else None,
                'emergency_braking': step['emergency_braking'] if step else None,
                'requested_travel_m': step['requested_travel_m'] if step else None,
                'travel_limited_m': step['travel_limited_m'] if step else None,
                'path_limited_m': step['path_limited_m'] if step else None,
                'swept_clipped_m': step['swept_clipped_m'] if step else None,
                'tm_throttle': control.get('throttle'),
                'tm_brake': control.get('brake'),
                'tm_junction': junction.get('id'),
                'tm_released': junction.get('released'),
            }
            if writer is None:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator='\n')
                writer.writeheader()
            writer.writerow(row)
    if writer is None:
        raise RuntimeError('No motor vehicles in the requested trace')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('map', type=Path)
    parser.add_argument('--compare-scene', type=Path, help='Check all rows against this compiled package')
    parser.add_argument('--model', default='IdmStandard')
    parser.add_argument('--seed', type=int, default=42)
    parser.add_argument('--dt', type=float, default=0.02)
    parser.add_argument('--vehicles', type=int, default=24)
    parser.add_argument('--steps', type=int, default=500)
    options = parser.parse_args()
    if options.steps < 1 or options.vehicles < 1:
        parser.error('--steps and --vehicles must be positive')
    trace(options)
