"""Construct scenario events using movara-core's externally tagged JSON format."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from copy import deepcopy
from dataclasses import dataclass
from enum import StrEnum
from typing import TYPE_CHECKING, Any, Self

if TYPE_CHECKING:
    from movara.scenario import EnvironmentSpec

type Tagged = dict[str, Any]
type TriggerValue = str | Tagged
type Role = str | Tagged


class TriggerEdge(StrEnum):
    RISING = 'Rising'
    LEVEL = 'Level'


class TargetResolution(StrEnum):
    EXISTING_ONLY = 'ExistingOnly'
    EXISTING_OR_SPAWN = 'ExistingOrSpawn'


class EventPhase(StrEnum):
    TRIGGERED = 'Triggered'
    COMPLETED = 'Completed'
    SKIPPED = 'Skipped'


class LaneSide(StrEnum):
    LEFT = 'Left'
    RIGHT = 'Right'
    EITHER = 'Either'


def _tag(tag: str, **fields: Any) -> Tagged:
    return {tag: fields}


def _role(value: Role) -> Role:
    # Subject arguments accept either a Rust TargetRole value or a Target selector.
    return value['role'] if isinstance(value, dict) and 'role' in value else value


class Trigger:
    """Factories for trigger values. Zone shapes use Rust's tagged ZoneShape JSON."""

    @staticmethod
    def manual() -> str:
        return 'Manual'

    @staticmethod
    def at_time(time_s: float) -> Tagged:
        return _tag('AtTime', time_s=time_s)

    @staticmethod
    def after_delay(delay_s: float) -> Tagged:
        return _tag('AfterDelay', delay_s=delay_s)

    @staticmethod
    def enter_zone(
        shape: Tagged, *, subject: Role = 'Ego', z_range: tuple[float, float] | None = None
    ) -> Tagged:
        return _tag(
            'EnterZone',
            subject=_role(subject),
            shape=deepcopy(shape),
            z_range=list(z_range) if z_range is not None else None,
        )

    @staticmethod
    def leave_zone(
        shape: Tagged, *, subject: Role = 'Ego', z_range: tuple[float, float] | None = None
    ) -> Tagged:
        return _tag(
            'LeaveZone',
            subject=_role(subject),
            shape=deepcopy(shape),
            z_range=list(z_range) if z_range is not None else None,
        )

    @staticmethod
    def reach_road_station(
        road_id: str,
        s_m: float,
        *,
        lane_id: int | None = None,
        tolerance_m: float = 3.0,
        subject: Role = 'Ego',
    ) -> Tagged:
        return _tag(
            'ReachRoadStation',
            subject=_role(subject),
            road_id=road_id,
            s_m=s_m,
            lane_id=lane_id,
            tolerance_m=tolerance_m,
        )

    @staticmethod
    def near_junction(junction_id: int, radius_m: float, *, subject: Role = 'Ego') -> Tagged:
        return _tag('NearJunction', subject=_role(subject), junction_id=junction_id, radius_m=radius_m)

    @staticmethod
    def speed_range(
        min_mps: float | None = None, max_mps: float | None = None, *, subject: Role = 'Ego'
    ) -> Tagged:
        return _tag('SpeedRange', subject=_role(subject), min_mps=min_mps, max_mps=max_mps)

    @staticmethod
    def standstill_duration(
        duration_s: float, speed_threshold_mps: float, *, subject: Role = 'Ego'
    ) -> Tagged:
        return _tag(
            'StandstillDuration',
            subject=_role(subject),
            duration_s=duration_s,
            speed_threshold_mps=speed_threshold_mps,
        )

    @staticmethod
    def traveled_distance(distance_m: float, *, subject: Role = 'Ego') -> Tagged:
        return _tag('TraveledDistance', subject=_role(subject), distance_m=distance_m)

    @staticmethod
    def relative_distance(
        other: Role, max_distance_m: float, *, longitudinal_only: bool = False, subject: Role = 'Ego'
    ) -> Tagged:
        return _tag(
            'RelativeDistance',
            subject=_role(subject),
            other=_role(other),
            max_distance_m=max_distance_m,
            longitudinal_only=longitudinal_only,
        )

    @staticmethod
    def time_to_collision(other: Role, max_ttc_s: float, *, subject: Role = 'Ego') -> Tagged:
        return _tag('TimeToCollision', subject=_role(subject), other=_role(other), max_ttc_s=max_ttc_s)

    @staticmethod
    def time_headway(other: Role, max_thw_s: float, *, subject: Role = 'Ego') -> Tagged:
        return _tag('TimeHeadway', subject=_role(subject), other=_role(other), max_thw_s=max_thw_s)

    @staticmethod
    def signal_state_is(junction_id: int, direction: str, state: str) -> Tagged:
        return _tag('SignalStateIs', junction_id=junction_id, direction=direction, state=state)

    @staticmethod
    def weather_matches(
        *,
        min_precip: float | None = None,
        max_visibility_m: float | None = None,
        min_road_wetness: float | None = None,
    ) -> Tagged:
        return _tag(
            'WeatherMatches',
            min_precip=min_precip,
            max_visibility_m=max_visibility_m,
            min_road_wetness=min_road_wetness,
        )

    @staticmethod
    def after_event(
        event_id: str, phase: EventPhase | str = EventPhase.COMPLETED, delay_s: float = 0.0
    ) -> Tagged:
        return _tag('AfterEvent', event_id=event_id, phase=EventPhase(phase).value, delay_s=delay_s)

    @staticmethod
    def all_of(triggers: Sequence[TriggerValue]) -> Tagged:
        return {'AllOf': list(triggers)}

    @staticmethod
    def any_of(triggers: Sequence[TriggerValue]) -> Tagged:
        return {'AnyOf': list(triggers)}

    @staticmethod
    def not_(trigger: TriggerValue) -> Tagged:
        return {'Not': trigger}


