mod active;
mod build;
mod driving;
mod ego;
mod query;
mod settings;
mod step;
use super::*;
use ego::EgoState;
pub(super) use ego::ego_transition_error;
pub use ego::{EgoControl, TurnSignal};
use std::sync::Arc;
/// Deterministic open-boundary traffic flow simulator on a [`RoadNetwork`]:
/// - Vehicles follow directed lanes and choose downstream junction branches deterministically.
/// - Vehicles reaching the end of an open exit lane (`successors.is_empty()`) are automatically despawned.
/// - New vehicles are deterministically spawned on clear `entry_lanes` to maintain `target_vehicle_count`.
#[derive(Debug, Clone)]
pub struct World {
    pub(super) map: Arc<CompiledMap>,
    pub(super) config: WorldConfig,
    pub(super) next_entity_id: u64,
    pub(super) ego: EgoState,
    pub(super) signals: SignalState,
    pub(super) environment: EnvironmentRuntime,
    pub(super) scenario: ScenarioState,
    pub(super) contacts: ContactState,
    pub(super) pedestrians: PedestrianState,
    pub(super) demand: DemandState,
    pub(super) traffic: TrafficState,
}
#[derive(Debug, Clone)]
pub(super) struct SignalState {
    pub(super) controller: JunctionSignalController,
    pub(super) sign_calendar: SignCalendar,
    pub(super) lane_signs: Arc<Vec<signs::LaneSigns>>,
    pub(super) sign_variants: indications::SignVariants,
}
#[derive(Debug, Clone)]
pub(super) struct EnvironmentRuntime {
    pub(super) state: EnvironmentState,
    pub(super) surface_patches: Vec<SurfacePatch>,
    pub(super) hazards: Vec<RoadHazard>,
}
#[derive(Debug, Clone)]
pub(super) struct ScenarioState {
    pub(super) event_engine: crate::EventEngine,
    pub(super) event_time: f64,
    pub(super) scenario_events: Vec<crate::DomainEvent>,
}
#[derive(Debug, Clone)]
pub(super) struct ContactState {
    pub(super) next_impact_id: u64,
    pub(super) last_impacts: Vec<ContactImpact>,
    pub(super) static_stops: std::collections::BTreeMap<u64, crate::StaticContact>,
    pub(super) ego_contacts: Vec<ActiveContact>,
    pub(super) cleared_contact_ids: HashSet<u64>,
}
#[derive(Debug, Clone)]
pub(super) struct PedestrianState {
    pub(super) boarded: std::collections::BTreeMap<u64, u64>,
    pub(super) alighted: std::collections::BTreeMap<u64, u64>,
    pub(super) walkers: Vec<Pedestrian>,
    pub(super) walk_streams: Vec<population::WalkStream>,
}
#[derive(Debug, Clone)]
pub(super) struct DemandState {
    pub(super) streams: Vec<demand::Stream>,
    pub(super) regulate: bool,
    pub(super) demand_hz: u32,
}
#[derive(Debug, Clone)]
pub(super) struct TrafficState {
    pub(super) fleet: Arc<[crate::FleetEntry]>,
    pub(super) traffic_model_params: TrafficModelParams,
    pub(super) rng: DeterministicRng,
    pub(super) cyclist_rng: DeterministicRng,
    pub(super) driver_mix: crate::simulation::models::DriverMix,
    pub(super) dawdle_seed: u64,
    pub(super) vehicles: Vec<Vehicle>,
    pub(super) cyclists: Vec<Vehicle>,
    pub(super) cyclist_spawn_slots: Vec<(usize, f64)>,
    pub(super) cyclist_target: usize,
    pub(super) trip_events: Vec<TripEvent>,
    pub(super) signal_passages: Vec<SignalPassage>,
    pub(super) native_drivers: std::collections::BTreeMap<u64, native::Driver>,
    pub(super) entry_rng: DeterministicRng,
    pub(super) total_spawned: u64,
    pub(super) total_despawned: u64,
}
