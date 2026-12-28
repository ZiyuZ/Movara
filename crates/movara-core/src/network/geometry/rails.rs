//! Read continuous OpenDRIVE guard rails for clients that load raw XML
//! without the authoring layer. Never bridge a break between repeats.
use super::{CoreError, RoadSpec, map_error, road_marker};
use crate::{GuardrailKind, GuardrailRun, road_layout::RoadObjectSpec};

pub(super) fn read(
    road: &RoadSpec,
    object: &RoadObjectSpec,
    step: f64,
    rails: &mut Vec<GuardrailRun>,
) -> Result<(), CoreError> {
    let subtype = object.details.subtype.as_deref();
    if object.object_type != "barrier" || !matches!(subtype, Some("guardRail" | "concreteBarrier"))
    {
        return Ok(());
    }
    let kind = if subtype == Some("concreteBarrier") {
        GuardrailKind::Concrete
    } else if object
        .details
        .user_data
        .iter()
        .any(|a| a.code == "movara.guardrail" && a.value.as_deref() == Some("bike"))
    {
        GuardrailKind::Bike
    } else {
        GuardrailKind::Median
    };
    let new_run = || GuardrailRun {
        kind,
        points: vec![],
        dimensions: (kind == GuardrailKind::Concrete).then(Vec::new),
    };
    let mut run = new_run();
    // Both the object and its repeats can omit width. Use the nominal
    // concrete footprint only when neither specifies a section.
    let default_width = if object.width > 0. {
        object.width
    } else {
        0.42
    };
    for r in &object.details.repeats {
        if r.distance != 0. || r.length <= 0. {
            continue;
        }
        let start = r.s.max(0.);
        let end = (r.s + r.length).min(road.length);
        if start >= end {
            continue;
        }
        let steps = if r.detached == Some(true) {
            1
        } else {
            ((end - start) / step.min(2.5)).ceil() as usize
        };
        run.points
            .try_reserve(steps.saturating_add(1))
            .map_err(|_| map_error("Too many guardrail samples"))?;
        for i in 0..=steps {
            let s = start + (end - start) * (i as f64 / steps as f64);
            let linear =
                |values: [f64; 2]| values[0] + (s - r.s) / r.length * (values[1] - values[0]);
            let t = if r.lateral_coefficients.iter().any(Option::is_some) {
                let [b, c, d] = r.lateral_coefficients.map(|v| v.unwrap_or(0.));
                let ds = s - r.s;
                r.t[0] + ds * (b + ds * (c + ds * d))
            } else {
                linear(r.t)
            };
            let (p, _) = road_marker(road, s.min(road.length), t, linear(r.z_offset), 0.)?;
            let section = [
                linear(r.width.map(|w| w.unwrap_or(default_width))),
                linear(r.height),
            ];
            if i == 0
                && let Some(prev) = run.points.last()
            {
                let continuous = run
                    .dimensions
                    .as_ref()
                    .and_then(|d| d.last())
                    .is_none_or(|v| (v[0] - section[0]).abs() + (v[1] - section[1]).abs() < 1e-6);
                if continuous
                    && (prev.x - p.x).abs() + (prev.y - p.y).abs() + (prev.z - p.z).abs() < 1e-6
                {
                    continue;
                }
                rails.push(std::mem::replace(&mut run, new_run()));
            }
            if let Some(profile) = &mut run.dimensions {
                if section.iter().any(|&v| v < 0. || !v.is_finite()) {
                    return Err(map_error("Invalid concrete barrier width or height"));
                }
                profile.push(section);
            }
            run.points.push(p);
        }
    }
    if run.points.len() > 1 {
        rails.push(run);
    }
    Ok(())
}
