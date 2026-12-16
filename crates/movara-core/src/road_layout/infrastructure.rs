//! Stationed structures and references. A reference extends the applicability
//! of an object onto another road, without adding a second physical object.
use super::*;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Infrastructure {
    pub references: Vec<ObjectReference>,
    pub structures: Vec<RoadStructure>,
    pub surfaces: Vec<SurfaceFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectReference {
    pub id: String,
    pub s: f64,
    pub t: f64,
    pub z_offset: Option<f64>,
    pub valid_length: Option<f64>,
    pub orientation: String,
    pub validity: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadStructure {
    pub id: String,
    pub name: Option<String>,
    pub s: f64,
    pub length: f64,
    pub kind: StructureKind,
    pub validity: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StructureKind {
    Bridge {
        material: String,
    },
    Tunnel {
        class: String,
        lighting: Option<f64>,
        daylight: Option<f64>,
    },
}

/// OpenCRG reference only. Loading external resources is a host decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceFile {
    pub file: String,
    pub start: f64,
    pub end: f64,
    pub orientation: String,
    pub mode: String,
    pub purpose: Option<String>,
    pub s_offset: Option<f64>,
    pub t_offset: Option<f64>,
    pub x_offset: Option<f64>,
    pub y_offset: Option<f64>,
    pub z_offset: Option<f64>,
    pub z_scale: Option<f64>,
    pub h_offset: Option<f64>,
}
impl SurfaceFile {
    fn validate(&self, owner: &str, limit: Option<f64>) -> Result<(), CoreError> {
        if self.file.trim().is_empty()
            || !self.start.is_finite()
            || !self.end.is_finite()
            || self.start < 0.
            || self.end < self.start
            || limit.is_some_and(|l| self.end > l + 1e-6)
            || !matches!(self.orientation.as_str(), "same" | "opposite")
            || !matches!(
                self.mode.as_str(),
                "attached" | "attached0" | "genuine" | "global"
            )
            || !matches!(
                self.purpose.as_deref(),
                None | Some("elevation" | "friction")
            )
            || [
                self.s_offset,
                self.t_offset,
                self.x_offset,
                self.y_offset,
                self.z_offset,
                self.z_scale,
                self.h_offset,
            ]
            .into_iter()
            .flatten()
            .any(|v| !v.is_finite())
        {
            return Err(map_error(format!(
                "{owner}: invalid OpenCRG reference {} at {}..{} m",
                self.file, self.start, self.end
            )));
        }
        Ok(())
    }
}
impl Infrastructure {
    pub fn is_empty(&self) -> bool {
        self.references.is_empty() && self.structures.is_empty() && self.surfaces.is_empty()
    }
    pub fn intersects(&self, a: f64, b: f64) -> bool {
        let overlaps = |s: f64, end: f64| end > a && s < b;
        self.references
            .iter()
            .any(|r| overlaps(r.s, r.s + r.valid_length.unwrap_or(0.)))
            || self
                .structures
                .iter()
                .any(|r| overlaps(r.s, r.s + r.length))
            || self.surfaces.iter().any(|r| overlaps(r.start, r.end))
    }
    /// Called only after checking that no span straddles a cut.
    pub fn retain_segment(&mut self, start: f64, end: f64, last: bool) {
        let keep = |s: f64| s >= start && (s < end || (last && s <= end));
        self.references.retain_mut(|r| {
            let retained = keep(r.s);
            r.s -= start;
            retained
        });
        self.structures.retain_mut(|r| {
            let retained = keep(r.s);
            r.s -= start;
            retained
        });
        self.surfaces.retain_mut(|r| {
            let retained = keep(r.start);
            r.start -= start;
            r.end -= start;
            retained
        });
    }
}
impl RoadLayout {
    pub(super) fn validate_infrastructure(&self) -> Result<(), CoreError> {
        let mut ids = std::collections::BTreeMap::new();
        for o in self.roads.iter().flat_map(|r| &r.objects) {
            *ids.entry(&o.id).or_insert(0usize) += 1;
        }
        for road in &self.roads {
            let data = &road.infrastructure;
            let range = |s: f64, len: f64, validity: &[(i32, i32)]| {
                s >= 0.
                    && len >= 0.
                    && s + len <= road.length + 1e-6
                    && validity.iter().all(|(from, to)| from <= to)
            };
            for r in &data.references {
                if ids.get(&r.id) != Some(&1) {
                    return Err(map_error(format!(
                        "Road {}: missing or ambiguous object reference {}",
                        road.id, r.id
                    )));
                }
                if !range(r.s, r.valid_length.unwrap_or(0.), &r.validity)
                    || !r.t.is_finite()
                    || r.z_offset.is_some_and(|v| !v.is_finite())
                    || !matches!(r.orientation.as_str(), "+" | "-" | "none")
                {
                    return Err(map_error(format!(
                        "Road {}: invalid object reference {} at {} m",
                        road.id, r.id, r.s
                    )));
                }
            }
            for r in &data.structures {
                let valid = match &r.kind {
                    StructureKind::Bridge { material } => {
                        matches!(material.as_str(), "concrete" | "steel" | "brick" | "wood")
                    }
                    StructureKind::Tunnel {
                        class,
                        lighting,
                        daylight,
                    } => {
                        matches!(class.as_str(), "standard" | "underpass")
                            && [*lighting, *daylight]
                                .into_iter()
                                .flatten()
                                .all(|v| (0.0..=1.).contains(&v))
                    }
                };
                if !valid || r.id.trim().is_empty() || !range(r.s, r.length, &r.validity) {
                    return Err(map_error(format!(
                        "Road {}: invalid structure {} at {}..{} m",
                        road.id,
                        r.id,
                        r.s,
                        r.s + r.length
                    )));
                }
            }
            for s in &data.surfaces {
                s.validate(&format!("Road {}", road.id), Some(road.length))?;
            }
        }
        for j in &self.junctions {
            for s in &j.context.surfaces {
                s.validate(&format!("Junction {}", j.id), None)?;
            }
        }
        Ok(())
    }
}
