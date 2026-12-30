//! Replay one project plan without a server, a viewport or changes to the project.
//! Run with a .movara.json path, optional whole seconds, then a zero-based plan index.
//! Use --trace-ego, --seed=N, --countdown=on|off and --step-ms=N for comparisons.
use movara_core::{
    ContactId, JunctionPhase, LaneKey, SignalColor, World,
    contact::footprints_overlap,
    simulation::{LongitudinalCause, LongitudinalStep, StopReason, TripEvent},
};
use movara_runtime::{
    project::{Project, Source},
    scenario::InitialState,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    env,
    error::Error,
    fs,
};

const HARD_BRAKING: f64 = 4.5;

// Use integer millisecond boundaries like the session API. A final short
// interval ends exactly at the requested duration even for e.g. 33 ms.
#[derive(Clone, Copy, Default)]
struct Interval {
    start_ms: usize,
    end_ms: usize,
}

impl Interval {
    fn dt(self) -> f64 {
        (self.end_ms - self.start_ms) as f64 / 1000.
    }

    fn end_s(self) -> f64 {
        self.end_ms as f64 / 1000.
    }
}

#[derive(Default)]
struct Previous {
    end_ms: usize,
    acceleration: f64,
    cause: Option<LongitudinalCause>,
    emergency: bool,
    changing_to: Option<usize>,
    signal: Option<SignalApproach>,
}

/// Compare two distances from the same decision instant. At a crossing,
/// distance_m includes only the fraction of the last step up to the stripe.
#[derive(Clone, Copy, Serialize)]
struct SignalApproach {
    first_signal_target_s: f64,
    speed_mps: f64,
    minimum_braking_m: Option<f64>,
    distance_m: f64,
}

impl SignalApproach {
    fn observe(
        previous: Option<&Previous>,
        tick: Interval,
        step: LongitudinalStep,
        travel: f64,
    ) -> Option<Self> {
        let driver = step.native_driver?;
        if step.stop_reason != Some(StopReason::Signal) {
            return None;
        }
        let mut approach = previous
            .filter(|p| p.end_ms == tick.start_ms)
            .and_then(|p| p.signal)
            .unwrap_or(Self {
                first_signal_target_s: tick.start_ms as f64 / 1000.,
                speed_mps: step.start_speed,
                minimum_braking_m: driver.estimated_stop_distance_m,
                distance_m: 0.,
            });
        approach.distance_m += travel;
        Some(approach)
    }
}

#[derive(Default, Serialize)]
struct Braking {
    seconds: f64,
    peak_deceleration_mps2: f64,
    vehicle_at_peak: u64,
    time_at_peak_s: f64,
}

#[derive(Serialize)]
struct Gap {
    time_s: f64,
    vehicle: u64,
    leader: u64,
    follower_lane: LaneKey,
    leader_lane: Option<LaneKey>,
    follower_speed_mps: f64,
    leader_speed_mps: Option<f64>,
    observed_gap_m: f64,
    center_distance_m: Option<f64>,
    footprints_overlap_xy: Option<bool>,
}

#[derive(Serialize)]
struct Jerk {
    time_s: f64,
    vehicle: u64,
    lane: LaneKey,
    previous_acceleration_mps2: f64,
    acceleration_mps2: f64,
    previous_cause: Option<LongitudinalCause>,
    cause: Option<LongitudinalCause>,
    stop: Option<StopReason>,
    speed_mps: f64,
}

/// Attribute each episode once, at the first sample above the threshold.
/// A nearby stop can be present without being the active constraint.
#[derive(Serialize)]
struct BrakeOnset {
    vehicle: u64,
    time_s: f64,
    lane: LaneKey,
    speed_mps: f64,
    cause: Option<LongitudinalCause>,
    stop: Option<StopReason>,
    stop_distance_m: Option<f64>,
    leader: Option<u64>,
}

/// Keep actual crossings separate from nonphysical speed changes. Keep the
/// original request and the path/sweep reductions even when the onset of
/// hard braking occurred on an earlier step.
#[derive(Serialize)]
struct MotionEvent {
    time_s: f64,
    vehicle: u64,
    lane: LaneKey,
    end_speed_mps: f64,
    deceleration_mps2: f64,
    junction_id: Option<u64>,
    phase_at_end: Option<JunctionPhase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    signal_at_start: Option<SignalColor>,
    immobilizing_contact: Option<ContactId>,
    signal_approach: Option<SignalApproach>,
    step: LongitudinalStep,
}

