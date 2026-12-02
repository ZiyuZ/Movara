"""Slice 2 acceptance tests for `movara-py` (PyO3) and `movara-server` (`127.0.0.1`)."""

from __future__ import annotations

import os
import subprocess
import time
import tracemalloc
from pathlib import Path

import numpy as np
import pytest

from movara import ENTITY_STATE_COLUMNS, LocalSession, RemoteSession


def test_local_determinism_1000_steps() -> None:
    sim_a = LocalSession(dt=0.02, seed=2026)
    sim_b = LocalSession(dt=0.02, seed=2026)

    snap0 = sim_a.snapshot_dict()
    ped_id = next(e['id'] for e in snap0['entities'] if e['kind'] == 'Pedestrian')

    for i in range(1000):
        if i == 100:
            sim_a.trigger_pedestrian_jaywalk(ped_id, 0.0, 0.0, 2.2)
            sim_b.trigger_pedestrian_jaywalk(ped_id, 0.0, 0.0, 2.2)
        res_a = sim_a.step()
        res_b = sim_b.step()
        assert res_a == res_b

    arr_a = sim_a.snapshot_array()
    arr_b = sim_b.snapshot_array()
    assert arr_a.flags['C_CONTIGUOUS']
    assert arr_a.dtype == np.float64
    assert arr_a.shape[1] == len(ENTITY_STATE_COLUMNS)
    assert np.array_equal(arr_a, arr_b)
    assert sim_a.tick == 1000


def test_local_numpy_throughput_and_memory_stability() -> None:
    sim = LocalSession(dt=0.02, seed=42)

    # Throughput over 1000 steps with per-step C-contiguous NumPy export
    t0 = time.perf_counter()
    for _ in range(1000):
        sim.step()
        arr = sim.snapshot_array()
        assert arr.flags['C_CONTIGUOUS']
    elapsed = time.perf_counter() - t0
    steps_per_sec = 1000.0 / elapsed
    assert steps_per_sec >= 1000.0, f'throughput too low: {steps_per_sec:.1f} steps/s'

    # Memory stability over 10,000 continuous steps
    tracemalloc.start()
    try:
        # Warmup
        for _ in range(500):
            sim.step()
            _ = sim.snapshot_array()
        mem_before, _ = tracemalloc.get_traced_memory()

        for _ in range(10_000):
            sim.step()
            _ = sim.snapshot_array()
        mem_after, _ = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()

    growth_bytes = mem_after - mem_before
    assert growth_bytes < 5 * 1024 * 1024, f'unexpected memory growth: {growth_bytes} bytes'


def test_local_hard_abort_exceptions() -> None:
    with pytest.raises(ValueError):
        LocalSession(dt=0.0, seed=1)

    sim = LocalSession(dt=0.02, seed=1)
    with pytest.raises(ValueError):
        sim.step_with_dt(-0.01)
    with pytest.raises(ValueError):
        sim.step_with_dt(float('nan'))
    with pytest.raises(RuntimeError):
        sim.clear_contact(999_999)
    with pytest.raises(ValueError):
        sim.set_ego_control_mode(sim.ego_entity_id or 1, 'InvalidMode')


def test_remote_server_shared_world_and_hard_abort() -> None:
    repo_root = Path(__file__).resolve().parents[2]
    server_exe = repo_root / '.cache' / 'target' / 'debug' / 'movara-server.exe'
    assert server_exe.exists(), f'missing built server binary: {server_exe}'

    proc = subprocess.Popen(
        [str(server_exe), '--bind', '127.0.0.1:0', '--lockstep'],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=os.environ.copy(),
    )
    try:
        assert proc.stdout is not None
        line = proc.stdout.readline().strip()
        assert line.startswith('MOVARA_SERVER_LISTENING '), f'unexpected server output: {line}'
        addr = line.split(' ', 1)[1]
        host, port_s = addr.rsplit(':', 1)
        port = int(port_s)

        with (
            RemoteSession(host, port, client_name='godot-sim', role='Controller') as client_a,
            RemoteSession(host, port, client_name='python-sim', role='Controller') as client_b,
        ):
            snap0 = client_a.snapshot_dict()
            ped_id = next(e['id'] for e in snap0['entities'] if e['kind'] == 'Pedestrian')

            client_b.trigger_pedestrian_jaywalk(ped_id, 0.0, 0.0, 2.2)
            client_b.step()

            snap1 = client_a.snapshot_dict()
            assert snap1['tick'] == 1
            ped = next(e for e in snap1['entities'] if e['id'] == ped_id)
            assert 'Jaywalking' in ped['pedestrian_behavior']

            arr = client_a.snapshot_array()
            assert arr.flags['C_CONTIGUOUS']
            assert arr.shape == (len(snap1['entities']), len(ENTITY_STATE_COLUMNS))

            # Error injection halts server
            with pytest.raises(RuntimeError):
                client_b.step(dt=0.0)
            with pytest.raises(RuntimeError):
                client_a.step()

            # Reset recovers
            reset_snap = client_a.reset()
            assert reset_snap['tick'] == 0
    finally:
        proc.terminate()
        proc.wait(timeout=5)
