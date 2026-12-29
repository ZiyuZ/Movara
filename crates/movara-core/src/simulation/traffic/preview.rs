//! Road geometry, posted speeds and signs along the selected movement.
//! The ground speed request is independent of surrounding traffic.
use super::*;
use crate::network::geometry::{SpeedEnvelope, curve_envelope};
use crate::simulation::{models::TrafficModelParams, native::RoadPace};

pub(super) struct RoadPreview {
    /// Speed on the current lane before accounting for an active lateral sweep.
    pub source_speed: f64,
    pub road_speed: f64,
    pub curve_speed: f64,
    pub sign_speed: f64,
    pub stop: Option<(usize, f64)>,
}

impl World {
    pub(super) fn road_preview(
        &self,
        vehicle: &Vehicle,
        mut cruise: f64,
        braking: f64,
        pace: Option<RoadPace>,
        parameters: TrafficModelParams,
    ) -> RoadPreview {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let is_cyclist = vehicle.is_cyclist();
        let lane_signs = self.rules_for(is_cyclist);
        let length = vehicle.dimensions(self.config).0;
        let remaining = lane.length - vehicle.s_along_lane;
        let model = if is_cyclist {
            TrafficModelPreset::IdmStandard
        } else {
            self.traffic_model()
        };
        let signs_profile = pace.map_or(SpeedEnvelope::constant(braking), |p| p.profile);
        let preview_range = signs_profile.range_m;
        let station = vehicle.s_along_lane;
        let signs = &lane_signs[lane.index];
        let mut sign_speed = signs.approach(lane, station, signs_profile);
        let curve_limit = |index, station, offset| {
            if is_cyclist {
                self.cyclist_curve_speed(index, station, offset)
            } else if let Some(pace) = pace {
                curve_envelope(
                    &self.map.network.driving_lanes[index],
                    &self.map.curve_limits[index],
                    station,
                    offset,
                    pace.profile,
                )
            } else {
                curve_approach_speed(
                    &self.map.network.driving_lanes[index],
                    &self.map.curve_limits[index],
                    station,
                    offset,
                )
            }
        };
        let mut curve_speed = curve_limit(lane.index, vehicle.s_along_lane, 0.0);
        let successors = self
            .map
            .network
            .usable_successors(lane, is_cyclist, vehicle.approach);
        let changing_route = pace.is_some() && vehicle.planned_change(self.network()).is_some();
        if remaining < preview_range || changing_route {
            // Before committing at a fork, allow for the tightest turn.
            // Once a native driver has chosen a usable connector, a turn
            // in a different direction must not slow the through movement.
            // A short approach and another connector can both fit inside
            // the braking distance. Anticipate bends across these seams.
            let mut selected = false;
            if pace.is_some() && !is_cyclist {
                for (next, station, offset) in self.speed_sections(vehicle, preview_range).skip(1) {
                    selected = true;
                    curve_speed = curve_speed.min(curve_limit(next.index, station, offset));
                    sign_speed = sign_speed.min(lane_signs[next.index].approach_from(
                        next,
                        station,
                        offset,
                        signs_profile,
                    ));
                }
            }
            if !selected {
                for next in successors.clone() {
                    curve_speed = curve_speed.min(curve_limit(next, 0.0, remaining));
                }
            }
        }
        if model == TrafficModelPreset::CarlaTm {
            let target = cruise;
            let mut preview = |index: usize, s: f64| {
                cruise = cruise.min(lane_signs[index].carla_tm_target(
                    vehicle,
                    s,
                    target,
                    parameters.speed_diff_pct,
                ));
            };
            preview(lane.index, station);
            if let Some(change) = vehicle.lane_change {
                preview(
                    change.target_lane,
                    change.target_station(&self.map.network, station),
                );
            }
            let mut distance = remaining;
            for next in vehicle.carla_tm_route() {
                if distance >= 3.5 * target {
                    break;
                }
                preview(next, -distance);
                distance += self.map.network.driving_lanes[next].length;
            }
        }
        let mut stop = signs.stop(station, length * 0.5, None);
        let mut consider = |index: usize, s: f64| {
            let rules = &lane_signs[index];
            sign_speed = sign_speed.min(rules.approach(
                &self.map.network.driving_lanes[index],
                s,
                signs_profile,
            ));
            if let Some(candidate) = rules.stop(s, length * 0.5, None)
                && stop.is_none_or(|(_, distance)| candidate.1 < distance)
            {
                stop = Some(candidate);
            }
        };
        if let Some(change) = vehicle.lane_change {
            consider(
                change.target_lane,
                change.target_station(&self.map.network, station),
            );
        }
        if pace.is_some() && remaining < preview_range {
            // Signals and STOP signs belong to physically connected lanes.
            // A future lane change can inform speed, but has not happened yet.
            for (next, _, offset) in self.driving_sections(vehicle, preview_range).skip(1) {
                consider(next.index, -offset);
            }
        } else if pace.is_none() && remaining < CURVE_LOOKAHEAD_M {
            let mut options = successors.clone();
            let next = vehicle
                .planned_successor
                .filter(|i| lane.successors.contains(i))
                .or_else(|| options.next().filter(|_| options.next().is_none()));
            if let Some(next) = next {
                consider(next, -remaining);
            }
        }
        let source_speed = cruise.min(curve_speed).min(sign_speed);
        cruise = source_speed;
        if let Some(change) = vehicle.lane_change {
            let target = &self.map.network.driving_lanes[change.target_lane];
            let at = change.target_station(&self.map.network, station);
            curve_speed = curve_speed.min(curve_limit(target.index, at, 0.));
            cruise = cruise
                .min(lane_signs[target.index].limit_at(target, at))
                .min(curve_speed);
        }
        RoadPreview {
            source_speed,
            road_speed: cruise,
            curve_speed,
            sign_speed,
            stop,
        }
    }
}

