//! Coordinates stay local for editing and simulation. Transform explicitly at
//! the boundary to georeferenced data, never twice during a round trip.
use super::*;
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MapContext {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<RailStation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub junction_groups: Vec<JunctionGroup>,
    pub geo_reference: Option<String>,
    pub offset: Option<MapOffset>,
    pub controllers: Vec<SignalController>,
}
impl MapContext {
    pub fn is_empty(&self) -> bool {
        self.user_data.is_empty()
            && self.stations.is_empty()
            && self.junction_groups.is_empty()
            && self.geo_reference.is_none()
            && self.offset.is_none()
            && self.controllers.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapOffset {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub heading: f64,
}
impl MapOffset {
    pub fn world(self, local: Vec3) -> Vec3 {
        let (s, c) = self.heading.sin_cos();
        Vec3::new(
            self.x + c * local.x - s * local.y,
            self.y + s * local.x + c * local.y,
            self.z + local.z,
        )
    }
    pub fn local(self, world: Vec3) -> Vec3 {
        let (s, c) = self.heading.sin_cos();
        let (x, y) = (world.x - self.x, world.y - self.y);
        Vec3::new(c * x + s * y, c * y - s * x, world.z - self.z)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalController {
    pub id: String,
    pub name: Option<String>,
    pub sequence: Option<u64>,
    pub controls: Vec<SignalTarget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalTarget {
    pub signal_id: String,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerBinding {
    pub id: String,
    pub kind: Option<String>,
    pub sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualJunction {
    pub main_road: String,
    pub start: f64,
    pub end: f64,
    pub orientation: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrossPath {
    pub id: String,
    pub crossing_road: String,
    pub start: CrossPathEnd,
    pub end: CrossPathEnd,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrossPathEnd {
    pub road: String,
    pub links: Vec<CrossPathLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrossPathLink {
    pub station: f64,
    pub from: i32,
    pub to: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JunctionContext {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<SurfaceFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    pub span: Option<VirtualJunction>,
    pub paths: Vec<CrossPath>,
    pub priorities: Vec<[String; 2]>,
    pub controllers: Vec<ControllerBinding>,
}
impl JunctionContext {
    pub fn is_empty(&self) -> bool {
        self.user_data.is_empty()
            && self.surfaces.is_empty()
            && self.span.is_none()
            && self.paths.is_empty()
            && self.priorities.is_empty()
            && self.controllers.is_empty()
    }
}

impl RoadLayout {
    pub(super) fn validate_device_references(&self) -> Result<(), CoreError> {
        use std::collections::BTreeSet;
        let mut groups = BTreeSet::new();
        let junctions = self
            .junctions
            .iter()
            .map(|j| j.id.as_str())
            .collect::<BTreeSet<_>>();
        for g in &self.context.junction_groups {
            let mut members = BTreeSet::new();
            if g.members.is_empty() || !groups.insert(&g.id) {
                return Err(map_error(format!(
                    "empty or duplicate junction group {}",
                    g.id
                )));
            }
            for id in &g.members {
                if !members.insert(id) || !junctions.contains(id.as_str()) {
                    return Err(map_error(format!(
                        "junction group {} has missing or duplicate junction {id}",
                        g.id
                    )));
                }
            }
        }
        let roads = self
            .roads
            .iter()
            .map(|r| (r.id.as_str(), r.length))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut ids = BTreeSet::new();
        for signal in self
            .roads
            .iter()
            .flat_map(|r| &r.signals)
            .flat_map(SignalSpec::faces)
        {
            signal.check_boards()?;
            if let Some(p) = &signal.details.physical {
                let (values, pitch, roll) = match p {
                    SignalPosition::Inertial {
                        x,
                        y,
                        z,
                        hdg,
                        pitch,
                        roll,
                    } => ([*x, *y, *z, *hdg], pitch, roll),
                    SignalPosition::Road {
                        road,
                        s,
                        t,
                        z_offset,
                        h_offset,
                        pitch,
                        roll,
                    } => {
                        if !roads
                            .get(road.as_str())
                            .is_some_and(|length| (0.0..=*length).contains(s))
                        {
                            return Err(map_error(format!(
                                "signal {} has an invalid physical anchor on road {road} at {s} m",
                                signal.id
                            )));
                        }
                        ([*s, *t, *z_offset, *h_offset], pitch, roll)
                    }
                };
                if !values
                    .into_iter()
                    .chain(*pitch)
                    .chain(*roll)
                    .all(f64::is_finite)
                {
                    return Err(map_error(format!(
                        "signal {} needs a finite physical pose",
                        signal.id
                    )));
                }
            }
            if !ids.insert(&signal.id) {
                return Err(map_error(format!("duplicate signal ID {}", signal.id)));
            }
        }
        let objects = self
            .roads
            .iter()
            .flat_map(|r| &r.objects)
            .map(|o| &o.id)
            .collect::<BTreeSet<_>>();
        let check = |target: &SignalTarget, kind: &str, id: &str| {
            if ids.contains(&target.signal_id) {
                Ok(())
            } else {
                Err(map_error(format!(
                    "{kind} {id} references missing signal {}",
                    target.signal_id
                )))
            }
        };
        for s in self
            .roads
            .iter()
            .flat_map(|r| &r.signals)
            .flat_map(SignalSpec::faces)
        {
            let boards = || {
                s.details
                    .boards
                    .iter()
                    .map(|b| &b.links)
                    .chain(s.details.message_boards.iter().map(|b| &b.links))
            };
            for r in s
                .details
                .references
                .iter()
                .chain(boards().flat_map(|b| &b.references))
            {
                let known = match r.element {
                    DeviceKind::Signal => &ids,
                    DeviceKind::Object => &objects,
                };
                if !known.contains(&r.id) {
                    return Err(map_error(format!(
                        "signal {} references missing {:?} {}",
                        s.id, r.element, r.id
                    )));
                }
            }
            for target in s
                .dependencies
                .iter()
                .chain(boards().flat_map(|b| &b.dependencies))
            {
                check(target, "signal", &s.id)?;
            }
        }
        let mut controllers = BTreeSet::new();
        for c in &self.context.controllers {
            if c.controls.is_empty() || !controllers.insert(&c.id) {
                return Err(map_error(format!("empty or duplicate controller {}", c.id)));
            }
            for target in &c.controls {
                check(target, "controller", &c.id)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignalDetails {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boards: Vec<StaticBoard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub message_boards: Vec<MessageBoard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<SignRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physical: Option<SignalPosition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    pub country_revision: Option<String>,
    pub text: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub length: Option<f64>,
    pub pitch: Option<f64>,
    pub roll: Option<f64>,
    pub references: Vec<DeviceReference>,
}
impl SignalDetails {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Object,
    Signal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceReference {
    pub element: DeviceKind,
    pub id: String,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserAttribute {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<SourceRecord>,
    pub code: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JunctionGroup {
    pub id: String,
    pub name: Option<String>,
    pub kind: String,
    pub members: Vec<String>,
}

/// Physical installation independent of the logical station and applicability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SignalPosition {
    Road {
        road: String,
        s: f64,
        t: f64,
        z_offset: f64,
        h_offset: f64,
        pitch: Option<f64>,
        roll: Option<f64>,
    },
    Inertial {
        x: f64,
        y: f64,
        z: f64,
        hdg: f64,
        pitch: Option<f64>,
        roll: Option<f64>,
    },
}
