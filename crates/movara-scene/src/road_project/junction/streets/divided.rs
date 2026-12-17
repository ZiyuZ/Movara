//! A divided road participates in the intersection scan once. Its median
//! defines the junction anchor and its two directional members supply lanes.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Axis {
    pub reverse: usize,
    pub half: f64,
    pub heading: f64,
}
pub(super) struct Hit {
    pub at: f64,
    pub median_offset: f64,
    pub station: f64,
    pub other: f64,
    pub xy: [f64; 2],
    pub heading: f64,
}

pub(super) enum Member {
    Forward(Axis),
    Reverse,
    UnpairedGeometry,
}

pub(super) fn axes(
    layout: &RoadLayout,
    roads: &[&RoadSpec],
) -> Result<BTreeMap<usize, Member>, CoreError> {
    let mut result = BTreeMap::new();
    let member = |id: &str| roads.iter().position(|r| r.id == id);
    for group in &layout.divided_roads {
        let (f, r) = match (member(&group.forward), member(&group.reverse)) {
            (Some(f), Some(r)) => (f, r),
            (Some(k), None) | (None, Some(k)) => {
                // An edit may make one member ineligible for intersection.
                // Never create a junction on the remaining direction alone.
                result.insert(k, Member::UnpairedGeometry);
                continue;
            }
            (None, None) => continue,
        };
        let forward = roads[f];
        if !group.median.is_finite()
            || group.median <= 0.
            || f == r
            || result.contains_key(&f)
            || result.contains_key(&r)
            || forward.auto_junctions
            || roads[r].auto_junctions
        {
            return Err(invalid("Invalid divided road membership"));
        }
        result.insert(
            f,
            Member::Forward(Axis {
                reverse: r,
                half: group.median * 0.5,
                heading: forward.geometries[0].hdg,
            }),
        );
        result.insert(r, Member::Reverse);
    }
    Ok(result)
}

impl Axis {
    pub fn crossings(
        &self,
        street: &RoadSpec,
        forward: &RoadSpec,
        roads: &[&RoadSpec],
    ) -> Result<Vec<Hit>, CoreError> {
        let reverse = roads[self.reverse];
        let mut median = forward.clone();
        let (sn, cs) = self.heading.sin_cos();
        for g in &mut median.geometries {
            g.x -= sn * self.half;
            g.y += cs * self.half;
        }
        let mut hits = crossings(street, &median)?;
        // A branch may terminate on the near inner edge, at the median,
        // or on its far edge. Project its endpoint tangent onto the median.
        for (s, sign) in [(0., -1.), (street.length, 1.)] {
            let p = street.eval_reference_line(s)?;
            let origin = median.geometries[0];
            let (x, y) = (p.position.x - origin.x, p.position.y - origin.y);
            let lateral = y * cs - x * sn;
            let angle = p.heading - self.heading;
            if lateral.abs() > self.half + 1e-6 || angle.sin().abs() < 1e-6 {
                continue;
            }
            let delta = -lateral / angle.sin();
            let t = x * cs + y * sn + delta * angle.cos();
            if t <= 0. || t >= median.length {
                continue;
            }
            if let Some(hit) = hits
                .iter_mut()
                .find(|h| (h[0] - s).abs() <= delta.abs() + 0.05)
            {
                hit[0] = s;
            } else if delta * sign > 0. {
                hits.push([s, t]);
            }
        }
        hits.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut result = vec![];
        for [at, station] in hits {
            let approach = street.eval_reference_line(at)?;
            let heading = approach.heading;
            let angle = heading - self.heading;
            if profile::separate(street, forward, at, station, angle)? {
                continue;
            }
            if angle.sin().abs() < 45_f64.to_radians().sin() - 1e-8 {
                return Err(invalid("Cross streets at an angle of at least 45°"));
            }
            let other = reverse.length - station;
            if station <= 0. || station >= forward.length || other <= 0. || other >= reverse.length
            {
                return Err(invalid(
                    "Move the crossing away from the end of the divided road",
                ));
            }
            let p = median.eval_reference_line(station)?;
            let q = reverse.eval_reference_line(other)?;
            if (q.position.x - p.position.x + sn * self.half)
                .hypot(q.position.y - p.position.y - cs * self.half)
                > 0.05
                || (q.position.z - p.position.z).abs() > 1e-5
                || (q.heading - p.heading).cos() > -1. + 1e-6
            {
                return Err(invalid(
                    "Align both carriageways and their elevations at the crossing",
                ));
            }
            // Keep the authored endpoint station for the three-way topology,
            // but measure curb setbacks from the centre of the median.
            let median_offset = (p.position.x - approach.position.x) * heading.cos()
                + (p.position.y - approach.position.y) * heading.sin();
            result.push(Hit {
                at,
                median_offset,
                station,
                other,
                heading,
                xy: [p.position.x, p.position.y],
            });
        }
        Ok(result)
    }
}
