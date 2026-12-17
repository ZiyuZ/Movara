//! An on/off ramp owns a station on a carriageway. Resolve its contact as
//! a split in the same station map used for at-grade crossings and sections.
use super::*;
use std::collections::BTreeMap;

pub(super) fn cuts(
    layout: &RoadLayout,
    axes: &[&RoadSpec],
    cuts: &mut [Vec<Cut>],
) -> Result<(), CoreError> {
    let mut gores = vec![Vec::new(); axes.len()];
    for ramp in &layout.roads {
        let Some(anchor) = &ramp.ramp_anchor else {
            continue;
        };
        let i = axes
            .iter()
            .position(|r| r.id == anchor.road)
            .ok_or_else(|| invalid("The ramp needs its original straight carriageway"))?;
        let r = axes[i];
        let guide = crate::ramp_guide(r)?
            .ok_or_else(|| invalid("The ramp needs its original straight carriageway"))?;
        if ramp.auto_junctions
            || ramp.lane_sections.len() != 1
            || !anchor.station.is_finite()
            || anchor.station <= 0.
            || anchor.station >= r.length
            || !(80.0..=500.).contains(&anchor.radius)
        {
            return Err(invalid("Invalid ramp attachment"));
        }
        // Only the physical openings and chevrons need exclusive space.
        // Adjacent solid lane lines may join into one continuous marking.
        let reach = crate::project::ramp::gore_reach(anchor.radius, guide.width);
        let s = anchor.station;
        gores[i].push(if anchor.merge {
            (s - reach, s)
        } else {
            (s, s + reach)
        });
        cuts[i].push(Cut {
            visit: 0,
            at: anchor.station,
            setback: [0.; 2],
            junction: None,
        });
    }
    for intervals in &mut gores {
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        if intervals.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err(invalid("Move the ramps apart to separate their gore areas"));
        }
    }
    Ok(())
}

pub(super) fn connect(
    layout: &mut RoadLayout,
    spans: &BTreeMap<String, crate::RoadSpan>,
) -> Result<(), CoreError> {
    for i in 0..layout.roads.len() {
        let Some(anchor) = layout.roads[i].ramp_anchor.take() else {
            continue;
        };
        let at = anchor.station;
        let find = |end: bool| {
            layout
                .roads
                .iter()
                .position(|r| {
                    spans.get(&r.id).is_some_and(|s| {
                        s.road == anchor.road
                            && (if end { s.end } else { s.start } - at).abs() < 1e-6
                    })
                })
                .ok_or_else(|| invalid("Move the ramp clear of other junctions"))
        };
        let (prev, next) = (find(true)?, find(false)?);
        let [before, after, ramp] = layout
            .roads
            .get_disjoint_mut([prev, next, i])
            .map_err(|_| invalid("Invalid ramp attachment"))?;
        let (old, through) = if anchor.merge {
            (after, before)
        } else {
            (before, after)
        };
        let id = format!("ramp:{}", ramp.id);
        let j = crate::project::ramp::connect(old, through, ramp, id, anchor.merge, anchor.radius)?;
        let lane = j.connections[1].lane_links[0].clone();
        let join = if anchor.merge { lane.to } else { lane.from };
        let p = old.eval_lane_center(0, join, if anchor.merge { 0. } else { old.length })?;
        let q = ramp.eval_lane_center(0, -1, if anchor.merge { ramp.length } else { 0. })?;
        if (p.position.x - q.position.x).hypot(p.position.y - q.position.y) > 0.01
            || (p.position.z - q.position.z).abs() > 0.01
            || (p.heading - q.heading).cos() < 1. - 1e-5
        {
            return Err(invalid("Keep the ramp tangent to the outside lane"));
        }
        layout.junctions.push(j);
    }
    Ok(())
}
