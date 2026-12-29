//! Mutable traffic world, participant models and runtime decisions.
mod actors;
mod braking;
mod compiled;
mod cyclists;
pub mod demand;
mod impacts;
mod indications;
mod lane_change;
mod lateral;
pub mod models;
mod native;
mod pedestrians;
pub mod population;
mod riding;
mod route_preview;
mod routing;
mod scenario;
mod signs;
mod spatial;
mod steering;
mod traffic;
mod visibility;
mod waiting;
mod world;

pub use actors::{
    AgentAction, LaneChange, LongitudinalStep, Pedestrian, StopReason, TrafficStepStats, Vehicle,
    WalkingPolicy, WorldConfig,
};
use actors::{lane_velocity, walking_velocity};
pub use compiled::CompiledMap;
pub use world::{EgoControl, TurnSignal, World};

pub use braking::BrakeConfig;
pub use impacts::ContactImpact;
pub use indications::{SignalIndications, SignalPassage};
pub use native::{
    LongitudinalCause, NativeDriverConfig, NativeDriverObservation, NativeDriverStep,
};
pub use navigation::{SidewalkPosition, WalkExit, WalkLeg, WalkRoute};
pub use riding::{CycleKind, CyclingPolicy, RiderSnapshot, RidingAction};
pub use routing::{MotorRoute, MotorTrip, RoutePolicy, TripEvent};
pub use visibility::PerceptionConfig;
pub use waiting::{WaitCause, WaitStep, WaitTrace};
pub use walking::{PedestrianModel, PedestrianPace};

use crate::ConflictGraph;
use crate::contact::ActiveContact;
use crate::entity::{
    ControlMode, EntityId, EntityKind, EntitySnapshot, Footprint, MotionStatus,
    PedestrianBehaviorState,
};
use crate::environment::{EnvironmentState, HazardKind, RoadHazard, SurfacePatch};
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec3};
use crate::network::walk::WalkingPath;
use crate::network::*;
use crate::road_layout::map_error;
use crate::signal::{
    JunctionSignalController, JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming,
    SignalControllerConfig,
};
use crate::signal::{SignalGroup, SignalSnapshot};
use crate::simulation::models::{DriverProfile, TrafficModelParams, TrafficModelPreset};
use geometry::{curve_speed_limits, positive_parameter};
use models::carla_driver;
use pedestrians::{PedestrianCrossing, connect_crosswalk, spawn_pedestrians};
use pedestrians::{navigation, walk_area, walking};
use population::Population;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use traffic::{FOLLOW_MARGIN_M, spawn_is_clear, spawn_vehicle, validate_heterogeneity};
const CROSS_LANE_RANGE_M: f64 = 12.5;
use world::ego_transition_error;

#[cfg(test)]
fn two_lane_test_world() -> (World, usize) {
    use crate::parse_xodr;
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="a" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-3" type="sidewalk"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let source = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -2)
        .unwrap()
        .index;

    let world = World::new(
        net,
        WorldConfig {
            target_vehicle_count: 2,
            target_pedestrian_count: Some(1),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    (world, source)
}