def _target(
    role: Role,
    *,
    min_distance_m: float | None = None,
    max_distance_m: float | None = None,
    ahead_only: bool = False,
    resolution: TargetResolution | str = TargetResolution.EXISTING_ONLY,
) -> Tagged:
    return {
        'role': role,
        'filter': {
            'min_distance_m': min_distance_m,
            'max_distance_m': max_distance_m,
            'ahead_only': ahead_only,
        },
        'resolution': TargetResolution(resolution).value,
    }


class Target:
    """Factories for target selectors, matching a role with optional spatial constraints."""

    @staticmethod
    def ego() -> Tagged:
        return _target('Ego')

    @staticmethod
    def lead_vehicle(
        *,
        min_distance_m: float | None = None,
        max_distance_m: float | None = None,
        ahead_only: bool = False,
        resolution: TargetResolution | str = TargetResolution.EXISTING_ONLY,
    ) -> Tagged:
        return _target(
            'LeadVehicle',
            min_distance_m=min_distance_m,
            max_distance_m=max_distance_m,
            ahead_only=ahead_only,
            resolution=resolution,
        )

    @staticmethod
    def adjacent_vehicle(
        side: LaneSide | str = LaneSide.EITHER,
        *,
        min_distance_m: float | None = None,
        max_distance_m: float | None = None,
        ahead_only: bool = False,
        resolution: TargetResolution | str = TargetResolution.EXISTING_ONLY,
    ) -> Tagged:
        return _target(
            _tag('AdjacentVehicle', side=LaneSide(side).value),
            min_distance_m=min_distance_m,
            max_distance_m=max_distance_m,
            ahead_only=ahead_only,
            resolution=resolution,
        )

    @staticmethod
    def roadside_pedestrian(
        *,
        min_distance_m: float | None = None,
        max_distance_m: float | None = None,
        ahead_only: bool = False,
        resolution: TargetResolution | str = TargetResolution.EXISTING_ONLY,
    ) -> Tagged:
        return _target(
            'RoadsidePedestrianOrCyclist',
            min_distance_m=min_distance_m,
            max_distance_m=max_distance_m,
            ahead_only=ahead_only,
            resolution=resolution,
        )

    @staticmethod
    def entity_by_id(entity_id: int) -> Tagged:
        return _target({'EntityById': entity_id})

    @staticmethod
    def world() -> Tagged:
        return _target('WorldLocation')


