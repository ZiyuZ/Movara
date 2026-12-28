//! Cross-sections shared by every lane and marking, independent of traffic sampling.
use super::{LaneKey, RoadNetwork};
use crate::error::CoreError;
use crate::math::Vec3;
use crate::road_layout::{
    LaneSpec, RoadMarkSpec, RoadSpec, active_poly, map_error, parameter_error,
};
use serde::{Deserialize, Serialize};

/// Matched edges in increasing road s. Inner is the edge nearest lane zero.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadSurface {
    pub key: LaneKey,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub cycle_shoulder: Option<bool>,
    pub is_junction_lane: bool,
    pub junction_id: Option<u64>,
    /// Reference stations relative to the lane section, paired with both edges.
    pub stations: Vec<f64>,
    pub inner_boundary: Vec<Vec3>,
    pub outer_boundary: Vec<Vec3>,
    /// Primary travel direction, sampled on the traffic path. Present on
    /// tapers and lanes where the sign alone would give the wrong direction.
    /// The surface still describes the physical pavement in increasing s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub travel_path: Option<Vec<Vec3>>,
}

/// One source record on lane zero or the outside edge of its owning lane.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMarking {
    pub key: LaneKey,
    #[serde(flatten)]
    pub spec: RoadMarkSpec,
    /// Validity in metres of reference-line s, not distance along the polyline.
    pub length: f64,
    pub stations: Vec<f64>,
    pub polyline: Vec<Vec3>,
}

struct Station {
    local: f64,
    normal: Vec3,
    up: Vec3,
    flat: Vec3,
    curvature: f64,
    center_offset: f64,
}

impl Station {
    fn raised(&self, p: Vec3, h: f64) -> Vec3 {
        Vec3::new(
            p.x + self.up.x * h,
            p.y + self.up.y * h,
            p.z + self.up.z * h,
        )
    }
    fn shift(&self, base: Vec3, t: f64) -> Result<Vec3, CoreError> {
        let x = base.x + self.normal.x * t;
        let y = base.y + self.normal.y * t;
        let z = base.z + self.normal.z * t;
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err(map_error("non-finite lane boundary"));
        }
        Ok(Vec3::new(x, y, z))
    }
}

