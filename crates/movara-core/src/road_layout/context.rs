//! Coordinates stay local for editing and simulation. Transform explicitly at
//! the boundary to georeferenced data, never twice during a round trip.
use super::*;
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MapContext {
    pub geo_reference: Option<String>,
    pub offset: Option<MapOffset>,
    pub controllers: Vec<SignalController>,
}
impl MapContext {
    pub fn is_empty(&self) -> bool {
        self.geo_reference.is_none() && self.offset.is_none() && self.controllers.is_empty()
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
    pub span: Option<VirtualJunction>,
    pub paths: Vec<CrossPath>,
    pub priorities: Vec<[String; 2]>,
    pub controllers: Vec<ControllerBinding>,
}
impl JunctionContext {
    pub fn is_empty(&self) -> bool {
        self.span.is_none()
            && self.paths.is_empty()
            && self.priorities.is_empty()
            && self.controllers.is_empty()
    }
}

impl RoadLayout {
    pub(super) fn validate_device_references(&self) -> Result<(), CoreError> {
        use std::collections::BTreeSet;
        let mut ids = BTreeSet::new();
        for signal in self.roads.iter().flat_map(|r| &r.signals) {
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
        for s in self.roads.iter().flat_map(|r| &r.signals) {
            for r in &s.details.references {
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
            for target in &s.dependencies {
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
