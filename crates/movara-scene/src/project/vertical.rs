//! The editable alignment follows source stations, including through crossings.
//! Junction approaches bind a level interval, not just a single intersection.
use super::*;
use crate::compile::profile;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ProfileGuide {
    pub points: Vec<[f64; 3]>,
    pub levels: Vec<[f64; 2]>,
    pub fixed: [bool; 2],
}

impl SceneTopology {
    /// Split the curve at level contacts for editing. Generating a guide never
    /// writes these extra knots to the source or changes the undo stack.
    pub fn profile_guide(&self, road: &AuthoredRoad) -> Option<ProfileGuide> {
        if road.roundabout || road.junction_id.is_some() || profile::validate(road).is_err() {
            return None;
        }
        let mut levels = Vec::new();
        for arms in self.arms.values() {
            let mut visits = BTreeMap::new();
            for arm in arms.iter().filter(|arm| arm.key.road == road.id) {
                let contact = visits.entry(arm.key.visit).or_insert([0., road.length]);
                contact[usize::from(arm.key.side > 0)] = arm.station;
            }
            levels.extend(visits.into_values());
        }
        levels.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut points = crate::vertical_profile(road);
        for &s in levels.iter().flatten() {
            let i = points.partition_point(|p| p[0] < s);
            if i > 0 && i < points.len() && s - points[i - 1][0] >= 1e-6 && points[i][0] - s >= 1e-6
            {
                points.insert(i, profile::sample(road, s));
            }
        }
        Some(ProfileGuide {
            points,
            levels,
            fixed: [road.predecessor.is_some(), road.successor.is_some()],
        })
    }
}
