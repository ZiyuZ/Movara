//! Choose a common sight point for the renderer and the driver's perception.
//! A stop-line binding does not place the lamp at the foot of the near pole.
use super::{
    Crosswalk3D, NetworkView, RoadSurface, SignalMarker3D,
    walk::{delta, projection},
};
use crate::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Indices refer to the immutable NetworkView arrays. Keep the two
/// crosswalk ends separate even if they belong to one signal group.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StreetPosts {
    pub roadside: BTreeMap<usize, Vec3>,
    pub cycle: BTreeMap<usize, Vec3>,
    pub crossings: BTreeMap<usize, [Option<Vec3>; 2]>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SignalMast {
    /// On the kerb, or at road level below a suspended beam.
    pub position: Vec3,
    pub head_height: f64,
    /// Distance above the reference point to the soffit. Zero for a pole.
    pub suspension: f64,
    /// Near-side beam for a distant main bank or an obstruction by a low deck.
    /// Both banks use the original lane bindings and phase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub repeater: Option<Vec3>,
    /// Compact repeaters on the two channelizing islands flanking an approach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub island_posts: Option<[Vec3; 2]>,
}

impl SignalMarker3D {
    /// Project a lane centre normally onto the beam. Approach stations and
    /// OpenDRIVE coordinates are left untouched, even on a skew intersection.
    pub(crate) fn overhead_head(&self, index: usize) -> Option<Vec3> {
        self.head_on(index, self.mast?.position)
    }

    pub(crate) fn repeater_head(&self, index: usize) -> Option<Vec3> {
        self.head_on(index, self.mast?.repeater?)
    }

    fn head_on(&self, index: usize, base: Vec3) -> Option<Vec3> {
        let lamp = self.approach_lanes.iter().find(|l| l.lane_index == index)?;
        let axis = forward(self.heading);
        let mut origin = lamp.position;
        if self.mast?.island_posts.is_some() {
            let lanes = &self.approach_lanes;
            let offset = if lamp.left_turn_only {
                -0.37
            } else if lanes.iter().any(|l| l.left_turn_only) {
                0.37
            } else {
                0.
            };
            origin.x = lanes.iter().map(|l| l.position.x).sum::<f64>() / lanes.len() as f64
                + axis.y * offset;
            origin.y = lanes.iter().map(|l| l.position.y).sum::<f64>() / lanes.len() as f64
                - axis.x * offset;
        }
        let d = delta(base.xy(), origin.xy()).dot(axis);
        Some(Vec3::new(
            origin.x + axis.x * d,
            origin.y + axis.y * d,
            base.z + self.mast?.head_height,
        ))
    }
}

fn forward(heading: f64) -> Vec2 {
    let (s, c) = heading.sin_cos();
    Vec2::new(c, s)
}

struct Strip<'a> {
    surface: &'a RoadSurface,
    min: Vec2,
    max: Vec2,
    top: f64,
    sidewalk: bool,
}

impl<'a> Strip<'a> {
    fn new(surface: &'a RoadSurface) -> Option<Self> {
        let sidewalk = surface.kind == "sidewalk";
        if surface.key.opposite
            || !(sidewalk
                || matches!(
                    surface.kind.as_str(),
                    "driving" | "biking" | "bicycle" | "taper"
                ))
        {
            return None;
        }
        let mut min = surface.inner_boundary.first()?.xy();
        let mut max = min;
        let mut top = f64::NEG_INFINITY;
        for p in surface.inner_boundary.iter().chain(&surface.outer_boundary) {
            top = top.max(p.z);
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        }
        Some(Self {
            surface,
            min,
            max,
            top,
            sidewalk,
        })
    }

    fn near(&self, p: Vec3, margin: f64) -> bool {
        p.x >= self.min.x - margin
            && p.y >= self.min.y - margin
            && p.x <= self.max.x + margin
            && p.y <= self.max.y + margin
    }

    fn blocks(&self, p: Vec3, margin: f64) -> bool {
        if self.sidewalk || !self.near(p, margin) {
            return false;
        }
        if self
            .surface
            .ground(p.xy())
            .is_some_and(|q| (q.z - p.z).abs() < 2.)
        {
            return true;
        }
        let inner = &self.surface.inner_boundary;
        let outer = &self.surface.outer_boundary;
        let close = |a: Vec3, b: Vec3| {
            let (t, d) = projection(p.xy(), a.xy(), b.xy());
            d < margin * margin && (p.z - a.z - (b.z - a.z) * t).abs() < 2.
        };
        [inner, outer]
            .iter()
            .any(|line| line.windows(2).any(|w| close(w[0], w[1])))
            || [
                inner.first().zip(outer.first()),
                inner.last().zip(outer.last()),
            ]
            .into_iter()
            .flatten()
            .any(|(&a, &b)| close(a, b))
    }

