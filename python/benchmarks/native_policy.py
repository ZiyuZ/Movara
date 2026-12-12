"""Measure local mixed control with a vectorized speed policy, without a model runtime."""

import argparse
import json
from pathlib import Path
from time import perf_counter_ns

import numpy as np

from movara import LocalSession
from movara.session import ENTITY_STATE_COLUMNS


def policy(batch: np.ndarray) -> np.ndarray:
    """Replace this function with one batched model call. Return accelerations in m/s²."""
    return np.clip((8.0 - batch[:, ENTITY_STATE_COLUMNS.index('speed')]) * 0.6, -3.0, 1.5)


def benchmark(path: Path, vehicles: int, agents: int, steps: int, warmup: int) -> dict:
    load = LocalSession.from_scene if path.suffix == '.movara' else LocalSession.from_opendrive
    session = load(path, target_vehicle_count=vehicles, seed=2026, dt=0.02)
    session.set_traffic_model('MovaraNative')
    timings = []
    controlled = 0
    for tick in range(warmup + steps):
        start = perf_counter_ns()
        if agents:
            states = session.snapshot_array()
            # In OpenDRIVE, automatic background motor vehicles have kind 1 and mode 0.
            batch = states[(states[:, 1] == 1) & (states[:, 2] == 0) & (states[:, 3] == 0)][:agents]
            observed = perf_counter_ns()
            accelerations = policy(batch)
            inferred = perf_counter_ns()
            actions = [
                {'vehicle_id': int(row[0]), 'acceleration_mps2': float(accel)}
                for row, accel in zip(batch, accelerations, strict=True)
            ]
            session.step_with_actions(actions)
        else:
            observed = inferred = start
            session.step()
        done = perf_counter_ns()
        if tick >= warmup:
            timings.append((observed - start, inferred - observed, done - inferred, done - start))
            if agents:
                controlled += len(actions)
    us = np.array(timings) / 1000.0
    columns = ['observe', 'policy', 'submit_and_step', 'total']
    return {
        'requested_agents': agents,
        'mean_agents': controlled / steps,
        'steps': steps,
        'median_us': dict(zip(columns, np.median(us, axis=0).round(2), strict=True)),
        'p95_us': dict(zip(columns, np.percentile(us, 95, axis=0).round(2), strict=True)),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('map', type=Path)
    parser.add_argument('--vehicles', type=int, default=24)
    parser.add_argument('--agents', type=int, nargs='+', default=[0, 1, 8, 24])
    parser.add_argument('--steps', type=int, default=500)
    parser.add_argument('--warmup', type=int, default=100)
    args = parser.parse_args()
    if args.steps < 1 or args.warmup < 0 or not all(0 <= n <= args.vehicles for n in args.agents):
        parser.error('require positive steps, non-negative warmup and 0 <= agents <= vehicles')
    for agents in args.agents:
        print(json.dumps(benchmark(args.map, args.vehicles, agents, args.steps, args.warmup)))


if __name__ == '__main__':
    main()
