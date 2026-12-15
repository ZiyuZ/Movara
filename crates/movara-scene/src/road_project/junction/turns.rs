use super::setback_for_lanes;
use crate::road_project::{Project, Road, alignment, invalid, parse_project};
use movara_core::CoreError;
use movara_core::road_layout::{PlanGeometry, PlanGeometryKind};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// Source IDs survive reordering and splitting at other junctions.
pub(in crate::road_project) type TurnRules<'a> = BTreeMap<(i64, i64, i32), &'a [String]>;

fn options(road: &Road, lane: i32) -> Vec<&'static str> {
    let count = if lane < 0 { road.forward } else { road.reverse };
    if lane == 0 || lane.unsigned_abs() > count as u32 {
        return vec![];
    }
    let mut turns = Vec::new();
    if lane.unsigned_abs() == 1 {
        turns.push("left");
    }
    turns.push("straight");
    if lane.unsigned_abs() == count as u32 {
        turns.push("right");
    }
    turns
}

fn axes(project: &Project) -> Result<BTreeMap<i64, (&Road, PlanGeometry)>, CoreError> {
    let mut axes = BTreeMap::new();
    for road in &project.roads {
        let (axis, heights) = alignment::reference(road)?;
        if heights.is_empty()
            && matches!(axis.kind, PlanGeometryKind::Line)
            && axes.insert(road.id, (road, axis)).is_some()
        {
            return Err(invalid(format!("Duplicate road ID {}", road.id)));
        }
    }
    Ok(axes)
}

// Offer independently editable crossings before the full grid passes spacing checks.
fn crossing((a, x): (&Road, PlanGeometry), (b, y): (&Road, PlanGeometry)) -> Option<[f64; 2]> {
    let [s, t] = super::grid::crossing_stations(x, y)?;
    for (g, station, other) in [(x, s, b), (y, t, a)] {
        if station.min(g.length - station)
            < setback_for_lanes(other.forward.max(other.reverse)) + 10. - 1e-8
        {
            return None;
        }
    }
    Some([x.x + s * x.hdg.cos(), x.y + s * x.hdg.sin()])
}

/// Return the full set of supported movements for each grid approach, before restrictions.
pub fn junction_options(project: &str) -> Result<Value, CoreError> {
    let project = parse_project(project)?;
    let mut result = Vec::new();
    if project.grid {
        let roads: Vec<_> = axes(&project)?.into_values().collect();
        for (i, &a) in roads.iter().enumerate() {
            for &b in &roads[i + 1..] {
                let Some(position) = crossing(a, b) else {
                    continue;
                };
                let mut lanes = Vec::new();
                for road in [a.0, b.0] {
                    for lane in (1..=road.forward).map(|n| -n).chain(1..=road.reverse) {
                        lanes
                            .push(json!({"road":road.id,"lane":lane,"options":options(road,lane)}));
                    }
                }
                result.push(json!({"roads":[a.0.id,b.0.id],"position":position,"lanes":lanes}));
            }
        }
    }
    Ok(Value::Array(result))
}

pub(in crate::road_project) fn validate_turns(
    project: &Project,
) -> Result<TurnRules<'_>, CoreError> {
    let mut rules = TurnRules::new();
    if project.roads.iter().all(|r| r.turns.is_empty()) {
        return Ok(rules);
    }
    if !project.grid {
        return Err(invalid("Enable junctions before assigning turns"));
    }
    let axes = axes(project)?;
    for road in &project.roads {
        let id = road.id;
        for rule in &road.turns {
            let (cross, lane) = (rule.cross, rule.lane);
            if rules.insert((id, cross, lane), &rule.allowed).is_some() {
                return Err(invalid(format!(
                    "Duplicate turn rule for road {id} lane {lane} at road {cross}"
                )));
            }
            let position = axes
                .get(&id)
                .zip(axes.get(&cross))
                .and_then(|(&a, &b)| crossing(a, b));
            if position.is_none() {
                return Err(invalid(format!(
                    "Roads {id} and {cross} have custom turns. Restore default turns before removing the intersection."
                )));
            }
            let available = options(road, lane);
            if rule.allowed.is_empty()
                || rule.allowed.iter().enumerate().any(|(i, turn)| {
                    rule.allowed[..i].contains(turn) || !available.contains(&turn.as_str())
                })
            {
                return Err(invalid(format!(
                    "Invalid allowed turns for road {id} lane {lane} at road {cross}. Options: {available:?}"
                )));
            }
        }
    }
    Ok(rules)
}
