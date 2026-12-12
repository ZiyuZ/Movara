"""High-level Movara Python sessions (in-process PyO3 and localhost TCP)."""

from __future__ import annotations

import json
import socket
import struct
from collections.abc import Callable, Sequence
from copy import deepcopy
from dataclasses import asdict
from pathlib import Path
from typing import Any

import numpy as np

from movara import _native
from movara.events import EventSpec, _event_dicts
from movara.scenario import (
    EnvironmentSpec,
    HazardSpec,
    ScenarioConfig,
    SignalControllerConfig,
    _require_finite,
    _require_range,
)

ENTITY_STATE_COLUMNS: tuple[str, ...] = (
    'id',
    'kind',
    'control_mode',
    'motion_status',
    'x',
    'y',
    'z',
    'yaw',
    'vx',
    'vy',
    'vz',
    'wz',
    'ax',
    'ay',
    'speed',
)

_KIND_TO_FLOAT: dict[str, float] = {
    'EgoVehicle': 0.0,
    'BackgroundVehicle': 1.0,
    'Pedestrian': 2.0,
    'Cyclist': 3.0,
}

_MODE_TO_FLOAT: dict[str, float] = {
    'CoreRuleCruise': 0.0,
    'ExternalPhysics': 1.0,
    'ExternalControl': 2.0,
}

_MAX_FRAME_BYTES = 16 * 1024 * 1024

# The wire protocol takes a complete EnvironmentState, so expand presets as in movara-core.
_SUN_PRESETS = {
    'Noon': (56.0, 35.0),
    'Morning': (22.0, -68.0),
    'Golden': (13.0, 118.0),
    'Dusk': (6.0, 138.0),
    'Night': (-12.0, 160.0),
}

# Intensity, visibility, cloud cover, wetness, snow cover, sand cover, friction scale.
_WEATHER_PRESETS = {
    'Clear': (0.0, 2_000.0, 0.15, 0.0, 0.0, 0.0, 1.0),
    'Fog': (0.0, 65.0, 0.65, 0.0, 0.0, 0.0, 1.0),
    'Rain': (0.7, 350.0, 0.85, 1.0, 0.0, 0.0, 0.68),
    'Snow': (0.7, 160.0, 0.90, 0.0, 1.0, 0.0, 0.42),
    'Sandstorm': (0.85, 85.0, 0.85, 0.0, 0.0, 0.75, 0.60),
}


def _snapshot_dict_to_array(snapshot: dict[str, Any]) -> np.ndarray:
    entities = snapshot['entities']
    arr = np.empty((len(entities), len(ENTITY_STATE_COLUMNS)), dtype=np.float64)
    for i, e in enumerate(entities):
        status = 0.0 if e['motion_status'] == 'Active' else 1.0
        pose = e['pose']
        pos = pose['position']
        vel = e['linear_velocity']
        ang = e['angular_velocity']
        acc = e['acceleration']
        arr[i, 0] = float(e['id'])
        arr[i, 1] = _KIND_TO_FLOAT[e['kind']]
        arr[i, 2] = _MODE_TO_FLOAT[e['control_mode']]
        arr[i, 3] = status
        arr[i, 4] = pos['x']
        arr[i, 5] = pos['y']
        arr[i, 6] = pos['z']
        arr[i, 7] = pose['yaw']
        arr[i, 8] = vel['x']
        arr[i, 9] = vel['y']
        arr[i, 10] = vel['z']
        arr[i, 11] = ang['z']
        arr[i, 12] = acc['x']
        arr[i, 13] = acc['y']
        arr[i, 14] = e['speed']
    return arr


def _validate_junction_id(junction_id: int) -> None:
    if type(junction_id) is not int or not 0 <= junction_id < 2**64:
        raise ValueError('junction_id must be an unsigned 64-bit integer')