class Action:
    """Factories for event actions. Pose and surface patches use their Rust JSON shapes."""

    @staticmethod
    def sudden_cross(speed_mps: float | None = None, *, allow_cyclist: bool = False) -> Tagged:
        return _tag('SuddenCross', speed_mps=speed_mps, allow_cyclist=allow_cyclist)

    @staticmethod
    def cut_in(
        side: LaneSide | str = LaneSide.EITHER,
        *,
        target_speed_mps: float | None = None,
        post_brake_mps2: float | None = None,
    ) -> Tagged:
        return _tag(
            'CutIn',
            side=LaneSide(side).value,
            target_speed_mps=target_speed_mps,
            post_brake_mps2=post_brake_mps2,
        )

    @staticmethod
    def hard_brake(decel_mps2: float, target_speed_mps: float, hold_s: float) -> Tagged:
        return _tag('HardBrake', decel_mps2=decel_mps2, target_speed_mps=target_speed_mps, hold_s=hold_s)

    @staticmethod
    def spawn_hazard(
        kind: str, *, ahead_distance_m: float | None = None, pose: Mapping[str, Any] | None = None
    ) -> Tagged:
        return _tag(
            'SpawnHazard',
            kind=kind,
            ahead_distance_m=ahead_distance_m,
            pose=deepcopy(dict(pose)) if pose is not None else None,
        )

    @staticmethod
    def weather_transition(
        environment: EnvironmentSpec | Mapping[str, Any],
        transition_s: float,
        *,
        surface_patch: Mapping[str, Any] | None = None,
    ) -> Tagged:
        target = (
            deepcopy(dict(environment)) if isinstance(environment, Mapping) else environment.to_state_dict()
        )
        return _tag(
            'WeatherTransition',
            target=target,
            transition_s=transition_s,
            surface_patch=deepcopy(dict(surface_patch)) if surface_patch is not None else None,
        )

    @staticmethod
    def signal_override(junction_id: int, override_mode: str, duration_s: float | None = None) -> Tagged:
        return _tag(
            'SignalOverride', junction_id=junction_id, override_mode=override_mode, duration_s=duration_s
        )


@dataclass(frozen=True)
class EventSpec:
    """A declarative ScenarioEvent. The core validates trigger and action semantics at registration."""

    id: str
    trigger: TriggerValue
    target: Tagged
    action: Tagged
    edge: TriggerEdge | str = TriggerEdge.RISING
    max_fires: int | None = 1
    cooldown_s: float = 0.0

    def to_dict(self) -> Tagged:
        """Return an independent dictionary ready for JSON serialization."""
        return {
            'id': self.id,
            'trigger': deepcopy(self.trigger),
            'edge': TriggerEdge(self.edge).value,
            'max_fires': self.max_fires,
            'cooldown_s': self.cooldown_s,
            'target': deepcopy(self.target),
            'action': deepcopy(self.action),
        }

    @classmethod
    def from_dict(cls, data: Mapping[str, Any]) -> Self:
        """Read a serde ScenarioEvent, including its optional defaults."""
        event = deepcopy(dict(data))
        event['edge'] = TriggerEdge(event.get('edge', TriggerEdge.RISING))
        return cls(**event)


def _event_dicts(events: Sequence[EventSpec | Tagged]) -> list[Tagged]:
    return [event.to_dict() if isinstance(event, EventSpec) else deepcopy(event) for event in events]