#[derive(Serialize)]
struct EgoSample {
    time_s: f64,
    x: f64,
    y: f64,
    speed_mps: f64,
    acceleration_mps2: Option<f64>,
    changing_lane: bool,
    door_open: bool,
    cause: Option<LongitudinalCause>,
    stop: Option<StopReason>,
}

fn sample(world: &World, tick: Interval, id: u64) -> Option<EgoSample> {
    let car = world.vehicles().iter().find(|v| v.id == id)?;
    let step = car.longitudinal_step;
    Some(EgoSample {
        time_s: tick.end_s(),
        x: car.pose.position.x,
        y: car.pose.position.y,
        speed_mps: car.speed,
        acceleration_mps2: step
            .filter(|_| tick.dt() > 0.)
            .map(|s| (car.speed - s.start_speed) / tick.dt()),
        changing_lane: car.lane_change.is_some(),
        door_open: car
            .doors
            .is_some_and(|d| d.fraction.iter().any(|v| *v > 0.)),
        cause: step.and_then(|s| s.native_driver.map(|d| d.cause)),
        stop: step.and_then(|s| s.stop_reason),
    })
}

#[derive(Default, Serialize)]
struct Metrics {
    samples: u64,
    peak_vehicles: usize,
    lane_changes_started: u64,
    lane_changes_completed: u64,
    peak_deceleration_mps2: f64,
    peak_jerk_mps3: f64,
    peak_jerk_event: Option<Jerk>,
    closest_observation: Option<Gap>,
    emergency_episodes: u64,
    native_braking: BTreeMap<LongitudinalCause, Braking>,
    hard_braking_episodes: u64,
    hard_braking_onsets: Vec<BrakeOnset>,
    brake_limit_exceedances: Vec<MotionEvent>,
    green_passages: u64,
    #[serde(skip)]
    lane_passages: Vec<u64>,
    signal_crossings: Vec<MotionEvent>,
    impacts: usize,
    arrivals: usize,
    ego_arrival_s: Option<f64>,
}