    fn curb(&self, i: usize) -> Vec3 {
        let a = self.surface.inner_boundary[i];
        let b = self.surface.outer_boundary[i];
        let v = delta(b.xy(), a.xy());
        let width = v.length();
        // On a narrow footway put the foundation on the outer verge
        // if necessary. A pedestrian and a signal head's support must
        // fit side by side even on a single-file strip.
        let setback = if self.sidewalk && width < 2.25 {
            (width * 0.5 + 0.60).max(width - 0.16)
        } else {
            0.55
        };
        let scale = setback / width.max(0.001);
        let edge = if self.sidewalk { a } else { b };
        Vec3::new(
            edge.x + v.x * scale,
            edge.y + v.y * scale,
            edge.z + (b.z - a.z) * scale,
        )
    }
}

/// Keep the pole out of the crossing itself and the landing where
/// pedestrians line up before starting to cross.
fn on_landing(p: Vec3, crosswalks: &[Crosswalk3D]) -> bool {
    crosswalks.iter().any(|c| {
        let d = delta(p.xy(), c.center.xy());
        if d.length_squared() > (c.length * 0.5 + c.width + 3.).powi(2)
            || (c.center.z - p.z).abs() > 2.
        {
            return false;
        }
        let dir = forward(c.heading);
        let side = Vec2::new(-dir.y, dir.x);
        (d.dot(dir).abs() < c.length * 0.5 + 1.45 && d.dot(side).abs() < c.width * 0.5 + 0.4)
            || c.landing_points.is_some_and(|ends| {
                ends.into_iter()
                    .any(|q| delta(p.xy(), q.xy()).length_squared() < 0.9 * 0.9)
            })
            || c.contains_xy(p.xy())
    })
}

