//! Attach each crossing to walking paths and compute both directions of travel.
use super::{CoreError, PedestrianCrossing, Vec3, WalkingPath, blend_point};
use crate::network::Crosswalk3D;

pub(in crate::simulation) fn connect_crosswalk(
    crosswalk: &Crosswalk3D,
    sidewalks: &mut [WalkingPath],
    kerbs: usize,
    scenery: &crate::scenery::StaticIndex,
) -> Result<Option<PedestrianCrossing>, CoreError> {
    let refuge = crosswalk.owner == Some(crate::road_layout::CrossingOwner::Refuge);
    let shaped = !crosswalk.centerline.is_empty();
    if !crosswalk.contours.is_empty() && !shaped {
        return Ok(None);
    }
    let (sin, cos) = crosswalk.heading.sin_cos();
    let edge = |sign: f64| {
        Vec3::new(
            crosswalk.center.x + sign * 0.5 * crosswalk.length * cos,
            crosswalk.center.y + sign * 0.5 * crosswalk.length * sin,
            crosswalk.center.z,
        )
    };
    let rectangle = [edge(-1.), edge(1.)];
    let points = if shaped {
        &crosswalk.centerline[..]
    } else {
        &rectangle
    };
    let strip = WalkingPath::new(points)?;
    let endpoints = crosswalk
        .landing_points
        .unwrap_or([points[0], points[points.len() - 1]]);
    let connect = |sign: f64| {
        let edge = endpoints[usize::from(sign > 0.)];
        let mut best = None;
        let landing = crosswalk.landings.map(|pair| pair[usize::from(sign > 0.)]);
        let mut best_distance = if landing.is_some() {
            f64::INFINITY
        } else {
            4.0
        };
        for (sidewalk_index, sidewalk) in sidewalks.iter().enumerate().filter(|(i, path)| {
            if *i >= kerbs {
                return refuge;
            }
            landing.map_or_else(|| path.length() >= 6., |target| *i == target)
        }) {
            for (index, points) in sidewalk.points.windows(2).enumerate() {
                let [a, b] = [points[0], points[1]];
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let length = dx.hypot(dy);
                if length == 0.0 {
                    continue;
                }
                let fraction = (((edge.x - a.x) * (dx / length) + (edge.y - a.y) * (dy / length))
                    / length)
                    .clamp(0.0, 1.0);
                let point = blend_point(a, b, fraction);
                let side =
                    (point.x - crosswalk.center.x) * cos + (point.y - crosswalk.center.y) * sin;
                let distance = (point.x - edge.x).hypot(point.y - edge.y);
                if sidewalk_index >= kerbs {
                    // Only a deliberately aligned endpoint can be a refuge.
                    // Never infer a zebra at an incidental path intersection.
                    let s = sidewalk.stations[index] + fraction * length;
                    let along = (point.x - edge.x) * sin - (point.y - edge.y) * cos;
                    if distance > 1.0
                        || along.abs() > 0.1
                        || (point.z - edge.z).abs() > 0.25
                        || s.min(sidewalk.length() - s) > 0.01
                    {
                        continue;
                    }
                }
                if (shaped || side * sign >= 0.25 * crosswalk.length)
                    && (point.z - edge.z).abs() <= 1.0
                    && distance < best_distance
                {
                    best_distance = distance;
                    let s = sidewalk.stations[index]
                        + fraction * (sidewalk.stations[index + 1] - sidewalk.stations[index]);
                    best = Some((sidewalk_index, s, point));
                }
            }
        }
        best
    };
    let (Some((a, s_a, point_a)), Some((b, s_b, point_b))) = (connect(-1.0), connect(1.0)) else {
        return Ok(None);
    };
    if a == b || (refuge && (a >= kerbs) == (b >= kerbs)) {
        return Ok(None);
    }
    let mut offset = ((crosswalk.width - 0.8) * 0.5).clamp(0., 0.46);
    if refuge {
        // A one-person-wide protected strip. Keep passengers on the
        // middle of it rather than offsetting towards the moving lane.
        let island = &mut sidewalks[a.max(b)];
        island.half_width = 0.4;
        island.offset = 0.;
        // A path continuing straight across a cycle track can have
        // space for one file only on the platform. A normal two-way
        // crossing would land the passenger outside the queue strip.
        let (s, heading) = if a > b {
            (s_a, strip.pose(0., 1.)?.yaw)
        } else {
            (s_b, strip.pose(strip.length(), 1.)?.yaw)
        };
        let lateral = offset * (island.pose(s, 1.)?.yaw - heading).cos().abs();
        if lateral + super::Pedestrian::RADIUS > island.half_width {
            offset = 0.;
        }
    }
    let points = strip.points.iter().copied();
    let mut path = vec![point_a];
    path.extend(points);
    path.push(point_b);
    // Approach connectors share their nearest strip tangent. A projected
    // sidewalk station may be micrometres away from the first painted point.
    let mut headings = vec![];
    for s in &strip.stations {
        headings.push(if shaped {
            strip.pose(*s, 1.)?.yaw
        } else {
            crosswalk.heading
        });
    }
    let ends = [headings[0], headings[headings.len() - 1]];
    headings.insert(0, ends[0]);
    headings.push(ends[1]);
    let directed = |sign: f64, offset: f64| {
        let mut line = path
            .iter()
            .zip(&headings)
            .map(|(p, yaw)| {
                let (sin, cos) = yaw.sin_cos();
                Vec3::new(p.x + sin * offset * sign, p.y - cos * offset * sign, p.z)
            })
            .collect::<Vec<_>>();
        // The graph attaches at a centerline station. Stop the approach
        // on the walking band facing the curb, with room for one body
        // before the paint. Do not double back to the graph node.
        let trim = |landing: Vec3, edge: Vec3, sidewalk: usize, station: f64| {
            let d = (edge.x - landing.x).hypot(edge.y - landing.y);
            let inset = sidewalks[sidewalk]
                .offset_at(station)
                .min((d - super::Pedestrian::RADIUS).max(0.));
            if inset > 0. {
                blend_point(landing, edge, inset / d)
            } else {
                landing
            }
        };
        let last = line.len() - 1;
        line[0] = trim(line[0], line[1], a, s_a);
        line[last] = trim(line[last], line[last - 1], b, s_b);
        if sign < 0. {
            line.reverse();
        }
        crossing_line(line)
    };
    // Never route somebody into a blocked exit on the far side of the
    // road. Where only the middle is clear, use the same alternating
    // single-file rule as on a narrow island. Otherwise leave the paint
    // in the map but omit the impassable connection from the walk graph.
    let directed = loop {
        let paths = [directed(1., offset)?, directed(-1., offset)?];
        if paths.iter().all(|p| {
            p.points.windows(2).all(|q| {
                !scenery.walk_blocked(
                    q[0],
                    q[1],
                    super::Pedestrian::RADIUS,
                    super::Pedestrian::HEIGHT,
                )
            })
        }) {
            break paths;
        }
        if offset == 0. {
            return Ok(None);
        }
        offset = 0.;
    };
    Ok(Some(PedestrianCrossing {
        sidewalks: [(a, s_a), (b, s_b)],
        directed,
        path: crossing_line(path)?,
        headings: ends,
        half_width: crosswalk.width * 0.5,
        offset,
        group: crosswalk.signal_group,
        junction_id: crosswalk.signal_junction_id,
    }))
}

