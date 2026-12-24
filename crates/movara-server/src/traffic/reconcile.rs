//! Explicit plan writes reject invalid references. A new map (or an old history
//! entry restored onto it) keeps the valid subset, without creating a user edit.
use super::{ApiError, CompiledMap, PlanHistory, TrafficPlan, TrafficPlanSet, endpoint};
use crate::scenario::start_plan;
use movara_scene::PlannedFlow;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Routes = BTreeMap<usize, BTreeSet<usize>>;

fn reachable(map: &CompiledMap, flow: &PlannedFlow, routes: &mut Routes) -> Result<bool, ApiError> {
    let (Ok(entry), Ok(exit)) = (
        endpoint(map, &flow.entry, true),
        endpoint(map, &flow.exit, false),
    ) else {
        return Ok(false);
    };
    if let std::collections::btree_map::Entry::Vacant(slot) = routes.entry(entry) {
        slot.insert(
            map.motor_routes(entry)
                .map_err(ApiError::invalid)?
                .into_iter()
                .map(|r| r.exit)
                .collect(),
        );
    }
    Ok(routes[&entry].contains(&exit))
}

fn signal(map: &CompiledMap, id: &str) -> bool {
    map.network()
        .signalized_junctions
        .iter()
        .any(|j| j.junction_id.to_string() == id)
}

fn populated(p: &TrafficPlan) -> bool {
    !p.population.vehicles.is_empty() || !p.population.walkers.is_empty()
}

pub(super) fn validate(map: &Arc<CompiledMap>, plans: &TrafficPlanSet) -> Result<(), ApiError> {
    plans.validate().map_err(ApiError::invalid)?;
    let mut routes = Routes::new();
    for p in &plans.plans {
        if let Some(calendar) = &p.calendar {
            calendar
                .validate(map.network())
                .map_err(ApiError::invalid)?;
        }
        if p.timings.keys().any(|id| !signal(map, id)) {
            return Err(ApiError::invalid("Unknown signalized junction"));
        }
        for (id, timing) in &p.timings {
            timing
                .validate_coverage(map.network(), id.parse().map_err(ApiError::invalid)?)
                .map_err(ApiError::invalid)?;
        }
        for f in &p.flows {
            if !reachable(map, f, &mut routes)? {
                return Err(ApiError::invalid("No route to this exit"));
            }
        }
        if populated(p) {
            start_plan(p, map.clone()).map_err(ApiError::invalid)?;
        }
    }
    Ok(())
}

// A retained lane key alone cannot validate stations, curb clearance, walking
// destinations or interactions between placements. Use the runtime admission path.
fn repair_population(map: &Arc<CompiledMap>, plan: &mut TrafficPlan) -> Result<(), ApiError> {
    if !populated(plan) || start_plan(plan, map.clone()).is_ok() {
        return Ok(());
    }
    let cars = std::mem::take(&mut plan.population.vehicles);
    let walkers = std::mem::take(&mut plan.population.walkers);
    // Do not discard placements to hide an unrelated configuration failure.
    start_plan(plan, map.clone()).map_err(ApiError::invalid)?;
    for car in cars {
        plan.population.vehicles.push(car);
        if start_plan(plan, map.clone()).is_err() {
            plan.population.vehicles.pop();
        }
    }
    for walker in walkers {
        plan.population.walkers.push(walker);
        if start_plan(plan, map.clone()).is_err() {
            plan.population.walkers.pop();
        }
    }
    Ok(())
}

pub(crate) fn repair(
    map: Option<&Arc<CompiledMap>>,
    history: &mut PlanHistory,
) -> Result<bool, ApiError> {
    let mut plans = history.traffic_plans().clone();
    let mut routes = Routes::new();
    for plan in &mut plans.plans {
        plan.timings.retain(|id, t| {
            map.is_some_and(|m| {
                signal(m, id)
                    && id
                        .parse()
                        .is_ok_and(|key| t.validate_coverage(m.network(), key).is_ok())
            })
        });
        if let Some(calendar) = &mut plan.calendar {
            calendar.windows.retain(|id, _| {
                map.is_some_and(|m| {
                    m.network()
                        .view
                        .signals
                        .iter()
                        .any(|s| s.id == *id && s.conditional.as_ref().is_some_and(|c| c.timed))
                })
            });
            if let Some(m) = map {
                calendar.validate(m.network()).map_err(ApiError::invalid)?;
            }
        }
        if let Some(map) = map {
            for flow in std::mem::take(&mut plan.flows) {
                if reachable(map, &flow, &mut routes)? {
                    plan.flows.push(flow);
                }
            }
            repair_population(map, plan)?;
        } else {
            plan.flows.clear();
            plan.population.vehicles.clear();
            plan.population.walkers.clear();
        }
    }
    if history.traffic_plans() == &plans {
        return Ok(false);
    }
    history
        .reconcile_current(plans)
        .map_err(ApiError::invalid)?;
    Ok(true)
}
