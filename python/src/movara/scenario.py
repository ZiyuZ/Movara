"""Portable configuration for a deterministic local scenario."""

from __future__ import annotations

import json
import math
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from movara.session import LocalSession


def _require_finite(name: str, value: float) -> None:
    try:
        if type(value) in (int, float) and math.isfinite(value):
            return
    except OverflowError:
        pass
    raise ValueError(f'{name} must be a finite number')


@dataclass(frozen=True)
class EnvironmentSpec:
    """Continuous lighting and road surface parameters, including Sandstorm weather."""

    sun_elevation_deg: float
    sun_azimuth_deg: float
    weather: str
    precip_intensity: float
    fog_visibility_m: float
    cloud_cover: float
    road_wetness: float
    snow_cover: float

    def __post_init__(self) -> None:
        if self.weather not in ('Clear', 'Fog', 'Rain', 'Snow', 'Sandstorm'):
            raise ValueError(f'Invalid weather: {self.weather!r}')
        for name, value in (
            ('sun_elevation_deg', self.sun_elevation_deg),
            ('sun_azimuth_deg', self.sun_azimuth_deg),
            ('fog_visibility_m', self.fog_visibility_m),
        ):
            _require_finite(name, value)
        if not -90.0 <= self.sun_elevation_deg <= 90.0:
            raise ValueError('sun_elevation_deg must be in [-90, 90]')
        if self.fog_visibility_m <= 0.0:
            raise ValueError('fog_visibility_m must be positive')
        for name, value in (
            ('precip_intensity', self.precip_intensity),
            ('cloud_cover', self.cloud_cover),
            ('road_wetness', self.road_wetness),
            ('snow_cover', self.snow_cover),
        ):
            _require_finite(name, value)
            if not 0.0 <= value <= 1.0:
                raise ValueError(f'{name} must be in [0, 1]')


@dataclass(frozen=True)
class HazardSpec:
    """A road hazard at a world-space position and heading."""

    kind: str
    x: float
    y: float
    z: float
    yaw: float

    def __post_init__(self) -> None:
        if self.kind not in ('Cone', 'Debris', 'FallenCargo', 'Pothole'):
            raise ValueError(f'Invalid hazard kind: {self.kind!r}')
        for name, value in (('x', self.x), ('y', self.y), ('z', self.z), ('yaw', self.yaw)):
            _require_finite(name, value)


@dataclass(frozen=True)
class ScenarioConfig:
    """Session construction parameters and world state to inject."""

    name: str
    seed: int
    dt: float
    environment: EnvironmentSpec
    hazards: list[HazardSpec]
    traffic_model: str = 'IdmStandard'

    def __post_init__(self) -> None:
        if not isinstance(self.name, str):
            raise ValueError('name must be a string')
        if type(self.seed) is not int or not 0 <= self.seed < 2**64:
            raise ValueError('seed must be an unsigned 64-bit integer')
        _require_finite('dt', self.dt)
        if self.dt <= 0.0:
            raise ValueError('dt must be positive')
        if not isinstance(self.environment, EnvironmentSpec):
            raise ValueError('environment must be an EnvironmentSpec')
        if not isinstance(self.traffic_model, str) or self.traffic_model not in (
            'IdmStandard',
            'IdmCautious',
            'IdmAggressive',
            'Krauss',
            'Gipps',
        ):
            raise ValueError(f'Invalid traffic_model: {self.traffic_model!r}')
        self._validate_hazards()

    def _validate_hazards(self) -> None:
        if not isinstance(self.hazards, list) or not all(isinstance(h, HazardSpec) for h in self.hazards):
            raise ValueError('hazards must be a list of HazardSpec objects')

    def to_json(self, path: str | Path) -> None:
        """Write the scenario as UTF-8 JSON."""
        self._validate_hazards()
        payload = json.dumps(asdict(self), indent=2, ensure_ascii=False, allow_nan=False)
        Path(path).write_text(payload + '\n', encoding='utf-8')

    @classmethod
    def from_json(cls, path: str | Path) -> ScenarioConfig:
        """Load and validate a scenario JSON file."""
        data = json.loads(Path(path).read_text(encoding='utf-8'))
        if not isinstance(data, dict):
            raise ValueError('Scenario JSON must be an object')
        if not isinstance(data.get('environment'), dict):
            raise ValueError('environment must be an object')
        if not isinstance(data.get('hazards'), list):
            raise ValueError('hazards must be an array')
        try:
            data['environment'] = EnvironmentSpec(**data['environment'])
            data['hazards'] = [HazardSpec(**hazard) for hazard in data['hazards']]
            return cls(**data)
        except TypeError as exc:
            raise ValueError(f'Invalid scenario JSON: {exc}') from exc

    def apply_to_session(self, session: LocalSession) -> None:
        """Apply to a local session constructed with this config's dt and seed."""
        session.apply_scenario(self)
