use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Mask {
    left: bool,
    right: bool,
    center: bool,
}
impl Mask {
    fn temporary(self, id: i32) -> bool {
        match id.signum() {
            1 => self.left,
            -1 => self.right,
            _ => self.center,
        }
    }
    pub(super) fn select_links(
        self,
        links: &mut LaneLinks,
        road: &str,
        id: i32,
    ) -> Result<(), CoreError> {
        links.permanent.retain(|&to| !self.temporary(to));
        for to in std::mem::take(&mut links.temporary) {
            if !self.temporary(to) {
                return Err(map_error(format!(
                    "road {road} lane {id} links to a missing temporary section for lane {to}"
                )));
            }
            links.permanent.push(to);
        }
        Ok(())
    }
}

pub(super) fn group(
    section: &LaneSection,
    source_end: f64,
    left: bool,
    start: f64,
    end: f64,
    temp: bool,
) -> Result<Vec<LaneSpec>, CoreError> {
    let lanes = if left { &section.left } else { &section.right };
    lanes
        .iter()
        .map(|source| {
            let mut lane = slice::lane(source, section, source_end, start, end)?;
            for (station, links, interior) in [
                (start, &mut lane.predecessors, start > section.s),
                (end, &mut lane.successors, end < source_end),
            ] {
                if interior && source.width_at("work zone", station - section.s)? > 0. {
                    if temp {
                        links.temporary.push(lane.id)
                    } else {
                        links.permanent.push(lane.id)
                    }
                }
            }
            Ok(lane)
        })
        .collect()
}

// Two groups share a center line. If only one is replaced, changing the
// center offset would silently move the inherited lanes as well.
fn ensure_same_axis(
    road: &RoadSpec,
    layer: &LaneLayer,
    start: f64,
    end: f64,
) -> Result<(), CoreError> {
    for s in std::iter::once(start).chain(
        road.lane_offsets
            .iter()
            .chain(&layer.lane_offsets)
            .map(|p| p.s0)
            .filter(|&s| s > start && s < end),
    ) {
        if curve::coefficients(&road.lane_offsets, s) != curve::coefficients(&layer.lane_offsets, s)
        {
            return Err(map_error(format!(
                "road {}: temporary and retained permanent lanes have different center offsets at s={s}",
                road.id
            )));
        }
    }
    Ok(())
}

pub(super) fn select_sections(r: &mut RoadSpec, layer: &LaneLayer) -> Result<Vec<Mask>, CoreError> {
    let mut active = Vec::new();
    let mut mask = Vec::new();
    let mut offsets = Vec::new();
    let overlays: Vec<_> = spans(layer, r.length).collect();
    let mut cuts = vec![r.length];
    cuts.extend(r.lane_sections.iter().map(|s| s.s));
    cuts.extend(overlays.iter().flat_map(|(s, end)| [s.s, *end]));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut last = None;
    for span in cuts.windows(2) {
        let (start, end) = (span[0], span[1]);
        let idx = r.lane_sections.partition_point(|s| s.s <= start) - 1;
        let base = &r.lane_sections[idx];
        let base_end = r.lane_sections.get(idx + 1).map_or(r.length, |s| s.s);
        let overlay = overlays
            .get(overlays.partition_point(|(_, end)| *end <= start))
            .copied()
            .filter(|(s, _)| s.s <= start);
        let (source, source_end) = overlay.unwrap_or((base, base_end));
        let m = Mask {
            left: overlay.is_some() && !source.left.is_empty(),
            right: overlay.is_some() && !source.right.is_empty(),
            center: overlay.is_some() && source.center.is_some(),
        };
        if overlay.is_some()
            && ((!m.left && !base.left.is_empty()) || (!m.right && !base.right.is_empty()))
        {
            ensure_same_axis(r, layer, start, end)?;
        }
        let side = |left, temp| {
            if temp {
                group(source, source_end, left, start, end, true)
            } else {
                group(base, base_end, left, start, end, false)
            }
        };
        let (center, center_end) = if m.center {
            (source, source_end)
        } else {
            (base, base_end)
        };
        active.push(LaneSection {
            user_data: center.user_data.clone(),
            s: start,
            length: None,
            center: center
                .center
                .as_ref()
                .map(|l| slice::lane(l, center, center_end, start, end))
                .transpose()?,
            left: side(true, m.left)?,
            right: side(false, m.right)?,
        });
        let temp = overlay.is_some();
        let polys = if temp {
            &layer.lane_offsets
        } else {
            &r.lane_offsets
        };
        if last != Some(temp) {
            let [a, b, c, d] = curve::coefficients(polys, start);
            offsets.push(CubicPoly {
                s0: start,
                a,
                b,
                c,
                d,
            });
        }
        offsets.extend(
            polys
                .iter()
                .filter(|p| p.s0 >= start && p.s0 < end && (p.s0 != start || last == Some(temp)))
                .copied(),
        );
        last = Some(temp);
        mask.push(m);
    }
    r.lane_sections = active;
    r.lane_offsets = offsets;
    Ok(mask)
}

// On a cut interior to a permanent section there is no authored link at the
// cut. Use explicit declarations at the temporary end, including forks and
// merges. Do not connect same-numbered lanes across layers by assumption.
pub(super) fn transitions(road: &mut RoadSpec, masks: &[Mask]) -> Result<(), CoreError> {
    for i in 1..road.lane_sections.len() {
        let (before, after) = road.lane_sections.split_at_mut(i);
        let (a, b) = (&mut before[i - 1], &mut after[0]);
        let s = b.s;
        for left in [false, true] {
            let side = if left { 1 } else { -1 };
            if masks[i - 1].temporary(side) == masks[i].temporary(side) {
                continue;
            }
            let (a_lanes, b_lanes) = if left {
                (&mut a.left, &mut b.left)
            } else {
                (&mut a.right, &mut b.right)
            };
            let entry = masks[i].temporary(side);
            let (temporary, base) = if entry {
                (b_lanes, a_lanes)
            } else {
                (a_lanes, b_lanes)
            };
            for lane in temporary.iter_mut().filter(|l| l.is_travel_lane()) {
                let at_temporary = if entry { 0. } else { s - a.s };
                if lane.width_at(&road.id, at_temporary)? <= 1e-8 {
                    continue;
                }
                let links = if entry {
                    &mut lane.predecessors
                } else {
                    &mut lane.successors
                };
                let mut linked = false;
                for candidate in base.iter_mut().filter(|l| l.is_travel_lane()) {
                    let at_base = if entry { s - a.s } else { 0. };
                    if candidate.width_at(&road.id, at_base)? <= 1e-8 {
                        continue;
                    }
                    let back = if entry {
                        &mut candidate.successors
                    } else {
                        &mut candidate.predecessors
                    };
                    if links.permanent.contains(&candidate.id) || back.permanent.contains(&lane.id)
                    {
                        if !links.permanent.contains(&candidate.id) {
                            links.permanent.push(candidate.id);
                        }
                        if !back.permanent.contains(&lane.id) {
                            back.permanent.push(lane.id);
                        }
                        linked = true;
                    }
                }
                if !linked {
                    return Err(map_error(format!(
                        "road {} temporary lane {} requires a declared permanent contact at s={s}",
                        road.id, lane.id
                    )));
                }
            }
        }
    }
    Ok(())
}
