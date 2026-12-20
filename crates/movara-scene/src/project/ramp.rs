//! Add a direct merge or fork at a station or free carriageway end. The outer lane
//! remains open to both movements until the two pavement edges separate.
use super::*;
use movara_core::road_layout::{JunctionSpec, PlanGeometryKind, RoadSpeed};

use crate::compile::ramp::{GORE_WIDTH, connect, edge, gore, ramp_guide};
pub(super) fn create(
    old: &mut AuthoredRoad,
    first: i64,
    j: String,
    merge: bool,
    r: f64,
) -> Result<(AuthoredRoad, AuthoredRoad, JunctionSpec), CoreError> {
    let error = || invalid("Choose a free end of a divided right-hand carriageway");
    if old.auto_junctions || !old.right_hand_traffic || !(80.0..=500.).contains(&r) {
        return Err(error());
    }
    let s = if merge { 0. } else { old.length };
    let p = old.eval_reference_line(s)?;
    let sign = if merge { -1. } else { 1. };
    let (sin, cos) = p.heading.sin_cos();
    let x = p.position.x;
    let y = p.position.y;
    let through_length = 180.;
    let mut through = carriageway::extend(
        old,
        first,
        merge,
        [
            x + sign * through_length * cos,
            y + sign * through_length * sin,
        ],
    )?;
    let id = first
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))?;
    let mut ramp = branch(old, s, id, merge, r, 0.55)?;
    let junction = connect(old, &mut through, &mut ramp, j, merge, r)?;
    Ok((through, ramp, junction))
}

pub(super) fn place(
    main: &AuthoredRoad,
    id: i64,
    station: f64,
    merge: bool,
    radius: f64,
    angle: f64,
) -> Result<AuthoredRoad, CoreError> {
    if ramp_guide(main)?.is_none()
        || !(80.0..=500.).contains(&radius)
        || !(0.1..=1.57).contains(&angle)
        || !(0.0..main.length).contains(&station)
    {
        return Err(invalid(
            "Choose a straight one-way carriageway and a ramp radius of 80 to 500 m",
        ));
    }
    let mut ramp = branch(main, station, id, merge, radius, angle)?;
    ramp.ramp_anchor = Some(crate::model::RampAnchor {
        road: main.id.clone(),
        station,
        merge,
        radius,
    });
    ramp.name = format!(
        "{} ramp · R{}",
        if merge { "Entrance" } else { "Exit" },
        main.id
    );
    Ok(ramp)
}

fn branch(
    main: &AuthoredRoad,
    s: f64,
    id: i64,
    merge: bool,
    r: f64,
    angle: f64,
) -> Result<AuthoredRoad, CoreError> {
    let p = main.eval_reference_line(s)?;
    let (sin, cos) = p.heading.sin_cos();
    let (x, y) = (p.position.x, p.position.y);
    let error = || invalid("Choose a free end of a divided right-hand carriageway");
    let sec = &main.lane_sections[crate::compile::section::index_at(main, s)];
    let n = sec
        .right
        .iter()
        .take_while(|l| l.lane_type == "driving")
        .count();
    if n == 0
        || sec.left.iter().any(|l| l.lane_type != "shoulder")
        || sec.right[n..].iter().any(|l| l.lane_type != "shoulder")
        || p.roll.abs() > 1e-6
    {
        return Err(error());
    }
    let lane = main.eval_lane_center(crate::compile::section::index_at(main, s), -(n as i32), s)?;
    let w = lane.width;
    if !(2.5..=5.).contains(&w) {
        return Err(error());
    }
    if angle < ((r - w) / (r + GORE_WIDTH)).acos() + 0.01 {
        return Err(invalid("Pull farther along the road to clear the gore"));
    }
    let t = (lane.position.y - y) * cos - (lane.position.x - x) * sin + w / 2.;
    let a = x - t * sin;
    let b = y + t * cos;
    let shared = r * (1. - w / r).acos();
    let mut ramp =
        carriageway::carriageway(id, [a, b], [a + cos * 100., b + sin * 100.], 1, w, 1.75)?;

    let h = p.heading + angle;
    let g = &mut ramp.geometries[0];
    g.x = if merge {
        a + r * (p.heading.sin() - h.sin())
    } else {
        a
    };
    g.y = if merge {
        b + r * (h.cos() - p.heading.cos())
    } else {
        b
    };
    g.hdg = if merge { h } else { p.heading };
    g.length = r * angle;
    g.kind = PlanGeometryKind::Arc { curvature: -1. / r };
    ramp.length = g.length;
    ramp.elevations = vec![movara_core::road_layout::CubicPoly {
        s0: 0.,
        a: p.position.z,
        b: -p.pitch.tan(),
        c: 0.,
        d: 0.,
    }];
    if merge {
        ramp.elevations[0].a = p.position.z + ramp.length * p.pitch.tan();
    }
    ramp.types[0].kind = "rural".into();
    ramp.types[0].speed = Some(RoadSpeed::LimitMps(50. / 3.6));
    ramp.lane_sections[0].center.as_mut().unwrap().road_marks = edge(ramp.length, shared, merge);
    ramp.reference_controls = initial_controls(&ramp);
    gore(&mut ramp, r, w, merge);
    Ok(ramp)
}
