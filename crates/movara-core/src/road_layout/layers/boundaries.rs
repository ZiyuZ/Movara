//! OpenDRIVE 1.9 §11.6 requires a permanent lane section boundary at every
//! transition to or from a work zone, even for a one-sided road closure.
use super::*;

struct Transition {
    station: f64,
    enter: bool,
    permanent: i32,
    temporary: i32,
}

impl RoadSpec {
    /// Materialize only contacts declared by a temporary lane ending inside
    /// a permanent section. Preserve the original permanent continuation too.
    pub(crate) fn split_work_zone_contacts(
        &mut self,
        warnings: &mut Vec<String>,
    ) -> Result<(), CoreError> {
        let Some(layer) = &self.temporary_lanes else {
            return Ok(());
        };
        let base = &self.lane_sections;
        let mut contacts = Vec::new();
        for (section, end) in spans(layer, self.length) {
            for lane in section.left.iter().chain(&section.right) {
                for (station, enter, links) in [
                    (section.s, true, &lane.predecessors),
                    (end, false, &lane.successors),
                ] {
                    if station <= 0.
                        || station >= self.length
                        || links.permanent.is_empty()
                        || base.binary_search_by(|s| s.s.total_cmp(&station)).is_ok()
                    {
                        continue;
                    }
                    if lane.width_at(&self.id, station - section.s)? <= 1e-8 {
                        return Err(map_error(format!(
                            "Road {}: temporary lane {} links at zero width at s={station}",
                            self.id, lane.id
                        )));
                    }
                    contacts.extend(links.permanent.iter().map(|&permanent| Transition {
                        station,
                        enter,
                        permanent,
                        temporary: lane.id,
                    }));
                }
            }
        }
        if contacts.is_empty() {
            return Ok(());
        }
        let mut cuts = vec![self.length];
        cuts.extend(base.iter().map(|s| s.s));
        cuts.extend(contacts.iter().map(|c| c.station));
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        let mut parts = Vec::new();
        for span in cuts.windows(2) {
            let (start, end) = (span[0], span[1]);
            let idx = base.partition_point(|s| s.s <= start) - 1;
            let section = &base[idx];
            let source_end = base.get(idx + 1).map_or(self.length, |s| s.s);
            parts.push(LaneSection {
                user_data: section.user_data.clone(),
                s: start,
                length: None,
                center: section
                    .center
                    .as_ref()
                    .map(|l| slice::lane(l, section, source_end, start, end))
                    .transpose()?,
                left: selection::group(section, source_end, true, start, end, false)?,
                right: selection::group(section, source_end, false, start, end, false)?,
            });
            if start != section.s {
                warnings.push(format!("Road {}: split the permanent section at s={start} m for declared temporary contacts and added reciprocal lane links.",self.id));
            }
        }
        for c in contacts {
            let next = parts.partition_point(|p| p.s < c.station);
            let part = &mut parts[next - usize::from(c.enter)];
            let lane = part
                .left
                .iter_mut()
                .chain(&mut part.right)
                .find(|l| l.id == c.permanent)
                .ok_or_else(|| {
                    map_error(format!(
                        "Road {}: missing permanent lane {} at work zone s={}",
                        self.id, c.permanent, c.station
                    ))
                })?;
            if lane.width_at(&self.id, c.station - part.s)? <= 1e-8 {
                return Err(map_error(format!(
                    "Road {}: zero-width permanent lane {} at work zone s={}",
                    self.id, c.permanent, c.station
                )));
            }
            let back = if c.enter {
                &mut lane.successors
            } else {
                &mut lane.predecessors
            };
            back.temporary.push(c.temporary);
        }
        self.lane_sections = parts;
        Ok(())
    }
}
