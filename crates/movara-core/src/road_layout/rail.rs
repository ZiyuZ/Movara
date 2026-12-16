//! Static railroad topology. A switch partner is a switch ID, while a track
//! or platform segment always references a road, including after projection.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Railroad {
    pub switches: Vec<TrackSwitch>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackSwitch {
    pub id: String,
    pub name: String,
    pub position: SwitchPosition,
    pub main: TrackContact,
    pub side: TrackContact,
    pub partner: Option<SwitchPartner>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchPosition {
    Dynamic,
    Straight,
    Turn,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackContact {
    pub road: String,
    pub s: f64,
    pub forward: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchPartner {
    pub id: String,
    pub name: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailStation {
    pub id: String,
    pub name: String,
    pub size: Option<StationSize>,
    pub platforms: Vec<Platform>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationSize {
    Small,
    Medium,
    Large,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Platform {
    pub id: String,
    pub name: Option<String>,
    pub segments: Vec<PlatformSegment>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformSegment {
    pub road: String,
    pub start: f64,
    pub end: f64,
    pub left: bool,
}

impl RoadLayout {
    pub(super) fn validate_railroad(&self) -> Result<(), CoreError> {
        if self.context.stations.is_empty() && self.roads.iter().all(|r| r.railroad.is_none()) {
            return Ok(());
        }
        let roads = self
            .roads
            .iter()
            .map(|r| (r.id.as_str(), r.length))
            .collect::<BTreeMap<_, _>>();
        let valid = |id: &str, s: f64| {
            roads
                .get(id)
                .is_some_and(|length| s >= 0. && s <= length + STATION_TOLERANCE)
        };
        let mut switches = BTreeMap::new();
        for r in &self.roads {
            let Some(rail) = &r.railroad else { continue };
            for sw in &rail.switches {
                if switches.insert(&sw.id, sw).is_some() {
                    return Err(map_error(format!("Duplicate railroad switch {}", sw.id)));
                }
                for point in [&sw.main, &sw.side] {
                    if !valid(&point.road, point.s) {
                        return Err(map_error(format!(
                            "Switch {} references invalid track {} at s={} m",
                            sw.id, point.road, point.s
                        )));
                    }
                }
            }
        }
        for sw in switches.values() {
            if let Some(p) = &sw.partner {
                let other = switches.get(&p.id).ok_or_else(|| {
                    map_error(format!(
                        "Switch {} references missing partner {}",
                        sw.id, p.id
                    ))
                })?;
                if p.id == sw.id
                    || other.side.road != sw.side.road
                    || other.partner.as_ref().is_some_and(|back| back.id != sw.id)
                {
                    return Err(map_error(format!(
                        "Switch {} and partner {} must share a side track and have consistent partner IDs",
                        sw.id, p.id
                    )));
                }
            }
        }
        let mut stations = BTreeSet::new();
        for st in &self.context.stations {
            if st.platforms.is_empty() || !stations.insert(&st.id) {
                return Err(map_error(format!("Empty or duplicate station {}", st.id)));
            }
            let mut platforms = BTreeSet::new();
            for p in &st.platforms {
                if p.segments.is_empty() || !platforms.insert(&p.id) {
                    return Err(map_error(format!(
                        "Station {} has an empty or duplicate platform {}",
                        st.id, p.id
                    )));
                }
                for seg in &p.segments {
                    if !valid(&seg.road, seg.start)
                        || !valid(&seg.road, seg.end)
                        || seg.start >= seg.end
                    {
                        return Err(map_error(format!(
                            "Station {} platform {} references invalid road {} interval {}–{} m",
                            st.id, p.id, seg.road, seg.start, seg.end
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}
