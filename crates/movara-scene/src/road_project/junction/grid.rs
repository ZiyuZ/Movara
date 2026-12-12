use super::{
    Control, JunctionSpec, LinkElementType, RoadLinkTarget, RoadSpec, add_connection, control,
    invalid, setback, trim,
};
use movara_core::CoreError;
use std::collections::BTreeMap;

struct Cut {
    station: f64,
    radius: f64,
    other: i64,
    junction: String,
}

pub(in crate::road_project) fn grid(
    sources: BTreeMap<i64, (Option<i64>, RoadSpec)>,
    mut crossings: Vec<(i64, i64)>,
    roads: &mut Vec<RoadSpec>,
    junctions: &mut Vec<JunctionSpec>,
) -> Result<(), CoreError> {
    crossings.sort_unstable();
    let mut cuts = BTreeMap::<i64, Vec<Cut>>::new();
    for &(a, b) in &crossings {
        let x = sources[&a].1.geometries[0];
        let y = sources[&b].1.geometries[0];
        if (x.hdg - y.hdg).cos().abs() > 1e-10 {
            return Err(invalid(format!(
                "Grid roads {a} and {b} must cross at a right angle"
            )));
        }
        for (id, other, g, h) in [(a, b, x, y), (b, a, y, x)] {
            // The other road's origin projects onto this axis at their intersection.
            cuts.entry(id).or_default().push(Cut {
                station: (h.x - g.x) * g.hdg.cos() + (h.y - g.y) * g.hdg.sin(),
                radius: setback(&sources[&other].1),
                other,
                junction: format!("{a}+{b}"),
            });
        }
    }

    // At each cut the two adjoining segments occupy consecutive slots.
    let mut near = BTreeMap::new();
    for (id, (_, road)) in sources {
        let Some(mut stops) = cuts.remove(&id) else {
            roads.push(road);
            continue;
        };
        stops.sort_by(|a, b| a.station.total_cmp(&b.station));
        let mut start = 0.;
        let mut predecessor = None;
        for i in 0..=stops.len() {
            let next = stops.get(i);
            let end = next.map_or(road.length, |cut| cut.station - cut.radius);
            if end - start < 10. - 1e-8 {
                return Err(invalid(format!(
                    "Grid road {id} needs at least 10 m of clear road between junctions and at each end"
                )));
            }
            let mut segment = road.clone();
            trim(&mut segment, start, end);
            if i > 0 {
                segment.id = format!("{id}:{i}");
                segment.predecessor = predecessor.take();
                control(&mut segment, Control::LightAtStart);
            }
            if let Some(cut) = next {
                near.insert((id, cut.other), roads.len());
                let link = RoadLinkTarget {
                    element_type: LinkElementType::Junction,
                    element_id: cut.junction.clone(),
                    contact_point: None,
                };
                segment.successor = Some(link.clone());
                predecessor = Some(link);
                control(&mut segment, Control::LightAtEnd);
                start = cut.station + cut.radius;
            }
            roads.push(segment);
        }
    }

    let mut connectors = Vec::new();
    for (a, b) in crossings {
        let mut junction = JunctionSpec {
            id: format!("{a}+{b}"),
            name: format!("Junction {a} + {b}"),
            connections: vec![],
        };
        for (i, j) in [
            (near[&(a, b)], near[&(b, a)]),
            (near[&(b, a)], near[&(a, b)]),
        ] {
            let angle = roads[j].geometries[0].hdg - roads[i].geometries[0].hdg;
            for (from, to, sign) in [
                (&roads[i], &roads[i + 1], -1),
                (&roads[i + 1], &roads[i], 1),
            ] {
                let section = &from.lane_sections[0];
                let lanes = if sign < 0 {
                    &section.right
                } else {
                    &section.left
                };
                for lane in lanes {
                    add_connection(&mut junction, &mut connectors, from, lane.id, to, lane.id)?;
                }
                // Left turns use the inside lanes, right turns the outside lanes.
                for (dest, out) in [(&roads[j], 1), (&roads[j + 1], -1)] {
                    let left = (angle.sin() > 0.) == (sign == out);
                    let target = &dest.lane_sections[0];
                    let count = if out < 0 {
                        target.right.len()
                    } else {
                        target.left.len()
                    };
                    let src = if left {
                        sign
                    } else {
                        sign * lanes.len() as i32
                    };
                    let dst = if left { out } else { out * count as i32 };
                    add_connection(&mut junction, &mut connectors, from, src, dest, dst)?;
                }
            }
        }
        junctions.push(junction);
    }
    roads.extend(connectors);
    Ok(())
}
