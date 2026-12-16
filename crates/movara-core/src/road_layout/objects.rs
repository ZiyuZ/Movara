//! Object-local shapes retain their own identifiers. Only road coordinates
//! change their origin when an imported road is divided into shorter pieces.
use super::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ObjectDetails {
    pub user_data: Vec<UserAttribute>,
    pub subtype: Option<String>,
    pub orientation: Option<String>,
    pub valid_length: Option<f64>,
    pub dynamic: Option<bool>,
    pub pitch: Option<f64>,
    pub roll: Option<f64>,
    pub perpendicular: Option<bool>,
    pub repeats: Vec<ObjectRepeat>,
    pub materials: Vec<ObjectMaterial>,
    pub validity: Vec<(i32, i32)>,
    pub parking: Option<ParkingSpace>,
    pub markings: Vec<ObjectMarking>,
    pub borders: Vec<ObjectBorder>,
    pub surface: Option<ObjectSurface>,
    pub skeleton: Vec<ObjectPolyline>,
}

impl ObjectDetails {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRepeat {
    pub s: f64,
    pub length: f64,
    /// Zero denotes a continuous strip, not a degenerate step.
    pub distance: f64,
    pub t: [f64; 2],
    pub height: [f64; 2],
    pub z_offset: [f64; 2],
    pub width: [Option<f64>; 2],
    pub object_length: [Option<f64>; 2],
    pub radius: [Option<f64>; 2],
    pub detached: Option<bool>,
    pub lateral_coefficients: [Option<f64>; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectMaterial {
    pub surface: Option<String>,
    pub friction: Option<f64>,
    pub roughness: Option<f64>,
    pub road_mark_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParkingSpace {
    pub access: String,
    pub restrictions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectOutline {
    pub id: Option<u64>,
    pub fill_type: Option<String>,
    pub outer: Option<bool>,
    pub closed: Option<bool>,
    pub lane_type: Option<String>,
    pub points: Vec<OutlinePoint>,
    pub markings: Vec<ObjectMarking>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectMarking {
    pub side: Option<String>,
    pub weight: Option<String>,
    pub width: Option<f64>,
    pub color: String,
    pub z_offset: Option<f64>,
    pub space_length: f64,
    pub line_length: f64,
    pub start_offset: f64,
    pub stop_offset: f64,
    pub corners: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectBorder {
    pub width: f64,
    pub kind: String,
    pub outline_id: u64,
    pub complete: Option<bool>,
    pub corners: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectSurface {
    pub file: Option<String>,
    pub hide_road_surface: Option<bool>,
    pub z_scale: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectPolyline {
    pub id: Option<u64>,
    pub vertices: Vec<ObjectVertex>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectVertex {
    pub id: Option<u64>,
    pub radius: Option<f64>,
    pub intersection: Option<bool>,
    pub position: VertexPosition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VertexPosition {
    Road {
        s: Option<f64>,
        t: Option<f64>,
        dz: Option<f64>,
    },
    Local {
        u: Option<f64>,
        v: Option<f64>,
        z: Option<f64>,
    },
}

impl OutlinePoint {
    pub fn id(&self) -> Option<u64> {
        match self {
            Self::Local { id, .. } | Self::Road { id, .. } | Self::CurveLocal { id, .. } => *id,
        }
    }
}

impl RoadObjectSpec {
    pub fn has_independent_placement(&self) -> bool {
        self.crossing_owner.is_none()
            && self.radius.is_none()
            && self.outlines.is_empty()
            && self.details.repeats.is_empty()
            && self.details.skeleton.is_empty()
    }

    pub fn rebase_road_positions(&mut self, start: f64) {
        for repeat in &mut self.details.repeats {
            repeat.s -= start;
        }
        for vertex in self
            .details
            .skeleton
            .iter_mut()
            .flat_map(|p| &mut p.vertices)
        {
            if let VertexPosition::Road { s: Some(s), .. } = &mut vertex.position {
                *s -= start;
            }
        }
        for point in self.outlines.iter_mut().flat_map(|p| &mut p.points) {
            if let OutlinePoint::Road { s, .. } = point {
                *s -= start;
            }
        }
    }

    /// Span of the source attachments, including gaps between repeat records.
    pub fn attachment_span(&self) -> (f64, f64) {
        let half = self.radius.unwrap_or(
            (self.length * self.hdg.cos().abs() + self.width * self.hdg.sin().abs()) * 0.5,
        );
        let mut lo = self.s - half;
        let mut hi = self.s + half.max(self.details.valid_length.unwrap_or(0.));
        let mut include = |s: f64| {
            lo = lo.min(s);
            hi = hi.max(s);
        };
        for r in &self.details.repeats {
            include(r.s);
            include(r.s + r.length);
        }
        for v in self.details.skeleton.iter().flat_map(|p| &p.vertices) {
            if let VertexPosition::Road { s: Some(s), .. } = v.position {
                include(s);
            }
        }
        for v in self.outlines.iter().flat_map(|p| &p.points) {
            if let OutlinePoint::Road { s, .. } = v {
                include(*s);
            }
        }
        (lo, hi)
    }

    pub(super) fn validate_details(&self, road: &RoadSpec) -> Result<(), CoreError> {
        let invalid =
            |reason: &str| map_error(format!("Road {} object {}: {reason}", road.id, self.id));
        let nonnegative = |n: f64| n.is_finite() && n >= 0.;
        for r in &self.details.repeats {
            if ![r.s, r.length, r.distance]
                .into_iter()
                .chain(r.height)
                .chain(
                    r.width
                        .into_iter()
                        .chain(r.object_length)
                        .chain(r.radius)
                        .flatten(),
                )
                .all(nonnegative)
                || r.s + r.length > road.length + STATION_TOLERANCE
                || !r
                    .t
                    .into_iter()
                    .chain(r.z_offset)
                    .chain(r.lateral_coefficients.into_iter().flatten())
                    .all(f64::is_finite)
            {
                return Err(invalid("invalid repeat range or dimensions"));
            }
        }
        if self.details.valid_length.is_some_and(|v| !nonnegative(v))
            || self.details.materials.iter().any(|m| {
                ![m.friction, m.roughness]
                    .into_iter()
                    .flatten()
                    .all(nonnegative)
            })
        {
            return Err(invalid("invalid valid length or material"));
        }
        let mut outlines = BTreeSet::new();
        let mut corners = BTreeSet::new();
        for outline in &self.outlines {
            if outline.id.is_some_and(|id| !outlines.insert(id)) {
                return Err(invalid("duplicate outline ID"));
            }
            let mut local = BTreeSet::new();
            for id in outline.points.iter().filter_map(OutlinePoint::id) {
                if !local.insert(id) {
                    return Err(invalid("duplicate corner ID"));
                }
                corners.insert(id);
            }
            if outline
                .markings
                .iter()
                .flat_map(|m| &m.corners)
                .any(|id| !local.contains(id))
            {
                return Err(invalid("outline marking references a missing corner"));
            }
        }
        if self
            .details
            .markings
            .iter()
            .flat_map(|m| &m.corners)
            .any(|id| !corners.contains(id))
        {
            return Err(invalid("object marking references a missing corner"));
        }
        for b in &self.details.borders {
            let Some(outline) = self.outlines.iter().find(|o| o.id == Some(b.outline_id)) else {
                return Err(invalid("border references a missing outline"));
            };
            if b.corners
                .iter()
                .any(|id| !outline.points.iter().any(|p| p.id() == Some(*id)))
            {
                return Err(invalid("border references a missing corner"));
            }
        }
        Ok(())
    }
}