def _junction_timing(
    ns_green_s: float,
    ew_green_s: float,
    yellow_s: float,
    all_red_s: float,
    offset_s: float,
    override_mode: str,
) -> dict[str, float]:
    if override_mode not in ('Auto', 'HoldNorthSouthGreen', 'HoldEastWestGreen', 'HoldAllRed'):
        raise ValueError(f'Invalid override_mode: {override_mode!r}')
    _require_range('ns_green_s', ns_green_s, 4.0, 90.0)
    _require_range('ew_green_s', ew_green_s, 4.0, 90.0)
    _require_range('yellow_s', yellow_s, 1.0, 8.0)
    _require_range('all_red_s', all_red_s, 0.0, 5.0)
    _require_finite('offset_s', offset_s)
    return {
        'ns_green_s': ns_green_s,
        'ew_green_s': ew_green_s,
        'yellow_s': yellow_s,
        'all_red_s': all_red_s,
        'offset_s': offset_s,
    }


class LocalSession:
    """In-process deterministic lockstep session backed directly by `movara-core` via PyO3."""

    def __init__(
        self,
        dt: float = 0.02,
        seed: int = 42,
        *,
        empty: bool = False,
        xodr_path: str | Path | None = None,
        target_vehicle_count: int = 24,
        target_pedestrian_count: int | None = None,
        pedestrian_model: str = 'MovaraNative',
        cruise_speed_mps: float | None = None,
        heterogeneity: float | None = None,
    ) -> None:
        self._opendrive = xodr_path is not None
        if not self._opendrive and (cruise_speed_mps is not None or heterogeneity is not None):
            raise ValueError('Traffic speed and heterogeneity require an OpenDRIVE map')
        if not self._opendrive and (
            target_pedestrian_count is not None or pedestrian_model != 'MovaraNative'
        ):
            raise ValueError('Pedestrian models require an OpenDRIVE map')
        if xodr_path is not None:
            if target_pedestrian_count is not None and (
                type(target_pedestrian_count) is not int or target_pedestrian_count < 0
            ):
                raise ValueError('target_pedestrian_count must be a non-negative integer')
            if empty:
                raise ValueError('Use target_vehicle_count to configure OpenDRIVE traffic')
            _require_finite('dt', dt)
            if dt <= 0:
                raise ValueError('dt must be positive')
            self._sim = _native.NativeOpenWorldTraffic(
                str(xodr_path),
                target_vehicle_count,
                seed,
                target_pedestrian_count,
                pedestrian_model,
                cruise_speed_mps,
                heterogeneity,
            )
            self._open_tick = 0
            self._open_time = 0.0
            self._open_events: list[dict[str, Any]] = []
        elif empty:
            self._sim = _native.NativeSimulation.new_empty(dt, seed)
        else:
            self._sim = _native.NativeSimulation(dt, seed)
        self._dt = dt
        self._seed = seed

    @classmethod
    def from_scene(
        cls,
        path: str | Path,
        *,
        dt: float = 0.02,
        seed: int = 42,
        target_vehicle_count: int = 24,
        target_pedestrian_count: int | None = None,
        pedestrian_model: str = 'MovaraNative',
        cruise_speed_mps: float | None = None,
        heterogeneity: float | None = None,
        events: Sequence[EventSpec | dict[str, Any]] = (),
    ) -> LocalSession:
        """Open scene.movara without loading visual assets or needing Godot."""
        if Path(path).suffix != '.movara':
            raise ValueError('Expected a .movara scene manifest')
        return cls.from_opendrive(
            path,
            dt=dt,
            seed=seed,
            target_vehicle_count=target_vehicle_count,
            events=events,
            target_pedestrian_count=target_pedestrian_count,
            pedestrian_model=pedestrian_model,
            cruise_speed_mps=cruise_speed_mps,
            heterogeneity=heterogeneity,
        )

    @classmethod
    def from_opendrive(
        cls,
        path: str | Path,
        *,
        dt: float = 0.02,
        seed: int = 42,
        target_vehicle_count: int = 24,
        target_pedestrian_count: int | None = None,
        pedestrian_model: str = 'MovaraNative',
        cruise_speed_mps: float | None = None,
        heterogeneity: float | None = None,
        events: Sequence[EventSpec | dict[str, Any]] = (),
    ) -> LocalSession:
        """Open an OpenDRIVE map and optionally register its initial events."""
        session = cls(
            dt,
            seed,
            xodr_path=path,
            target_vehicle_count=target_vehicle_count,
            target_pedestrian_count=target_pedestrian_count,
            pedestrian_model=pedestrian_model,
            cruise_speed_mps=cruise_speed_mps,
            heterogeneity=heterogeneity,
        )
        if events:
            session.register_events(events)
        return session

    @property
    def tick(self) -> int:
        if self._opendrive:
            return self._open_tick
        return int(self._sim.tick())

    @property
    def sim_time(self) -> float:
        if self._opendrive:
            return self._open_time
        return float(self._sim.sim_time())

    @property
    def state_version(self) -> int:
        return int(self._sim.state_version())

    @property
    def ego_entity_id(self) -> int | None:
        return self._sim.ego_entity_id()

    def step(self) -> dict[str, Any]:
        if self._opendrive:
            return self.step_with_dt(self._dt)
        return json.loads(self._sim.step())

    def step_with_dt(self, dt: float) -> dict[str, Any]:
        if self._opendrive:
            return self._step_open(dt, None)
        return json.loads(self._sim.step_with_dt(dt))

    def _step_open(self, dt: float, actions_json: str | None) -> dict[str, Any]:
        result = json.loads(self._sim.step(dt, actions_json))
        self._open_tick += 1
        self._open_time += dt
        self._open_events = deepcopy(result['events'])
        return result

    def step_with_actions(self, actions: Sequence[dict[str, Any]]) -> dict[str, Any]:
        """Submit one batch of MovaraNative policy proposals for the next fixed tick."""
        if not self._opendrive:
            raise ValueError('Vehicle actions require an OpenDRIVE map')
        return self._step_open(self._dt, json.dumps(list(actions), allow_nan=False))

    def step_n(self, steps: int) -> int:
        return int(self._sim.step_n(steps))

    def submit_command(self, command: dict[str, Any]) -> dict[str, Any]:
        return json.loads(self._sim.submit_command_json(json.dumps(command)))

    def trigger_pedestrian_jaywalk(
        self, entity_id: int, target_x: float, target_y: float, speed: float
    ) -> dict[str, Any]:
        return json.loads(self._sim.trigger_pedestrian_jaywalk(entity_id, target_x, target_y, speed))

    def set_ego_control_mode(self, entity_id: int, mode: str) -> dict[str, Any]:
        return json.loads(self._sim.set_ego_control_mode(entity_id, mode))

    def clear_contact(self, entity_id: int) -> dict[str, Any]:
        return json.loads(self._sim.clear_contact(entity_id))

    def _scenario_method(self, name: str) -> Callable[..., Any]:
        method = getattr(self._sim, name, None)
        if method is None:
            raise RuntimeError('Native extension requires rebuild via maturin develop')
        return method

    def register_events(self, events: Sequence[EventSpec | dict[str, Any]]) -> int:
        """Register events and return the accepted count."""
        return self._scenario_method('register_scenario_events_json')(
            json.dumps(_event_dicts(events), allow_nan=False)
        )

    def trigger_event(self, event_id: str) -> bool:
        """Request a trigger on the next step and return True on acceptance."""
        self._scenario_method('trigger_scenario_event_now')(event_id)
        return True

    def cancel_event(self, event_id: str) -> bool:
        """Cancel a registered event and return True on acceptance."""
        self._scenario_method('cancel_scenario_event')(event_id)
        return True

    def set_environment_preset(self, weather: str, sun: str) -> None:
        """Set the local world's weather and sun presets."""
        self._scenario_method('set_environment_preset')(weather, sun)

    def set_environment_params(
        self,
        sun_elevation_deg: float,
        sun_azimuth_deg: float,
        weather: str,
        precip_intensity: float,
        fog_visibility_m: float,
        cloud_cover: float,
        road_wetness: float,
        snow_cover: float,
    ) -> None:
        """Set the local world's continuous environment parameters."""
        self._scenario_method('set_environment_params')(
            sun_elevation_deg,
            sun_azimuth_deg,
            weather,
            precip_intensity,
            fog_visibility_m,
            cloud_cover,
            road_wetness,
            snow_cover,
        )

    def spawn_hazard(self, kind: str, x: float, y: float, z: float, yaw: float) -> int:
        """Spawn a road hazard at the given world pose and return its ID."""
        return self._scenario_method('spawn_hazard')(kind, x, y, z, yaw)

    def clear_hazards(self) -> None:
        """Remove all road hazards from the local world."""
        self._scenario_method('clear_hazards')()

    def set_signal_controller(self, config: SignalControllerConfig) -> None:
        """Replace the local world's signal controller configuration."""
        self._scenario_method('set_signal_controller')(json.dumps(asdict(config)))

    def set_junction_signal(
        self,
        junction_id: int,
        *,
        ns_green_s: float = 14.0,
        ew_green_s: float = 14.0,
        yellow_s: float = 3.0,
        all_red_s: float = 1.0,
        offset_s: float = 0.0,
        override_mode: str = 'Auto',
    ) -> None:
        """Replace one junction's timing and override mode."""
        _validate_junction_id(junction_id)
        timing = _junction_timing(ns_green_s, ew_green_s, yellow_s, all_red_s, offset_s, override_mode)
        self._scenario_method('set_junction_signal')(junction_id, json.dumps(timing), override_mode)

    def advance_junction_signal_phase(self, junction_id: int) -> None:
        """Request a manual phase advance through the mandatory clearance phases."""
        _validate_junction_id(junction_id)
        self._scenario_method('advance_junction_signal_phase')(junction_id)

    @property
    def traffic_model(self) -> str:
        """Return the effective preset in an OpenDRIVE session."""
        if not self._opendrive:
            raise ValueError('Traffic models require an OpenDRIVE map')
        return self._sim.traffic_model

    def set_traffic_model(self, preset: str) -> None:
        """Switch the OpenDRIVE following model and restore its default parameters."""
        if not self._opendrive:
            raise ValueError('Traffic models require an OpenDRIVE map')
        self._sim.set_traffic_model(preset)

    @property
    def pedestrian_model(self) -> str:
        """Return the current walking law for the local OpenDRIVE network."""
        if not self._opendrive:
            raise ValueError('Pedestrian models require an OpenDRIVE map')
        return self._sim.pedestrian_model

    def set_pedestrian_model(self, model: str) -> None:
        """Change the walking law without respawning road users."""
        if not self._opendrive:
            raise ValueError('Pedestrian models require an OpenDRIVE map')
        self._sim.set_pedestrian_model(model)

    def pedestrian_occluder(self, vehicle_id: int, pedestrian_id: int) -> int | None:
        """Return the first motor vehicle blocking a driver's sightline to a walker."""
        if not self._opendrive:
            raise ValueError('Pedestrian visibility requires an OpenDRIVE map')
        return self._sim.pedestrian_occluder(vehicle_id, pedestrian_id)

    def try_enter_vehicle(self, lane_index: int) -> int | None:
        """Return the admitted vehicle ID, or None if the entry is temporarily blocked."""
        if not self._opendrive:
            raise ValueError('Scheduled entry requires an OpenDRIVE map')
        if type(lane_index) is not int or lane_index < 0:
            raise ValueError('lane_index must be a non-negative integer')
        return self._sim.try_enter_vehicle(lane_index)

    def traffic_lanes(self) -> list[dict[str, Any]]:
        """Read indexed lane keys, limits and reachable motor successors for this map."""
        if not self._opendrive:
            raise ValueError('Traffic lanes require an OpenDRIVE map')
        return json.loads(self._sim.traffic_lanes_json())

    def traffic_diagnostics(self) -> list[dict[str, Any]]:
        """Read each motor vehicle's last automatic decision and resulting motion."""
        if not self._opendrive:
            raise ValueError('Traffic diagnostics require an OpenDRIVE map')
        return json.loads(self._sim.traffic_diagnostics_json())

    def _require_native_vehicle(self, vehicle_id: int | None) -> None:
        if not self._opendrive:
            raise ValueError('MovaraNative settings and diagnostics require an OpenDRIVE map')
        if vehicle_id is not None and (type(vehicle_id) is not int or not 0 <= vehicle_id < 2**64):
            raise ValueError('vehicle_id must be an unsigned 64-bit integer')

    def set_native_config(self, config: dict[str, Any], *, vehicle_id: int | None = None) -> None:
        """Replace MovaraNative settings for one car or the fleet and its spawn defaults."""
        self._require_native_vehicle(vehicle_id)
        if not isinstance(config, dict) or any(not isinstance(group, dict) for group in config.values()):
            raise ValueError('Expected a dictionary of MovaraNative configuration sections')
        self._sim.set_native_config(json.dumps(config, allow_nan=False), vehicle_id)

    def native_config(self, vehicle_id: int | None = None) -> dict[str, Any]:
        """Read the fully resolved settings of one vehicle or the fleet defaults."""
        self._require_native_vehicle(vehicle_id)
        return json.loads(self._sim.native_config_json(vehicle_id))

    def native_observations(self, vehicle_id: int) -> list[dict[str, Any]]:
        """Read target visibility, detection and availability for research, including hidden targets."""
        self._require_native_vehicle(vehicle_id)
        return json.loads(self._sim.native_observations_json(vehicle_id))

    def native_impacts(self) -> list[dict[str, Any]]:
        """Read this step's first contacts, including velocities just before impact."""
        self._require_native_vehicle(None)
        return json.loads(self._sim.native_impacts_json())

    def configure_tm_vehicle(
        self,
        vehicle_id: int,
        *,
        percentage_speed_difference: float | None = None,
        desired_speed_kmh: float | None = None,
        distance_to_leading_vehicle: float | None = None,
        ignore_lights_percentage: float | None = None,
        auto_lane_change: bool | None = None,
    ) -> None:
        """Replace one CarlaTm vehicle's overrides. A positive percentage reduces speed."""
        if not self._opendrive:
            raise ValueError('Traffic Manager requires an OpenDRIVE map')
        if percentage_speed_difference is not None and desired_speed_kmh is not None:
            raise ValueError('Choose either percentage_speed_difference or desired_speed_kmh')
        speed = None
        if desired_speed_kmh is not None:
            speed = {'KilometersPerHour': desired_speed_kmh}
        elif percentage_speed_difference is not None:
            speed = {'Percentage': percentage_speed_difference}
        settings = {
            'speed': speed,
            'distance_to_leading_vehicle': distance_to_leading_vehicle,
            'ignore_lights_percentage': ignore_lights_percentage,
            'auto_lane_change': auto_lane_change,
        }
        self._sim.set_tm_settings(vehicle_id, json.dumps(settings, allow_nan=False))

    def set_tm_route(self, vehicle_id: int, lane_indices: Sequence[int]) -> None:
        """Set the connected future lane indices, excluding the current lane. Pass [] to reset."""
        if not self._opendrive:
            raise ValueError('Traffic Manager requires an OpenDRIVE map')
        self._sim.set_tm_route(vehicle_id, list(lane_indices))

    def tm_state(self, vehicle_id: int) -> dict[str, Any]:
        """Read the lane, route, last control and unsignalized junction reservation."""
        if not self._opendrive:
            raise ValueError('Traffic Manager requires an OpenDRIVE map')
        return json.loads(self._sim.tm_state_json(vehicle_id))

    def apply_scenario(self, config: ScenarioConfig) -> None:
        """Apply world state and the OpenDRIVE traffic preset to a matching session."""
        if config.dt != self._dt or config.seed != self._seed:
            raise ValueError('Scenario dt and seed must match the local session')
        config._validate_hazards()
        if self._opendrive or config.traffic_model != 'IdmStandard':
            self.set_traffic_model(config.traffic_model)
        set_environment = self._scenario_method('set_environment_params')
        clear_hazards = self._scenario_method('clear_hazards')
        spawn_hazard = self._scenario_method('spawn_hazard')
        if config.events:
            self.register_events(config.events)
        if config.signal_controller is not None:
            self.set_signal_controller(config.signal_controller)
        set_environment(**asdict(config.environment))
        clear_hazards()
        for hazard in config.hazards:
            spawn_hazard(**asdict(hazard))

    def map_dict(self) -> dict[str, Any]:
        return json.loads(self._sim.map_json())

    def snapshot_dict(self) -> dict[str, Any]:
        if self._opendrive:
            return {
                **json.loads(self._sim.signal_snapshot_json()),
                'entities': json.loads(self._sim.entities_json()),
                'events': deepcopy(self._open_events),
                'impacts': self.native_impacts(),
                'tick': self.tick,
                'sim_time': self.sim_time,
            }
        return json.loads(self._sim.snapshot_json())

    def snapshot_array(self) -> np.ndarray:
        """Export all entity states as a C-contiguous `float64` NumPy array of shape `(N, 15)`."""
        count, raw = self._sim.snapshot_bytes()
        arr = np.frombuffer(raw, dtype=np.float64).reshape((count, _native.ENTITY_STATE_STRIDE)).copy()
        return arr


