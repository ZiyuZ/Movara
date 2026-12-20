//! Choose a sequence of walkable areas and keep exact destinations across closures.
use super::{SurfaceRoute, delta, detour};
use crate::{
    CoreError, Vec2, Vec3,
    road_layout::{map_error, parameter_error},
    simulation::{Pedestrian, SidewalkPosition, WalkExit, WalkRoute, World},
};

impl Pedestrian {
    /// Exact physical destination, when the task specifies a surface point.
    pub fn destination_point(&self) -> Option<Vec3> {
        self.walk
            .journey
            .as_ref()?
            .surfaces
            .last()?
            .as_ref()?
            .points
            .last()
            .copied()
    }
}

struct PointRoute {
    route: WalkRoute,
    line: Vec<Vec3>,
    surfaces: Vec<Option<SurfaceRoute>>,
}
fn distance(line: &[Vec3]) -> f64 {
    line.windows(2)
        .map(|w| delta(w[0].xy(), w[1].xy()).length().hypot(w[1].z - w[0].z))
        .sum()
}

impl World {
    /// Assign a world-space point on a specific sidewalk. Invalid targets
    /// leave the previous task intact. The returned preview includes crossings.
    pub fn set_pedestrian_point(
        &mut self,
        id: u64,
        sidewalk: usize,
        point: Vec2,
    ) -> Result<(WalkRoute, Vec<Vec3>), CoreError> {
        point.validate_finite("destination")?;
        let (index, from) = self.walk_start(id)?;
        let key = self
            .map
            .network
            .sidewalk_keys
            .get(sidewalk)
            .ok_or_else(|| parameter_error("sidewalk", "Unknown sidewalk"))?;
        let (surface, area) = self
            .map
            .network
            .view
            .road_surfaces
            .iter()
            .enumerate()
            .find(|(_, s)| s.key == *key && s.kind == "sidewalk")
            .ok_or_else(|| map_error("Missing sidewalk surface"))?;
        let goal = area
            .ground(point)
            .ok_or_else(|| parameter_error("destination", "Choose a point inside the sidewalk"))?;
        let pose = crate::Pose3 {
            position: goal,
            ..crate::Pose3::planar(point.x, point.y, 0.)
        };
        if self.environment.hazards.iter().any(|h| {
            h.overlaps(
                pose,
                self.pedestrians.walkers[index].footprint(),
                Pedestrian::HEIGHT,
            )
        }) {
            return Err(parameter_error(
                "destination",
                "Destination is blocked by an obstacle",
            ));
        }
        if !area.clear_step(point, point) {
            return Err(parameter_error(
                "destination",
                "Keep at least 0.35 m from the curb",
            ));
        }
        let path = &self.map.sidewalks[sidewalk];
        let to = SidewalkPosition {
            sidewalk,
            s: path.station_at(point),
        };
        let planned = self
            .point_route(
                from,
                self.pedestrians.walkers[index].pose.position,
                to,
                goal,
                surface,
            )?
            .ok_or_else(|| map_error("No walkable path around obstacles"))?;
        self.assign_walk(index, Some(planned.route.clone()), planned.surfaces);
        Ok((planned.route, planned.line))
    }

    fn walk_exit_point(
        &self,
        at: SidewalkPosition,
        exit: WalkExit,
        goal: Vec3,
        landed: bool,
    ) -> Result<Vec3, CoreError> {
        match exit {
            WalkExit::Destination => Ok(goal),
            WalkExit::Join => Ok(self.map.sidewalks[at.sidewalk]
                .walk_pose(at.s, if at.s == 0. { -1. } else { 1. })?
                .position),
            WalkExit::Crosswalk(id) => {
                let path = self.map.pedestrian_crossings[id]
                    .as_ref()
                    .unwrap()
                    .path_from(at.sidewalk);
                Ok(if landed {
                    *path.points.last().unwrap()
                } else {
                    path.points[0]
                })
            }
        }
    }

