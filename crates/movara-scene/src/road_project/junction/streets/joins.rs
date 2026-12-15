//! An end-to-end continuation has no crossing movement or signal phase.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct End {
    pub axis: usize,
    pub side: usize, // 0 = start, 1 = end
}
pub(super) struct Join {
    pub a: End,
    pub b: End,
    pub trim: f64,
}
impl Join {
    pub(super) fn new(a: End, b: End, x: f64, y: f64) -> Result<Self, CoreError> {
        let d = y - x
            + if a.side == b.side {
                std::f64::consts::PI
            } else {
                0.
            };
        let angle = d.sin().atan2(d.cos()).abs();
        if angle > 145_f64.to_radians() {
            return Err(invalid(
                "Road ends point back along each other. Open the corner or separate them",
            ));
        }
        let trim = if angle < 1e-6 {
            0.
        } else {
            10. * (angle * 0.5).tan()
        };
        Ok(Self { a, b, trim })
    }
    pub(super) fn build(
        &self,
        ends: &[[usize; 2]],
        roads: &mut Vec<RoadSpec>,
    ) -> Result<(), CoreError> {
        let a = ends[self.a.axis][self.a.side];
        let b = ends[self.b.axis][self.b.side];
        let front = self.a.side == 0;
        let back = self.b.side == 0;
        if self.trim == 0. {
            return link(roads, a, front, b, back);
        }
        let mut p = roads[a].eval_reference_line(if front { 0. } else { roads[a].length })?;
        let mut q = roads[b].eval_reference_line(if back { 0. } else { roads[b].length })?;
        if front {
            p.heading += std::f64::consts::PI;
        }
        if !back {
            q.heading += std::f64::consts::PI;
        }
        let id = format!("bend:{}+{}", roads[a].id, roads[b].id);
        let geometries = tangent_path(&id, p, q)?;
        if geometries
            .iter()
            .any(|g| curvature(*g).abs() >= 1. / (WIDTH + 2.))
        {
            return Err(invalid(
                "Insufficient sidewalk clearance. Move the road ends or widen the bend",
            ));
        }
        let mut bend = crate::straight_street(1, [0., 0.], [10., 0.], false)?;
        bend.id = id;
        bend.name = "Bend".into();
        bend.auto_junctions = false;
        bend.length = geometries.iter().map(|g| g.length).sum();
        bend.geometries = geometries;
        let via = roads.len();
        roads.push(bend);
        link(roads, a, front, via, true)?;
        link(roads, via, false, b, back)
    }
}

fn link(
    roads: &mut [RoadSpec],
    a: usize,
    front: bool,
    b: usize,
    back: bool,
) -> Result<(), CoreError> {
    for (i, start, j, other) in [(a, front, b, back), (b, back, a, front)] {
        let next = RoadLinkTarget {
            element_type: LinkElementType::Road,
            element_id: roads[j].id.clone(),
            contact_point: Some(if other {
                ContactPoint::Start
            } else {
                ContactPoint::End
            }),
        };
        let road = &mut roads[i];
        let slot = if start {
            &mut road.predecessor
        } else {
            &mut road.successor
        };
        if slot.is_some() {
            return Err(invalid("Road endpoint is already connected"));
        }
        *slot = Some(next);
        let section = &mut road.lane_sections[0];
        for lane in section.left.iter_mut().chain(&mut section.right) {
            let dst = if start == other { -lane.id } else { lane.id };
            if start {
                lane.predecessor_id = Some(dst);
            } else {
                lane.successor_id = Some(dst);
            }
        }
    }
    Ok(())
}