fn crossing_line(mut line: Vec<Vec3>) -> Result<WalkingPath, CoreError> {
    line.dedup_by(|a, b| (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) < 1e-7);
    WalkingPath::new(&line)
}

impl WalkingPath {
    // Reserve one body length along the directed route, including the step
    // from a waiting position on the sidewalk to the crossing's offset line.
    pub(super) fn enters_departure(&self, curb: Vec3, progress: f64, from: Vec3, to: Vec3) -> bool {
        use crate::simulation::{Pedestrian, walk_area::projection};
        let diameter = 2. * Pedestrian::RADIUS;
        let (mut before, mut after) = (f64::INFINITY, f64::INFINITY);
        let mut a = curb;
        for (i, &s) in self.stations.iter().enumerate() {
            if s < progress {
                continue;
            }
            let b = if s > diameter {
                let start = self.stations[i - 1];
                blend_point(
                    self.points[i - 1],
                    self.points[i],
                    (diameter - start) / (s - start),
                )
            } else {
                self.points[i]
            };
            before = before.min(projection(from.xy(), a.xy(), b.xy()).1);
            after = after.min(projection(to.xy(), a.xy(), b.xy()).1);
            if s >= diameter {
                break;
            }
            a = b;
        }
        // A walker already in the reserved space must be able to leave it.
        after < diameter * diameter && after < before
    }
}