fn find_pole(
    strips: &[Strip<'_>],
    crossings: &[Crosswalk3D],
    taken: &[Vec3],
    target: Vec3,
    axis: Option<Vec2>,
) -> Option<Vec3> {
    let mut candidates = Vec::new();
    for strip in strips {
        if !strip.near(target, 13.)
            || (!strip.sidewalk && (axis.is_none() || strip.surface.is_junction_lane))
        {
            continue;
        }
        let mut a = strip.curb(0);
        for i in 1..strip.surface.inner_boundary.len() {
            let start = a;
            let b = strip.curb(i);
            a = b;
            let d = delta(b.xy(), start.xy());
            let length = d.length();
            if length < 0.001 || axis.is_some_and(|v| d.dot(v).abs() < 0.75 * length) {
                continue;
            }
            let (t, dist) = projection(target.xy(), start.xy(), b.xy());
            if dist > 144. {
                continue;
            }
            for shift in [0., 0.95, -0.95, 2.1, -2.1, 3.6, -3.6, 5.1, -5.1] {
                let u = t + shift / length;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let mut p = Vec3::new(
                    start.x + u * d.x,
                    start.y + u * d.y,
                    start.z + u * (b.z - start.z),
                );
                if (p.z - target.z).abs() > 2. {
                    continue;
                }
                let score = delta(p.xy(), target.xy()).length_squared()
                    + (p.z - target.z).powi(2)
                    + if strip.sidewalk { 0. } else { 64. };
                if strip.sidewalk {
                    p.z += 0.13;
                }
                candidates.push((score, p));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    candidates.into_iter().map(|(_, p)| p).find(|p| {
        !taken
            .iter()
            .any(|q| delta(p.xy(), q.xy()).length_squared() + (p.z - q.z).powi(2) < 0.64)
            && !on_landing(*p, crossings)
            && !strips.iter().any(|r| r.blocks(*p, 0.46))
    })
}

/// Test the sight line from an approaching car to the upper lens. Allow
/// for the girder, bearing and pier cap underneath the sampled road surface.
/// A second cantilever must itself fit below any ramps at the near kerb.
fn repeater_site(
    m: &SignalMarker3D,
    mast: SignalMast,
    strips: &[Strip<'_>],
    crossings: &[Crosswalk3D],
    taken: &[Vec3],
) -> Option<Vec3> {
    let axis = forward(m.heading);
    let span = delta(mast.position.xy(), m.position.xy()).dot(axis);
    if mast.suspension > 0. || span < 24. {
        return None;
    }
    let decks: Vec<_> = strips
        .iter()
        .filter(|r| r.top > m.position.z + 3.5 && !r.sidewalk && r.near(m.position, span + 20.))
        .collect();
    // Leave approximately 60 m of approach visible within the standard
    // driver's 120 m range. At 60 km/h that allows one second to react
    // and a 3.3 m/s² stop. Always check the actual near-side support.
    let distant = span > 60.;
    let overhead = |p: Vec3, limit: f64| {
        decks.iter().any(|r| {
            r.near(p, 0.)
                && r.surface
                    .ground(p.xy())
                    .is_some_and(|v| v.z > p.z + 3.5 && v.z < limit)
        })
    };
    let hidden = !decks.is_empty()
        && m.approach_lanes.iter().any(|lane| {
            let p = lane.position;
            let distance = delta(mast.position.xy(), p.xy()).dot(axis);
            let eye = p.z + 1.3;
            let lens = mast.position.z + mast.head_height + 0.45;
            (0..distance.ceil() as i32).step_by(2).any(|d| {
                let d = d as f64;
                let height = eye + (lens - eye) * ((80. + d) / (80. + distance));
                overhead(
                    Vec3::new(p.x + axis.x * d, p.y + axis.y * d, p.z),
                    height + 2.65,
                )
            })
        });
    if !distant && !hidden {
        return None;
    }
    let across = Vec2::new(axis.y, -axis.x);
    for setback in [1.5, 4., 7., 10.] {
        let target = Vec3::new(
            m.position.x - axis.x * setback,
            m.position.y - axis.y * setback,
            m.position.z,
        );
        let Some(p) = find_pole(strips, crossings, taken, target, Some(axis)) else {
            continue;
        };
        let along = delta(p.xy(), m.position.xy()).dot(axis);
        if !(-12.0..=0.5).contains(&along) {
            continue;
        }
        let far_edge = m
            .approach_lanes
            .iter()
            .map(|lane| delta(p.xy(), lane.position.xy()).dot(across))
            .fold(0.0, f64::max);
        if far_edge < 2.0 || far_edge > 30.0 {
            continue;
        }
        let clear = (0..=far_edge.ceil() as i32).all(|i| {
            let x = i as f64;
            !overhead(
                Vec3::new(p.x - across.x * x, p.y - across.y * x, p.z),
                p.z + 9.2,
            )
        });
        if clear {
            return Some(p);
        }
    }
    None
}

impl NetworkView {
    pub(super) fn place_signal_masts(&mut self) {
        let needs_beam = |m: &SignalMarker3D| {
            m.dynamic
                && m.signal_group.is_some()
                && !m.stop_line
                && m.z_offset.abs() < 1e-6
                && m.approach_lanes.len() >= 2
        };
        if self.signals.is_empty()
            && self
                .crosswalks
                .iter()
                .all(|c| c.signal_junction_id.is_none())
        {
            return;
        }
        let strips: Vec<_> = self.road_surfaces.iter().filter_map(Strip::new).collect();
        let mut taken = Vec::new();
        for i in 0..self.signals.len() {
            let m = &self.signals[i];
            if !needs_beam(m) {
                continue;
            }
            let Some(center) = m.junction_id.and_then(|id| self.junction_centers.get(&id)) else {
                continue;
            };
            let axis = forward(m.heading);
            let along = |p: Vec3| delta(p.xy(), m.position.xy()).dot(axis);
            let reach = along(*center);
            if !(3. ..=80.).contains(&reach) {
                continue;
            }
            let at = |d: f64| {
                Vec3::new(
                    m.position.x + axis.x * d,
                    m.position.y + axis.y * d,
                    m.position.z,
                )
            };
            // Under a crossing viaduct, suspend from the deck rather than
            // placing a post on a narrow refuge. Only use a deck crossing
            // the approach transversely and high enough for the full beam.
            let decks: Vec<_> = strips
                .iter()
                .filter(|r| r.surface.kind == "driving" && r.near(*center, 15.))
                .filter(|r| {
                    let line = &r.surface.inner_boundary;
                    let tangent = delta(line[line.len() - 1].xy(), line[0].xy());
                    tangent.dot(axis).abs() < 0.52 * tangent.length()
                })
                .collect();
            let across = Vec2::new(axis.y, -axis.x);
            let (mut start, mut end) = (f64::INFINITY, f64::NEG_INFINITY);
            for lane in &m.approach_lanes {
                let x = delta(lane.position.xy(), m.position.xy()).dot(across);
                start = start.min(x - 0.28);
                end = end.max(x + 1.87);
            }
            // The centre of a split or skew viaduct may be an open slot.
            // Slide the beam along the approach, far enough to pass one
            // lane and the median. Keep the whole bank under one deck.
            let shifts = (1..=8).flat_map(|i| [i as f64, -(i as f64)]);
            let cover = std::iter::once(0.)
                .chain(shifts)
                .filter(|&shift| shift.abs() < reach * 0.5)
                .find_map(|shift| {
                    let site = at(reach + shift);
                    let mut height = None;
                    let count = (end - start - 1.).ceil().max(1.) as usize * 2;
                    for i in 0..=count {
                        let x = start + 0.5 + (end - start - 1.) * i as f64 / count as f64;
                        let p = Vec2::new(site.x + across.x * x, site.y + across.y * x);
                        let z = decks
                            .iter()
                            .filter_map(|r| r.surface.ground(p))
                            .map(|q| q.z - site.z)
                            .filter(|z| (9.0..18.).contains(z))
                            .min_by(f64::total_cmp)?;
                        if (z - *height.get_or_insert(z)).abs() > 0.2 {
                            return None;
                        }
                    }
                    Some((site, height? - 0.85))
                });
            let (position, suspension) = if let Some(site) = cover {
                site
            } else {
                let opposite = self.signals.iter().find(|o| {
                    o.dynamic
                        && o.junction_id == m.junction_id
                        && (o.heading - m.heading).cos() < -0.94
                });
                let span = opposite.map_or(2. * reach, |o| along(o.position));
                let far = reach.max(span - 4.9);
                let mut target = at(far);
                if let Some(o) = opposite {
                    target.z = o.position.z - o.z_offset;
                }
                // A T junction can end at a transverse kerb.
                let find =
                    |at, direction| find_pole(&strips, &self.crosswalks, &taken, at, direction);
                let site = find(target, Some(axis))
                    .or_else(|| find(target, None))
                    .or_else(|| find(at(reach + 0.55 * (far - reach)), None));
                let Some(p) = site else {
                    continue;
                };
                taken.push(p);
                (p, 0.)
            };
            self.signals[i].mast = Some(SignalMast {
                position,
                // The largest backboard extends 0.795 m below its centre.
                head_height: 6.32,
                suspension,
                repeater: None,
                island_posts: None,
            });
        }
        // Reserve all primary sites first. A repeater must never displace
        // a different approach's main signal.
        for m in &mut self.signals {
            if let Some(mut mast) = m.mast
                && let Some(p) = repeater_site(m, mast, &strips, &self.crosswalks, &taken)
            {
                mast.repeater = Some(p);
                m.mast = Some(mast);
                taken.push(p);
            }
        }
        // Complete the same layout on the host, including the small lamp heads.
        // A renderer can now place them without a second road geometry search.
        let mut posts = StreetPosts::default();
        let mut place = |target: Vec3, shoulder: Option<Vec2>, fallback: bool| {
            let sidewalk = find_pole(&strips, &self.crosswalks, &taken, target, None);
            // Do not snap a lamp across a short crossing to the opposite
            // footway when there is already a clear landing on this side.
            let site = sidewalk
                .filter(|p| delta(p.xy(), target.xy()).length_squared() < 16.)
                .or_else(|| {
                    // A posted sign on an expressway still needs a support
                    // when the road has no sidewalk. Follow the shoulder
                    // on this deck instead of a transverse surface below.
                    let axis = shoulder?;
                    find_pole(&strips, &self.crosswalks, &taken, target, Some(axis))
                })
                .or_else(|| {
                    (fallback
                        && !on_landing(target, &self.crosswalks)
                        && !taken.iter().any(|q| {
                            delta(q.xy(), target.xy()).length_squared() < 0.64
                                && (q.z - target.z).abs() < 2.
                        })
                        // A short post can fit on an authored 0.8 m refuge
                        // where a full cantilever would not have room.
                        && !strips.iter().any(|r| r.blocks(target, 0.32)))
                    .then_some(target)
                })
                .or(sidewalk)?;
            taken.push(site);
            Some(site)
        };
        for (i, s) in self.signals.iter().enumerate() {
            if s.stop_line || !s.dynamic && s.sign.is_none() {
                continue;
            }
            let mut p = s.position;
            p.z -= s.z_offset;
            if s.mast.is_none()
                && let Some(site) = place(p, Some(forward(s.heading)), true)
            {
                posts.roadside.insert(i, site);
            }
        }
        for (i, c) in self.crosswalks.iter().enumerate() {
            if c.signal_junction_id.is_none() {
                continue;
            }
            let dir = forward(c.heading);
            let ends = [-1., 1.].map(|side| {
                let end = if side < 0. {
                    c.centerline.first()
                } else {
                    c.centerline.last()
                };
                let p = end.copied().unwrap_or_else(|| {
                    Vec3::new(
                        c.center.x + side * c.length * 0.5 * dir.x,
                        c.center.y + side * c.length * 0.5 * dir.y,
                        c.center.z,
                    )
                });
                let d = side * (c.width * 0.5 + 0.55);
                place(
                    Vec3::new(
                        p.x + side * dir.x * 0.32 - dir.y * d,
                        p.y + side * dir.y * 0.32 + dir.x * d,
                        p.z,
                    ),
                    None,
                    true,
                )
            });
            posts.crossings.insert(i, ends);
        }
        for (i, s) in self.signals.iter().enumerate() {
            if !s.dynamic
                || s.stop_line
                || s.signal_group.is_none()
                || s.junction_id.is_none()
                || s.lane_indices.len() <= s.approach_lanes.len()
            {
                continue;
            }
            let Some(lane) = s.approach_lanes.first() else {
                continue;
            };
            if !self.road_surfaces.iter().any(|r| {
                !r.is_junction_lane
                    && matches!(r.kind.as_str(), "biking" | "bicycle")
                    && r.key.road_id == lane.key.road_id
                    && r.key.section_index == lane.key.section_index
                    && r.key.lane_id.signum() == lane.key.lane_id.signum()
            }) {
                continue;
            }
            let dir = forward(s.heading);
            let p = s.position;
            let at = |d| Vec3::new(p.x + d * dir.x, p.y + d * dir.y, p.z - s.z_offset);
            if let Some(site) = place(at(6.4), None, false).or_else(|| place(at(0.), None, false)) {
                posts.cycle.insert(i, site);
            }
        }
        self.street_posts = Some(posts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoadNetwork, parse_xodr};

    fn approach(height: f64) -> NetworkView {
        let xml = format!(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="a" length="100" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-3" type="sidewalk"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes><signals>
        <signal s="50" t="-7.6" zOffset="{height}" type="1000001" subtype="-1" id="a" dynamic="yes" orientation="+" country="CN"/>
        </signals></road></OpenDRIVE>"#
        );
        let mut v = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 2.)
            .unwrap()
            .view;
        v.signals[0].junction_id = Some(5);
        v.junction_centers.insert(5, Vec3::new(70., 0., 0.));
        v
    }

    #[test]
    fn align_each_lamp_with_its_own_approach_and_clear_the_outer_lane() {
        let mut view = approach(0.);
        view.place_signal_masts();
        let signal = &view.signals[0];
        let pole = signal.mast.unwrap().position;
        assert!(signal.mast.unwrap().repeater.is_none());
        assert!((pole.x - 85.1).abs() < 1e-6);
        assert!(pole.y < -7.46 && pole.y > -10.);
        for lane in &signal.approach_lanes {
            let p = signal.overhead_head(lane.lane_index).unwrap();
            assert_eq!(p.y, lane.position.y);
            assert!((p.z - 6.45).abs() < 1e-9);
            assert_eq!(p.x, pole.x);
            assert_eq!(lane.position.x, 50.);
        }
        assert!(signal.overhead_head(99).is_none());
        let mut mounted = approach(5.35);
        mounted.place_signal_masts();
        assert!(mounted.signals[0].mast.is_none());
    }

    #[test]
    fn wide_intersection_repeats_the_same_lanes_before_the_stop_line() {
        let mut v = approach(0.);
        let signal = &mut v.signals[0];
        signal.position.x = 17.;
        for lane in &mut signal.approach_lanes {
            lane.position.x = 17.;
        }
        v.junction_centers.insert(5, Vec3::new(58., 0., 0.));
        v.place_signal_masts();
        let signal = &v.signals[0];
        for lane in &signal.approach_lanes {
            let head = signal.repeater_head(lane.lane_index).unwrap();
            assert!(head.x <= 17.5 && head.x >= 5.);
            assert_eq!(head.y, lane.position.y);
            assert!(signal.overhead_head(lane.lane_index).unwrap().x > 77.);
        }
    }

    #[test]
    fn beam_fits_a_split_viaduct_without_anchoring_in_the_median() {
        let mut v = approach(0.);
        for (l, r) in [(60., 66.5), (73.5, 80.)] {
            let mut bridge = v
                .road_surfaces
                .iter()
                .find(|s| s.kind == "driving")
                .unwrap()
                .clone();
            let edge = |x| vec![Vec3::new(x, -14., 11.), Vec3::new(x, 4., 11.)];
            bridge.inner_boundary = edge(l);
            bridge.outer_boundary = edge(r);
            v.road_surfaces.push(bridge);
        }
        v.place_signal_masts();
        let signal = &v.signals[0];
        let mast = signal.mast.unwrap();
        assert_eq!(mast.position.x, 74.);
        assert!((mast.suspension - 10.15).abs() < 1e-6);
        for lane in &signal.approach_lanes {
            let p = signal.overhead_head(lane.lane_index).unwrap();
            assert_eq!(p.x, mast.position.x);
            assert_eq!(p.y, lane.position.y);
        }
    }

    #[test]
    fn low_viaduct_repeats_the_signal_on_a_clear_near_kerb() {
        for (z, expected) in [(0., false), (7.45, true), (18.5, false)] {
            let mut v = approach(0.);
            let mut bridge = v
                .road_surfaces
                .iter()
                .find(|s| s.kind == "driving")
                .unwrap()
                .clone();
            let edge = |x| vec![Vec3::new(x, -14., z), Vec3::new(x, 4., z)];
            bridge.inner_boundary = edge(67.);
            bridge.outer_boundary = edge(75.);
            v.road_surfaces.push(bridge);
            v.place_signal_masts();
            let signal = &v.signals[0];
            assert_eq!(signal.mast.unwrap().repeater.is_some(), expected);
            if expected {
                let pole = signal.mast.unwrap().repeater.unwrap();
                assert!(pole.x <= 50. && pole.y < -7.46);
                for lane in &signal.approach_lanes {
                    let head = signal.repeater_head(lane.lane_index).unwrap();
                    assert_eq!(head.y, lane.position.y);
                    assert_eq!(head.x, pole.x);
                    assert!((head.z - 6.45).abs() < 1e-9);
                    assert!(signal.overhead_head(lane.lane_index).unwrap().x > 75.);
                }
            }
        }
    }

    #[test]
    fn a_speed_limit_above_the_carriageway_uses_the_shoulder_without_a_walk() {
        let mut v = approach(0.);
        v.road_surfaces.retain(|s| s.kind != "sidewalk");
        let sign = &mut v.signals[0];
        sign.position.y = -5.25;
        sign.dynamic = false;
        sign.sign = Some(super::super::TrafficSign::SpeedLimit { mps: 22. });
        v.place_signal_masts();
        let p = v.street_posts.as_ref().unwrap().roadside[&0];
        assert!((p.x - 50.).abs() < 0.01 && p.y < -7.46);
        assert_eq!(v.signals[0].position.y, -5.25);
    }

    #[test]
    fn crossing_lamps_leave_room_to_wait_at_both_landings() {
        let mut v = approach(0.);
        let ends = [Vec3::new(40., -7.55, 0.), Vec3::new(40., 0.55, 0.)];
        v.crosswalks.push(Crosswalk3D {
            id: "zebra".into(),
            contours: vec![],
            centerline: ends.to_vec(),
            landing_points: Some(ends),
            landings: None,
            owner: None,
            signal_junction_id: Some(5),
            signal_group: crate::SignalGroup::NorthSouth,
            center: Vec3::new(40., -3.50, 0.),
            heading: std::f64::consts::FRAC_PI_2,
            length: 8.1,
            width: 4.,
        });
        v.place_signal_masts();
        let posts = v.street_posts.as_ref().unwrap();
        for (site, end) in posts.crossings[&0].into_iter().zip(ends) {
            let p = site.expect("a signal at each end");
            assert!(!on_landing(p, &v.crosswalks));
            assert!(delta(p.xy(), end.xy()).length() < 4.);
        }
    }
}