#[test]
fn an_interchange_exit_limit_is_visible_through_a_chain_of_short_sections() {
    let (base, _) = crate::simulation::two_lane_test_world();
    let mut vehicle = base.vehicles()[0].clone();
    vehicle.planned_successor = None;
    vehicle.s_along_lane = 75.;
    vehicle.speed = 22.;
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
    let mut x = 0;
    for i in 0..13 {
        let length = if i == 0 { 80 } else { 4 };
        let limit = if i == 12 { 6 } else { 28 };
        xml.push_str(&format!(r#"<road id="{i}" length="{length}" junction="-1">
            <type s="0" type="town"><speed max="{limit}" unit="m/s"/></type>
            <planView><geometry s="0" x="{x}" y="0" hdg="0" length="{length}"><line/></geometry></planView>
            <lanes><laneSection s="0"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
            </lane></right></laneSection></lanes></road>"#));
        x += length;
    }
    xml.push_str("</OpenDRIVE>");
    let mut net = RoadNetwork::from_xodr(&crate::parse_xodr(&xml).unwrap(), 1.).unwrap();
    let indexes: Vec<_> = (0..13)
        .map(|i| {
            net.driving_lanes
                .iter()
                .find(|lane| lane.key.road_id == i.to_string())
                .unwrap()
                .index
        })
        .collect();
    for pair in indexes.windows(2) {
        net.driving_lanes[pair[0]].successors = vec![pair[1]];
        net.driving_lanes[pair[1]].predecessors = vec![pair[0]];
    }
    vehicle.lane_index = indexes[0];
    let w = World::new(
        net,
        crate::WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        2,
    )
    .unwrap();
    let links = w.speed_sections(&vehicle, 55.).collect::<Vec<_>>();
    assert_eq!(links.len(), 13);
    assert_eq!(links.last().unwrap().2, 49.);
    // Less than 49 metres does not include the final link.
    assert_eq!(w.speed_sections(&vehicle, 48.).count(), 12);
    let pace = RoadPace::new(vehicle.speed, 3., 1., 0.05, Default::default());
    let preview = w.road_preview(&vehicle, 28., 3., Some(pace), w.traffic_model_params());
    assert!(
        (preview.sign_speed - pace.profile.approaching(6., 49.)).abs() < 1e-6,
        "{}",
        preview.sign_speed
    );
}