class RemoteSession:
    """TCP client session connected to a running `movara-server` instance."""

    def __init__(
        self,
        host: str = '127.0.0.1',
        port: int = 17890,
        *,
        client_name: str = 'movara-python',
        role: str = 'Controller',
        timeout: float = 5.0,
    ) -> None:
        self._sock = socket.create_connection((host, port), timeout=timeout)
        self._sock.settimeout(timeout)
        welcome = self._request({'Hello': {'client_name': client_name, 'role': role}})
        if 'Welcome' not in welcome:
            self.close()
            raise RuntimeError(f'unexpected handshake response: {welcome}')
        self.welcome: dict[str, Any] = welcome['Welcome']

    def close(self) -> None:
        self._sock.close()

    def __enter__(self) -> RemoteSession:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def _recv_exact(self, n: int) -> bytes:
        buf = bytearray()
        while len(buf) < n:
            chunk = self._sock.recv(n - len(buf))
            if not chunk:
                raise RuntimeError('connection closed by movara-server')
            buf.extend(chunk)
        return bytes(buf)

    def _request(self, payload: dict[str, Any] | str) -> dict[str, Any]:
        raw = json.dumps(payload).encode('utf-8')
        if len(raw) > _MAX_FRAME_BYTES:
            raise ValueError(f'frame exceeds max size: {len(raw)}')
        self._sock.sendall(struct.pack('>I', len(raw)) + raw)
        header = self._recv_exact(4)
        (length,) = struct.unpack('>I', header)
        if length == 0 or length > _MAX_FRAME_BYTES:
            raise RuntimeError(f'invalid response frame length: {length}')
        resp = json.loads(self._recv_exact(length).decode('utf-8'))
        if 'Error' in resp:
            err = resp['Error']
            raise RuntimeError(f'[{err["code"]}] {err["message"]} (halted={err["halted"]})')
        return resp

    def map_dict(self) -> dict[str, Any]:
        return self._request('GetMap')['Map']['map']

    def snapshot_dict(self) -> dict[str, Any]:
        return self._request('GetSnapshot')['Snapshot']['snapshot']

    def snapshot_array(self) -> np.ndarray:
        return _snapshot_dict_to_array(self.snapshot_dict())

    def submit_command(self, command: dict[str, Any]) -> dict[str, Any]:
        return self._request({'SubmitCommand': {'command': command}})['CommandAck']['result']

    def register_events(self, events: Sequence[EventSpec | dict[str, Any]]) -> int:
        """Register events and return the accepted count."""
        payload = _event_dicts(events)
        self._request({'register_scenario_events': {'events': payload}})['CommandAck']
        return len(payload)

    def trigger_event(self, event_id: str) -> bool:
        """Request a trigger on the next step and return True on acceptance."""
        self._request({'trigger_scenario_event_now': {'event_id': event_id}})['CommandAck']
        return True

    def cancel_event(self, event_id: str) -> bool:
        """Cancel a registered event and return True on acceptance."""
        self._request({'cancel_scenario_event': {'event_id': event_id}})['CommandAck']
        return True

    def set_signal_controller(self, config: SignalControllerConfig) -> None:
        """Replace the remote world's signal controller configuration."""
        self._request({'SetSignalController': {'config': asdict(config)}})['CommandAck']

    def set_junction_signal(
        self,
        junction_id: int,
        *,
        ns_green_s: float = 14.0,
        ew_green_s: float = 14.0,
        yellow_s: float = 3.0,
        all_red_s: float = 1.0,
        offset_s: float = 0.0,
        override_mode: str = 'Auto',
    ) -> None:
        """Replace one junction's timing and override mode."""
        _validate_junction_id(junction_id)
        timing = _junction_timing(ns_green_s, ew_green_s, yellow_s, all_red_s, offset_s, override_mode)
        payload = {'junction_id': junction_id, 'timing': timing, 'override_mode': override_mode}
        self._request({'SetJunctionSignal': payload})['CommandAck']

    def advance_junction_signal_phase(self, junction_id: int) -> None:
        """Request a manual phase advance through the mandatory clearance phases."""
        _validate_junction_id(junction_id)
        self._request({'AdvanceJunctionSignalPhase': {'junction_id': junction_id}})['CommandAck']

    def set_environment_preset(self, weather: str, sun: str) -> None:
        """Set the remote world's weather and sun presets."""
        if not isinstance(weather, str) or weather not in _WEATHER_PRESETS:
            raise ValueError(f'Invalid weather preset: {weather!r}')
        if not isinstance(sun, str) or sun not in _SUN_PRESETS:
            raise ValueError(f'Invalid sun preset: {sun!r}')
        elevation, azimuth = _SUN_PRESETS[sun]
        intensity, visibility, clouds, wetness, snow, sand, friction = _WEATHER_PRESETS[weather]
        if weather == 'Clear' and sun == 'Night':
            visibility, clouds = 1_200.0, 0.25
        spec = EnvironmentSpec(elevation, azimuth, weather, intensity, visibility, clouds, wetness, snow)
        self._set_environment(spec, sand, friction)

    def set_environment_params(
        self,
        sun_elevation_deg: float,
        sun_azimuth_deg: float,
        weather: str,
        precip_intensity: float,
        fog_visibility_m: float,
        cloud_cover: float,
        road_wetness: float,
        snow_cover: float,
    ) -> None:
        """Set the remote world's continuous environment parameters."""
        spec = EnvironmentSpec(
            sun_elevation_deg,
            sun_azimuth_deg,
            weather,
            precip_intensity,
            fog_visibility_m,
            cloud_cover,
            road_wetness,
            snow_cover,
        )
        sand_cover = precip_intensity * 0.88 if weather == 'Sandstorm' else 0.0
        friction = min(
            1.0 - 0.32 * road_wetness,
            1.0 - 0.58 * snow_cover,
            1.0 - 0.40 * sand_cover,
        )
        self._set_environment(spec, sand_cover, friction)

    def _set_environment(self, spec: EnvironmentSpec, sand_cover: float, friction: float) -> None:
        environment = spec._state_dict(sand_cover, friction)
        self._request({'SetEnvironment': {'environment': environment}})['CommandAck']

    def spawn_hazard(self, kind: str, x: float, y: float, z: float, yaw: float) -> int:
        """Spawn a road hazard at the given world pose and return its server-assigned ID."""
        HazardSpec(kind, x, y, z, yaw)
        response = self._request(
            {'SpawnHazard': {'kind': kind, 'position': {'x': x, 'y': y, 'z': z}, 'yaw': yaw}}
        )
        return response['HazardSpawned']['id']

    def clear_hazards(self) -> None:
        """Remove all road hazards from the remote world."""
        self._request('ClearHazards')['CommandAck']

    def trigger_pedestrian_jaywalk(
        self, entity_id: int, target_x: float, target_y: float, speed: float
    ) -> dict[str, Any]:
        return self.submit_command(
            {
                'TriggerPedestrianJaywalk': {
                    'entity_id': entity_id,
                    'target': {'x': target_x, 'y': target_y},
                    'speed': speed,
                }
            }
        )

    def step(self, dt: float | None = None) -> dict[str, Any]:
        return self._request({'Step': {'dt': dt}})['StepAck']['result']

    def set_paused(self, paused: bool) -> dict[str, Any]:
        return self._request({'SetPaused': {'paused': paused}})

    def reset(self) -> dict[str, Any]:
        return self._request('Reset')['Snapshot']['snapshot']
