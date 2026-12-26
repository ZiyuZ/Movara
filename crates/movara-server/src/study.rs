//! One isolated, bounded trial per request. The caller may stop between
//! replicates. No live clock, subscriptions or recorded frames are allocated.
use crate::{ApiError, Host, scenario::InitialState, traffic::TrafficVersion};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_core::{
    ContactImpact, DomainEvent, EntityId, Footprint, Pose3, Session, Vec3,
    are_vertically_separated, contact::footprints_overlap,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

const PET_WINDOW_S: f64 = 5.0;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrialRequest {
    version: TrafficVersion,
    plan_index: usize,
    seed: u64,
    steps: u32,
    dt: f64,
    threshold_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    setting: Option<TrialSetting>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TrialSetting {
    factor: TrialFactor,
    value: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize, Clone, Copy)]
enum TrialFactor {
    ReactionDelay,
    CrossingDistance,
    CrossingSpeed,
}

impl TrialSetting {
    // A sweep must have exactly one unambiguous target. The session builder
    // validates the modified driver class or event with its normal rules.
    fn apply(&self, plan: &mut movara_scene::TrafficPlan) -> Result<(), ApiError> {
        if !self.value.is_finite() {
            return Err(ApiError::invalid("Sweep value must be finite"));
        }
        if matches!(self.factor, TrialFactor::ReactionDelay) {
            if !(0.0..=3.0).contains(&self.value) {
                return Err(ApiError::invalid("Reaction delay must be in 0..=3 s"));
            }
            let [class] = plan.drivers.classes.as_mut_slice() else {
                return Err(ApiError::invalid("Expected one driver class"));
            };
            class.reaction_delay_s = self.value;
        } else {
            let mut targets = plan.events.iter_mut().filter_map(|event| {
                if let movara_core::EventAction::CrossFromSide {
                    ahead_distance_m,
                    speed_mps,
                    ..
                } = &mut event.action
                {
                    return Some(if matches!(self.factor, TrialFactor::CrossingDistance) {
                        ahead_distance_m
                    } else {
                        speed_mps
                    });
                }
                None
            });
            let target = targets
                .next()
                .filter(|_| targets.next().is_none())
                .ok_or_else(|| ApiError::invalid("Expected one controlled crossing"))?;
            *target = self.value;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct TrailSample {
    t: f64,
    pose: Pose3,
    footprint: Footprint,
    height: f64,
    radius: f64,
}

impl TrailSample {
    fn new(t: f64, pose: Pose3, footprint: Footprint, height: f64) -> Self {
        let radius = match footprint {
            Footprint::Rectangle { length, width } => length.hypot(width) * 0.5,
            Footprint::Circle { radius } => radius,
        };
        Self {
            t,
            pose,
            footprint,
            height,
            radius,
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        let dx = self.pose.position.x - other.pose.position.x;
        let dy = self.pose.position.y - other.pose.position.y;
        let bound = self.radius + other.radius;
        dx * dx + dy * dy <= bound * bound
            && !are_vertically_separated(
                self.pose.position.z,
                self.height,
                other.pose.position.z,
                other.height,
            )
            && footprints_overlap(self.footprint, self.pose, other.footprint, other.pose)
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct TrialResult {
    request: TrialRequest,
    plan_name: String,
    ego_id: Option<EntityId>,
    observed_s: f64,
    min_ttc_s: Option<f64>,
    critical_tick: Option<u32>,
    other_id: Option<EntityId>,
    min_pet_s: Option<f64>,
    pet_other_id: Option<EntityId>,
    max_drac_mps2: Option<f64>,
    exposed_s: f64,
    peak_braking_mps2: f64,
    first_ego_impact: Option<ContactImpact>,
    total_impacts: usize,
    vehicle_pairs: usize,
    cyclist_pairs: usize,
    pedestrian_pairs: usize,
    triggered: usize,
    skipped: usize,
    unattempted: Vec<String>,
    skip_reasons: Vec<String>,
}

impl TrialResult {
    fn collect(
        mut session: Session,
        request: TrialRequest,
        plan_name: String,
    ) -> Result<Self, movara_core::CoreError> {
        let ego_id = session.ego_entity_id();
        let dt = request.dt;
        let mut result = Self {
            request,
            plan_name,
            ego_id,
            observed_s: 0.,
            min_ttc_s: None,
            critical_tick: None,
            other_id: None,
            min_pet_s: None,
            pet_other_id: None,
            max_drac_mps2: None,
            exposed_s: 0.,
            peak_braking_mps2: 0.,
            first_ego_impact: None,
            total_impacts: 0,
            vehicle_pairs: 0,
            cyclist_pairs: 0,
            pedestrian_pairs: 0,
            triggered: 0,
            skipped: 0,
            unattempted: vec![],
            skip_reasons: vec![],
        };
        let mut pairs = HashSet::new();
        let mut ego_trail: VecDeque<TrailSample> = VecDeque::new();
        let mut other_trails: HashMap<EntityId, VecDeque<TrailSample>> = HashMap::new();
        let mut frame = session.snapshot();
        for tick in 0..result.request.steps {
            let now = frame.sim_time;
            let subject = ego_id
                .filter(|_| result.first_ego_impact.is_none())
                .and_then(|id| frame.entities.iter().find(|e| e.id == id));
            let mut prediction: Option<(EntityId, f64)> = None;
            frame.projected_contacts(|a, b, kind, t| {
                if let Some(e) = subject
                    && (e.id == a || e.id == b)
                {
                    let other = if e.id == a { b } else { a };
                    if prediction.is_none_or(|(id, min)| (t, other) < (min, id)) {
                        prediction = Some((other, t));
                    }
                    if t > 1e-3 {
                        let other_vel = frame
                            .entities
                            .iter()
                            .find(|o| o.id == other)
                            .map_or(Vec3::ZERO, |o| o.linear_velocity);
                        let rel = (e.linear_velocity.x - other_vel.x)
                            .hypot(e.linear_velocity.y - other_vel.y);
                        if rel > 0.1 {
                            let drac = rel / (2.0 * t);
                            if result.max_drac_mps2.is_none_or(|m| drac > m) {
                                result.max_drac_mps2 = Some(drac);
                            }
                        }
                    }
                }
                if t <= result.request.threshold_s
                    && let Some(kind) = kind
                    && pairs.insert((a.min(b), a.max(b)))
                {
                    match kind {
                        movara_core::EntityKind::Cyclist => result.cyclist_pairs += 1,
                        movara_core::EntityKind::Pedestrian => result.pedestrian_pairs += 1,
                        _ => result.vehicle_pairs += 1,
                    }
                }
            });
            if let Some((id, t)) = prediction
                && result.min_ttc_s.is_none_or(|m| t < m)
            {
                result.min_ttc_s = Some(t);
                result.critical_tick = Some(tick);
                result.other_id = Some(id);
            }
            if let Some(e) = subject {
                let cutoff = now - PET_WINDOW_S;
                while ego_trail.front().is_some_and(|s| s.t < cutoff) {
                    ego_trail.pop_front();
                }
                let ego_now = TrailSample::new(now, e.pose, e.footprint, e.height);
                for other in &frame.entities {
                    if other.id == e.id {
                        continue;
                    }
                    let other_now =
                        TrailSample::new(now, other.pose, other.footprint, other.height);
                    let trail = other_trails.entry(other.id).or_default();
                    while trail.front().is_some_and(|s| s.t < cutoff) {
                        trail.pop_front();
                    }
                    if !ego_now.overlaps(&other_now) {
                        // Ego passed first, other enters ego's vacated footprint.
                        if let Some(prev) = ego_trail.iter().rev().find(|s| s.overlaps(&other_now))
                        {
                            let pet = now - prev.t;
                            if pet > 0.0 && result.min_pet_s.is_none_or(|m| pet < m) {
                                result.min_pet_s = Some(pet);
                                result.pet_other_id = Some(other.id);
                            }
                        }
                        // Other passed first, ego enters other's vacated footprint.
                        if let Some(prev) = trail.iter().rev().find(|s| s.overlaps(&ego_now)) {
                            let pet = now - prev.t;
                            if pet > 0.0 && result.min_pet_s.is_none_or(|m| pet < m) {
                                result.min_pet_s = Some(pet);
                                result.pet_other_id = Some(other.id);
                            }
                        }
                    }
                    trail.push_back(other_now);
                }
                ego_trail.push_back(ego_now);
            }
            session.step(dt)?;
            let next = session.snapshot();
            result.total_impacts += next.impacts.len();
            for event in &next.events {
                match event {
                    DomainEvent::ScenarioEventTriggered { .. } => result.triggered += 1,
                    DomainEvent::ScenarioEventSkipped { event_id, reason } => {
                        result.skipped += 1;
                        if result.skip_reasons.len() < 32 {
                            result.skip_reasons.push(format!("{event_id} · {reason}"));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(e) = subject {
                let impact = next
                    .impacts
                    .iter()
                    .find(|i| i.first == e.id.0 || i.second == e.id.0);
                let span = impact.map_or(dt, |i| (i.time_s - frame.sim_time).clamp(0., dt));
                result.observed_s += span;
                if prediction.is_some_and(|(_, t)| t <= result.request.threshold_s) {
                    result.exposed_s += span;
                }
                if let Some(i) = impact {
                    result.first_ego_impact = Some(i.clone());
                } else if let Some(after) = next.entities.iter().find(|a| a.id == e.id) {
                    // A contact forcibly stopping the car is not braking.
                    result.peak_braking_mps2 =
                        result.peak_braking_mps2.max((e.speed - after.speed) / dt);
                }
            }
            frame = next;
        }
        result.unattempted = frame
            .event_statuses
            .into_iter()
            .filter(|s| s.attempts == 0)
            .map(|s| s.id)
            .collect();
        Ok(result)
    }
}

pub(crate) async fn run(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<TrialRequest>,
) -> Result<Json<TrialResult>, ApiError> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    if !(1..=2400).contains(&req.steps)
        || !(0.02..=0.2).contains(&req.dt)
        || !(0.1..=5.).contains(&req.threshold_s)
        || req.seed > 9_007_199_254_740_991
    {
        return Err(ApiError::invalid(
            "Expected 1–2400 steps, dt 0.02–0.2 s, TTC 0.1–5 s and a nonnegative safe integer seed",
        ));
    }
    let permit = SLOTS.acquire().await.map_err(ApiError::internal)?;
    let project = host.project(id).await?;
    let (map, mut plan) = {
        let p = project.read().await;
        p.check_version(req.version)?;
        let plan = p
            .traffic()
            .traffic_plans()
            .plans
            .get(req.plan_index)
            .ok_or_else(|| ApiError::invalid("Unknown traffic plan"))?
            .clone();
        (p.map()?.clone(), plan)
    };
    plan.seed = req.seed;
    if let Some(setting) = &req.setting {
        setting.apply(&mut plan)?;
    }
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let name = plan.name.clone();
        let session = InitialState::Plan(Box::new(plan)).start(map)?;
        TrialResult::collect(session, req, name)
    })
    .await
    .map_err(ApiError::internal)?
    .map(Json)
    .map_err(ApiError::invalid)
}