    // A blocked section need not disconnect the destination. Evaluate each
    // alternative from its own landing, including a return to the same sidewalk.
    fn point_route(
        &self,
        from: SidewalkPosition,
        pos: Vec3,
        to: SidewalkPosition,
        goal: Vec3,
        surface: usize,
    ) -> Result<Option<PointRoute>, CoreError> {
        let mut no_clearance = false;
        let candidate = self.map.walk_graph.search(from, to, |arrival, leg| {
            let start = match arrival {
                None => pos,
                Some((at, exit)) => self.walk_exit_point(at, exit, goal, true)?,
            };
            let end = self.walk_exit_point(
                SidewalkPosition {
                    sidewalk: leg.from.sidewalk,
                    s: leg.to_s,
                },
                leg.exit,
                goal,
                false,
            )?;
            if let WalkExit::Crosswalk(id) = leg.exit {
                let path = self.map.pedestrian_crossings[id]
                    .as_ref()
                    .unwrap()
                    .path_from(leg.from.sidewalk);
                if path
                    .points
                    .windows(2)
                    .any(|w| self.walk_obstructed(w[0], w[1]))
                {
                    return Ok((f64::INFINITY, None));
                }
            }
            let path = &self.map.sidewalks[leg.from.sidewalk];
            let polygon = if leg.exit == WalkExit::Destination {
                Some(surface)
            } else {
                path.surface
            };
            let Some(i) = polygon else {
                return Ok(((leg.to_s - leg.from.s).abs(), None));
            };
            let area = &self.map.network.view.road_surfaces[i];
            let Ok(base) = area.route_across(path, start, end) else {
                no_clearance = true;
                return Ok((f64::INFINITY, None));
            };
            let Some(points) = detour::plan(area, base, &self.environment.hazards) else {
                return Ok((f64::INFINITY, None));
            };
            Ok((
                distance(&points),
                Some(SurfaceRoute {
                    surface: i,
                    points: points.into(),
                    blocked: false,
                    reanchor: true,
                    next: 1,
                }),
            ))
        })?;
        let Some((mut route, surfaces)) = candidate else {
            // Preserve the distinction between disconnected topology, curb
            // clearance and a temporary closure.
            self.pedestrian_route(from, to)?;
            if no_clearance && self.environment.hazards.is_empty() {
                return Err(map_error("No walkable path with enough curb clearance"));
            }
            return Ok(None);
        };
        let mut line = vec![pos];
        for (leg, surface) in route.legs.iter().zip(&surfaces) {
            let Some(surface) = surface else {
                // Imported connectors can provide an explicit line only.
                line.extend(self.walking_line(&[*leg])?);
                continue;
            };
            line.extend_from_slice(&surface.points);
            if let WalkExit::Crosswalk(id) = leg.exit {
                let path = self.map.pedestrian_crossings[id]
                    .as_ref()
                    .unwrap()
                    .path_from(leg.from.sidewalk);
                line.extend_from_slice(&path.points);
            }
        }
        line.dedup();
        route.distance_m = distance(&line);
        Ok(Some(PointRoute {
            route,
            line,
            surfaces,
        }))
    }

    /// Reassess a point destination at the next safe decision (on a
    /// sidewalk or waiting at the curb), never reverse mid-crossing.
    pub(in crate::simulation) fn walk_ready(&self, p: &mut Pedestrian) -> Result<bool, CoreError> {
        let Some(j) = p.walk.journey.as_ref() else {
            return Ok(true);
        };
        let Some(last) = j.surfaces.last().and_then(Option::as_ref) else {
            return Ok(true);
        };
        let obstacle = self.environment.hazards.last().map(|h| h.id);
        if j.arrived || j.obstacle == obstacle {
            return Ok(!j.blocked);
        }
        let from = SidewalkPosition {
            sidewalk: p.sidewalk_index,
            s: p.s_along_path,
        };
        let goal = *last.points.last().unwrap();
        let planned = self.point_route(
            from,
            p.pose.position,
            p.destination().unwrap(),
            goal,
            last.surface,
        )?;
        if let Some(plan) = planned {
            Self::install_walk(p, Some(plan.route), plan.surfaces, obstacle);
            Ok(true)
        } else {
            let journey = p.walk.journey.as_mut().unwrap();
            journey.obstacle = obstacle;
            journey.blocked = true;
            Ok(false)
        }
    }
}