impl Metrics {
    fn observe(
        &mut self,
        world: &World,
        tick: Interval,
        ego: Option<u64>,
        previous: &mut HashMap<u64, Previous>,
    ) {
        self.peak_vehicles = self.peak_vehicles.max(world.vehicles().len());
        self.impacts += world.impacts().len();
        for event in world.trip_events() {
            if let TripEvent::Arrived { vehicle, .. } = event {
                self.arrivals += 1;
                if Some(*vehicle) == ego {
                    self.ego_arrival_s.get_or_insert(tick.end_s());
                }
            }
        }
        let event = |vehicle,
                     lane_index: usize,
                     end_speed_mps,
                     step: LongitudinalStep,
                     signal_approach,
                     signal_at_start| {
            let lane = &world.network().driving_lanes[lane_index];
            let junction_id = lane.signal_junction_id;
            MotionEvent {
                time_s: tick.end_s(),
                vehicle,
                lane: lane.key.clone(),
                end_speed_mps,
                deceleration_mps2: (step.start_speed - end_speed_mps) / tick.dt(),
                junction_id,
                phase_at_end: junction_id.and_then(|id| {
                    world
                        .junction_signals()
                        .into_iter()
                        .find(|j| j.junction_id == id)
                        .map(|j| j.phase)
                }),
                signal_at_start,
                immobilizing_contact: world
                    .vehicles()
                    .iter()
                    .find(|c| c.id == vehicle)
                    .and_then(|c| c.accident_contact_id()),
                signal_approach,
                step,
            }
        };
        // A crossing can end on a connector or beyond the open boundary.
        // Read the settled path before advancing per-driver history.
        for passage in world.signal_passages() {
            self.lane_passages[passage.lane_index] += 1;
            if passage.color == SignalColor::Green {
                self.green_passages += 1;
                continue;
            }
            let approach = SignalApproach::observe(
                previous.get(&passage.vehicle),
                tick,
                passage.step,
                passage.travel_m,
            );
            self.signal_crossings.push(event(
                passage.vehicle,
                passage.lane_index,
                passage.end_speed_mps,
                passage.step,
                approach,
                Some(passage.color),
            ));
        }
        for car in world.vehicles() {
            let Some(step) = car.longitudinal_step else {
                continue;
            };
            self.samples += 1;
            let old = previous.entry(car.id).or_default();
            let contiguous = old.end_ms > 0 && old.end_ms == tick.start_ms;
            let acceleration = (car.speed - step.start_speed) / tick.dt();
            self.peak_deceleration_mps2 = self.peak_deceleration_mps2.max(-acceleration);
            // Count actual episodes separately from emergency requests.
            let cause = step.native_driver.map(|driver| driver.cause);
            let signal = step.native_driver.and_then(|d| {
                SignalApproach::observe(
                    Some(old),
                    tick,
                    step,
                    d.crossing_travel_m.unwrap_or(d.travel_m),
                )
            });
            let lane = |i: usize| world.network().driving_lanes[i].key.clone();
            if acceleration < -HARD_BRAKING && (!contiguous || old.acceleration >= -HARD_BRAKING) {
                self.hard_braking_episodes += 1;
                self.hard_braking_onsets.push(BrakeOnset {
                    vehicle: car.id,
                    time_s: tick.end_s(),
                    lane: lane(car.lane_index),
                    speed_mps: step.start_speed,
                    cause,
                    stop: step.stop_reason,
                    stop_distance_m: step.stop_distance_m,
                    leader: step.leader_id,
                });
            }
            if let Some(driver) = step.native_driver
                && -acceleration > driver.physical_limit_mps2 + 1e-6
            {
                self.brake_limit_exceedances.push(event(
                    car.id,
                    car.lane_index,
                    car.speed,
                    step,
                    signal,
                    None,
                ));
            }
            if acceleration < -0.1
                && let Some(driver) = step.native_driver
            {
                let braking = self.native_braking.entry(driver.cause).or_default();
                braking.seconds += tick.dt();
                if -acceleration > braking.peak_deceleration_mps2 {
                    braking.peak_deceleration_mps2 = -acceleration;
                    braking.vehicle_at_peak = car.id;
                    braking.time_at_peak_s = tick.end_s();
                }
            }
            let jerk = (acceleration - old.acceleration).abs() / tick.dt();
            if contiguous && jerk > self.peak_jerk_mps3 {
                self.peak_jerk_mps3 = jerk;
                self.peak_jerk_event = Some(Jerk {
                    time_s: tick.end_s(),
                    vehicle: car.id,
                    lane: lane(car.lane_index),
                    previous_acceleration_mps2: old.acceleration,
                    acceleration_mps2: acceleration,
                    previous_cause: old.cause,
                    cause,
                    stop: step.stop_reason,
                    speed_mps: car.speed,
                });
            }
            if let (Some(gap), Some(leader)) = (step.leader_gap_m, step.leader_id)
                && self
                    .closest_observation
                    .as_ref()
                    .is_none_or(|g| gap < g.observed_gap_m)
            {
                let other = world
                    .vehicles()
                    .iter()
                    .chain(world.cyclists())
                    .find(|o| o.id == leader);
                // Only materialize footprints for a new minimum. The sensor
                // gap is a longitudinal projection, not a collision test.
                let snapshots = world.entity_snapshots();
                let find = |id| snapshots.iter().find(|v| v.id.0 == id);
                let overlap = find(car.id)
                    .zip(find(leader))
                    .map(|(a, b)| footprints_overlap(a.footprint, a.pose, b.footprint, b.pose));
                let distance = other.map(|o| {
                    let p = o.pose.position;
                    (p.x - car.pose.position.x).hypot(p.y - car.pose.position.y)
                });
                self.closest_observation = Some(Gap {
                    time_s: tick.end_s(),
                    vehicle: car.id,
                    leader,
                    follower_lane: lane(car.lane_index),
                    leader_lane: other.map(|o| lane(o.lane_index)),
                    follower_speed_mps: car.speed,
                    leader_speed_mps: other.map(|o| o.speed),
                    observed_gap_m: gap,
                    center_distance_m: distance,
                    footprints_overlap_xy: overlap,
                });
            }
            if step.emergency_braking && (!contiguous || !old.emergency) {
                self.emergency_episodes += 1;
            }
            let changing_to = car.lane_change.map(|c| c.target_lane);
            if changing_to.is_some() && (!contiguous || changing_to != old.changing_to) {
                self.lane_changes_started += 1;
            }
            if contiguous
                && old.changing_to == Some(car.lane_index)
                && changing_to != old.changing_to
            {
                self.lane_changes_completed += 1;
            }
            *old = Previous {
                end_ms: tick.end_ms,
                acceleration,
                cause,
                emergency: step.emergency_braking,
                signal: signal.filter(|_| !step.native_driver.is_some_and(|d| d.crossed_stop_line)),
                changing_to,
            };
        }
        previous.retain(|_, state| state.end_ms == tick.end_ms);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "expected PROJECT.movara.json [SECONDS] [PLAN_INDEX] [--trace-ego] [--seed=N] [--countdown=on|off] [--step-ms=N]";
    let mut args = env::args_os().skip(1);
    let path = args.next().ok_or(USAGE)?;
    let mut trace = false;
    let mut step_ms = 50;
    let (mut seconds, mut index, mut seed, mut countdown) = (None, None, None, None);
    for arg in args {
        let value = arg.to_str().ok_or(USAGE)?;
        match value.split_once('=') {
            Some(("--countdown", "on")) => countdown = Some(true),
            Some(("--countdown", "off")) => countdown = Some(false),
            Some(("--seed", n)) => seed = Some(n.parse::<u64>()?),
            Some(("--step-ms", n)) => step_ms = n.parse::<usize>()?,
            None if value == "--trace-ego" => trace = true,
            None if seconds.is_none() => seconds = Some(value.parse::<usize>()?),
            None if index.is_none() => index = Some(value.parse::<usize>()?),
            _ => return Err(USAGE.into()),
        }
    }
    let seconds = seconds.unwrap_or(30);
    if seconds == 0 || !(1..=1000).contains(&step_ms) {
        return Err(USAGE.into());
    }
    let duration_ms = seconds.checked_mul(1000).ok_or("duration too large")?;
    let project = Project::load(Source::Project(serde_json::from_slice(&fs::read(path)?)?))?;
    let plans = project.traffic().traffic_plans();
    let index = index.unwrap_or(plans.active);
    let mut plan = plans
        .plans
        .get(index)
        .ok_or("plan index out of range")?
        .clone();
    if let Some(seed) = seed {
        plan.seed = seed;
    }
    if let Some(enabled) = countdown {
        for junction in &project.map()?.network().signalized_junctions {
            let id = junction.junction_id.to_string();
            plan.timings.entry(id).or_default().countdown = Some(enabled);
        }
    }
    let mut session = InitialState::Plan(Box::new(plan.clone())).start(project.map()?.clone())?;
    let ego = session.ego_entity_id().map(|v| v.0);
    let mut previous = HashMap::new();
    let mut metrics = Metrics {
        lane_passages: vec![0; session.traffic().network().driving_lanes.len()],
        ..Metrics::default()
    };
    let mut samples = Vec::new();
    let tracing = ego.filter(|_| trace);
    if let Some(id) = tracing {
        samples.extend(sample(session.traffic(), Interval::default(), id));
    }
    for start_ms in (0..duration_ms).step_by(step_ms) {
        let tick = Interval {
            start_ms,
            end_ms: start_ms.saturating_add(step_ms).min(duration_ms),
        };
        session.step(tick.dt())?;
        metrics.observe(session.traffic(), tick, ego, &mut previous);
        if let Some(id) = tracing
            && tick.start_ms / 200 != tick.end_ms / 200
        {
            samples.extend(sample(session.traffic(), tick, id));
        }
    }
    let world = session.traffic();
    let last_ego = world
        .vehicles()
        .iter()
        .find(|v| ego == Some(v.id))
        .map(|v| {
            serde_json::json!({
                "road":world.network().driving_lanes[v.lane_index].key,
                "station_m":v.s_along_lane, "speed_mps":v.speed,
                "remaining_lanes":v.motor_trip().map(|t| t.remaining().len()),
                "stop":v.longitudinal_step.and_then(|l|l.stop_reason),
            })
        });
    // Include unused lanes: disconnected demand can look healthy in totals.
    let passages: Vec<_> = world
        .network()
        .driving_lanes
        .iter()
        .filter(|lane| {
            !lane.bicycle_only
                && world.traffic_model() == movara_core::TrafficModelPreset::MovaraNative
        })
        .filter_map(|lane| {
            let junction = lane.signal_junction_id?;
            Some(serde_json::json!({
                "junction_id": junction, "approach": lane.approach_direction, "lane": lane.key,
                "passages": metrics.lane_passages[lane.index]
            }))
        })
        .collect();
    let mut report = serde_json::json!({
        "signal_lanes": passages,
        "initial_ego":ego,"initial_ego_at_end":last_ego,
        "plan":plan.name,"plan_index":index,"model":plan.model,"seed":plan.seed,
        "seconds":seconds,"step_s":step_ms as f64 / 1000.,"metrics":metrics,
    });
    if let Some(enabled) = countdown {
        report["countdown_override"] = enabled.into();
    }
    if trace {
        report["ego_trace"] = serde_json::to_value(samples)?;
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
