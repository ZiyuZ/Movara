//! One isolated, bounded trial per request. The caller may stop between
//! replicates. No live clock, subscriptions or recorded frames are allocated.
use crate::{ApiError, Host, scenario::InitialState, traffic::TrafficVersion};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_core::{ContactImpact, DomainEvent, EntityId, Session};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
        if matches!(self.factor, TrialFactor::ReactionDelay) {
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
        let mut pairs = std::collections::HashSet::new();
        let mut frame = session.snapshot();
        for tick in 0..result.request.steps {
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