impl RoadNetwork {
    pub(crate) fn sample_surfaces(
        &mut self,
        road: &RoadSpec,
        section_index: usize,
        length: f64,
        steps: usize,
    ) -> Result<(), CoreError> {
        let section = &road.lane_sections[section_index];
        let start = section.s;
        let mut offsets = Vec::new();
        offsets
            .try_reserve_exact(steps + 1)
            .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
        offsets.extend((0..=steps).map(|i| length * (i as f64 / steps as f64)));
        // Bound the heading change on both edges of a circular or transition curve.
        for g in &road.geometries {
            use crate::road_layout::PlanGeometryKind::*;
            let peak = match g.kind {
                Arc { curvature } => curvature.abs(),
                Spiral {
                    curv_start,
                    curv_end,
                } => curv_start.abs().max(curv_end.abs()),
                _ => continue,
            };
            let from = g.s.max(start);
            let span = (g.s + g.length).min(start + length) - from;
            if span <= 0. {
                continue;
            }
            let n = (peak * span / 5_f64.to_radians()).ceil().clamp(1., 4096.) as usize;
            offsets.extend((1..n).map(|i| from - start + span * i as f64 / n as f64));
        }
        offsets.extend(
            road.lateral_surface
                .stations()
                .into_iter()
                .map(|s| s - start),
        );
        offsets.extend(road.geometries.iter().map(|g| g.s - start));
        offsets.extend(
            road.elevations
                .iter()
                .chain(&road.lane_offsets)
                .chain(&road.bank_angles)
                .map(|p| p.s0 - start),
        );
        for lane in section
            .center
            .iter()
            .chain(&section.left)
            .chain(&section.right)
        {
            offsets.extend(lane.properties.heights.iter().map(|p| p.s_offset));
            offsets.extend(lane.widths.iter().map(|p| p.s0));
            for mark in &lane.road_marks {
                if mark.s_offset >= length {
                    return Err(map_error(format!(
                        "road {} section {section_index} lane {} roadMark starts outside section",
                        road.id, lane.id
                    )));
                }
                offsets.push(mark.s_offset);
                offsets.extend(mark.sway.iter().map(|p| mark.s_offset + p.s0));
            }
        }
        offsets.retain(|&s| s >= 0.0 && s <= length);
        offsets.sort_by(f64::total_cmp);
        offsets.dedup();
        let mut stations = Vec::with_capacity(offsets.len());
        let mut center = Vec::with_capacity(offsets.len());
        for local in offsets {
            let s = start + local;
            let sample = road.eval_reference_line(s)?;
            let offset = active_poly(&road.lane_offsets, s).map_or(0.0, |p| p.eval(s));
            let station = Station {
                local,
                curvature: sample.curvature * sample.roll.cos(),
                center_offset: offset,
                normal: sample.lateral_axis(),
                flat: Vec3::new(-sample.heading.sin(), sample.heading.cos(), 0.),
                up: Vec3::new(
                    sample.heading.sin() * sample.roll.sin(),
                    -sample.heading.cos() * sample.roll.sin(),
                    sample.roll.cos(),
                ),
            };
            center.push(station.raised(
                station.shift(sample.position, offset)?,
                road.lateral_surface.height(s, offset),
            ));
            stations.push(station);
        }
        let key = |lane: &LaneSpec| LaneKey {
            opposite: false,
            road_id: road.id.clone(),
            section_index,
            lane_id: lane.id,
        };
        if let Some(lane) = &section.center {
            self.sample_marks(lane, &key(lane), start, &stations, &center)?;
        }
        let shifted = road.shifted_reference;
        for side in [&section.left, &section.right] {
            // Only narrowing transitions need guidance. The surviving lane can be
            // on either side, and travel can run against increasing road station.
            for pair in side.windows(2) {
                let Some(taper) = pair[1].taper else { continue };
                let forward = pair[1].forward(road);
                if (taper.tip > taper.wide) != forward || (taper.wide - taper.tip).abs() < 10. {
                    continue;
                }
                let outer_ends = taper.mode != crate::road_layout::TaperMode::Outer;
                let ending = &pair[usize::from(outer_ends)];
                let left = ((ending.id < 0) == forward) == outer_ends;
                let arrow_length = ending.guide_arrow_length(
                    taper.wide,
                    road.types.iter().rev().find(|t| t.s <= start + taper.wide),
                );
                let inset = arrow_length / 2. + 2.;
                if (taper.tip - taper.wide).abs() < arrow_length + 2. {
                    continue;
                }
                let s = start + taper.wide + if forward { inset } else { -inset };
                let sample = road.eval_lane_center(section_index, ending.id, s)?;
                if sample.width < 2.7
                    || road.objects.iter().any(|o| {
                        o.pavement.is_some()
                            && (o.s - s).abs() < (arrow_length + o.length) / 2. + 1.
                    })
                {
                    continue;
                }
                use crate::road_layout::PavementKind::{ArrowMergeLeft, ArrowMergeRight};
                self.view.pavement_marks.push(super::PavementMark {
                    kind: if left {
                        ArrowMergeLeft
                    } else {
                        ArrowMergeRight
                    },
                    grade: 0.,
                    id: format!("merge:{}:{section_index}:{}", road.id, ending.id),
                    name: "Merge arrow".into(),
                    lane_index: None,
                    contours: Vec::new(),
                    road_s: s,
                    center: sample.position,
                    heading: sample.heading,
                    length: arrow_length,
                    width: arrow_length / 4.,
                });
            }
            let mut lateral = stations.iter().map(|p| p.center_offset).collect::<Vec<_>>();
            let mut inner = center.clone();
            for lane in side {
                let mut outer = Vec::with_capacity(stations.len());
                for (j, (station, &point)) in stations.iter().zip(&inner).enumerate() {
                    let width = lane.width_at(&road.id, station.local)?;
                    let delta = f64::from(lane.id.signum()) * width;
                    let t = lateral[j];
                    lateral[j] += delta;
                    if shifted {
                        // An inner boundary reverses at the centre of curvature.
                        if lateral[j] * station.curvature >= 1. {
                            return Err(map_error(format!(
                                "Road {}: the bend folds lane {} near s={:.2} m. Reduce the displacement",
                                road.id,
                                lane.id,
                                start + station.local
                            )));
                        }
                    }
                    let edge = if lane.level {
                        Vec3::new(
                            point.x + station.flat.x * delta,
                            point.y + station.flat.y * delta,
                            point.z,
                        )
                    } else {
                        let s = start + station.local;
                        station.raised(
                            station.shift(point, delta)?,
                            road.lateral_surface.height(s, lateral[j])
                                - road.lateral_surface.height(s, t),
                        )
                    };
                    outer.push(edge);
                }
                // Neighbouring lanes refer to the same unraised road plane.
                let next = outer.clone();
                for ((station, a), b) in stations.iter().zip(&mut inner).zip(&mut outer) {
                    if let Some(h) = lane.properties.height_at(station.local) {
                        if lane.level {
                            a.z += h.inner;
                            b.z += h.outer;
                        } else {
                            *a = station.raised(*a, h.inner);
                            *b = station.raised(*b, h.outer);
                        }
                    }
                    self.include_bound(*a);
                    self.include_bound(*b);
                }
                self.sample_marks(lane, &key(lane), start, &stations, &outer)?;
                if !lane.widths.is_empty() {
                    self.view.road_surfaces.push(RoadSurface {
                        key: key(lane),
                        cycle_shoulder: (lane.lane_type == "biking" && lane.automatic_shoulder())
                            .then_some(true),
                        kind: if lane.lane_type == "walking" {
                            "sidewalk".into()
                        } else {
                            lane.lane_type.clone()
                        },
                        is_junction_lane: road.junction_id.is_some(),
                        junction_id: None,
                        stations: stations.iter().map(|s| s.local).collect(),
                        inner_boundary: inner,
                        outer_boundary: outer,
                        travel_path: None,
                    });
                }
                inner = next;
            }
        }
        Ok(())
    }

    fn sample_marks(
        &mut self,
        lane: &LaneSpec,
        key: &LaneKey,
        start: f64,
        samples: &[Station],
        boundary: &[Vec3],
    ) -> Result<(), CoreError> {
        for (i, spec) in lane.road_marks.iter().enumerate() {
            let first = samples.partition_point(|p| p.local < spec.s_offset);
            let last = lane
                .road_marks
                .get(i + 1)
                .map_or(samples.len() - 1, |next| {
                    samples.partition_point(|p| p.local < next.s_offset)
                });
            let mut polyline = Vec::with_capacity(last - first + 1);
            let mut stations = Vec::with_capacity(last - first + 1);
            for j in first..=last {
                let sample = &samples[j];
                let ds = sample.local - spec.s_offset;
                let sway = active_poly(&spec.sway, ds).map_or(0.0, |p| p.eval(ds));
                let point = sample.shift(boundary[j], sway)?;
                self.include_bound(point);
                polyline.push(point);
                stations.push(start + sample.local);
            }
            self.view.road_markings.push(RoadMarking {
                key: key.clone(),
                spec: spec.clone(),
                length: samples[last].local - spec.s_offset,
                stations,
                polyline,
            });
        }
        Ok(())
    }
}
