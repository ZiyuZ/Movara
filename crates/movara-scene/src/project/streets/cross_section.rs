//! Keep the cross section continuous across end-to-end joins.
use super::*;

// Return true for a join that reverses the road's reference direction.
fn reversed_join(ends: [Point; 2], other: &RoadSpec) -> Result<Option<bool>, CoreError> {
    let a = point(other, 0.)?;
    let b = point(other, other.length)?;
    Ok(if near(a, ends[0]) || near(b, ends[1]) {
        Some(true)
    } else if near(a, ends[1]) || near(b, ends[0]) {
        Some(false)
    } else {
        None
    })
}

pub(super) fn check_counts(counts: [usize; 2]) -> Result<(), CoreError> {
    if counts == [0, 0] || counts.iter().any(|&n| n > 4) {
        return Err(invalid(
            "Keep at least one driving lane and at most four per direction",
        ));
    }
    Ok(())
}

// A shared end has a one-to-one correspondence of lanes. Follow only
// these ends, never intersecting axes, and swap directions at a reversed join.
fn chain(layout: &RoadLayout, start: usize) -> Result<BTreeMap<usize, bool>, CoreError> {
    if !layout.roads[start].auto_junctions {
        return Err(invalid("Choose a drawn street"));
    }
    let mut pending = vec![(start, false)];
    let mut visited = BTreeMap::new();
    while let Some((i, next)) = pending.pop() {
        if visited.contains_key(&i) {
            continue;
        }
        visited.insert(i, next);
        let r = &layout.roads[i];
        if open(r) {
            let ends = [point(r, 0.)?, point(r, r.length)?];
            for (j, other) in layout
                .roads
                .iter()
                .enumerate()
                .filter(|(j, o)| !visited.contains_key(j) && open(o))
            {
                if let Some(flip) = reversed_join(ends, other)? {
                    pending.push((j, flip ^ next));
                }
            }
        }
    }
    Ok(visited)
}

pub(in crate::project) fn sidewalks(
    layout: &mut RoadLayout,
    undo: &mut Vec<LayoutEdit>,
    start: usize,
    widths: [f64; 2],
) -> Result<(), CoreError> {
    if widths.iter().any(|w| !(1.0..=12.).contains(w)) {
        return Err(invalid("Use sidewalk widths of 1 to 12 m"));
    }
    let linked = chain(layout, start)?;
    for (i, flip) in linked {
        let r = &mut layout.roads[i];
        let cross = &mut r.lane_sections[0];
        let mut widths = widths;
        if flip {
            widths.reverse();
        }
        for (side, width) in [&mut cross.right, &mut cross.left].into_iter().zip(widths) {
            let Some(lane) = side.last_mut().filter(|l| l.lane_type == "sidewalk") else {
                continue;
            };
            undo.push(LayoutEdit::LaneWidths {
                road: r.id.clone(),
                lane: lane.id,
                points: section::controls(&lane.widths),
            });
            lane.widths = section::widths(&[[0., width]], r.length)?;
        }
    }
    Ok(())
}

pub(in crate::project) fn resize(
    layout: &mut RoadLayout,
    controls: &mut BTreeMap<String, JunctionSettings>,
    undo: &mut Vec<LayoutEdit>,
    start: usize,
    counts: [usize; 2],
) -> Result<(), CoreError> {
    check_counts(counts)?;
    for (i, flip) in chain(layout, start)? {
        let next = if flip { [counts[1], counts[0]] } else { counts };
        let old = section::counts(&layout.roads[i]);
        if old == next {
            continue;
        }
        let road = &mut layout.roads[i];
        if section::has_taper(road) {
            return Err(invalid(
                "Remove the lane transition before resizing the full street",
            ));
        }
        let id = road.id.clone();
        undo.push(LayoutEdit::AddRoad {
            road: Box::new(road.clone()),
            index: Some(i),
        });
        undo.push(LayoutEdit::RemoveRoad { id: id.clone() });
        section::resize(road, next);

        // A no-right-turn rule belongs on the new curb lane.
        for (junction, settings) in controls.iter_mut() {
            let before = settings.prohibited.clone();
            let mut updated = BTreeSet::new();
            for key in &before {
                let fields: Vec<_> = key.split(':').collect();
                let mut movement = key.clone();
                if fields.len() >= 4 && fields[0] == id {
                    let lane = fields[2].parse::<i32>().map_err(invalid)?;
                    let side = usize::from(lane > 0);
                    if next[side] == 0 {
                        continue;
                    }
                    if fields.last() == Some(&"Right") && lane.unsigned_abs() as usize == old[side]
                    {
                        let src = lane.signum() * next[side] as i32;
                        movement = format!("{}:{}:{src}:{}", id, fields[1], fields[3..].join(":"));
                    }
                }
                updated.insert(movement);
            }
            if updated != before {
                undo.push(LayoutEdit::JunctionTurns {
                    id: junction.clone(),
                    prohibited: before,
                });
                settings.prohibited = updated;
            }
        }
    }
    // A changed curb lane can make an explicit movement automatic. Keep one
    // physical path and put the old override back on undo.
    if controls
        .iter()
        .any(|(id, s)| !s.links.is_empty() && !layout.junctions.iter().any(|j| &j.id == id))
    {
        let auto = super::movements(layout)?;
        for (id, settings) in controls.iter_mut() {
            let previous = settings.links.clone();
            settings
                .links
                .retain(|link| !auto.iter().any(|m| &m.junction == id && &m.link == link));
            if settings.links != previous {
                undo.push(LayoutEdit::JunctionLinks {
                    id: id.clone(),
                    links: previous,
                });
            }
        }
    }
    controls.retain(|_, s| *s != JunctionSettings::default());
    Ok(())
}
