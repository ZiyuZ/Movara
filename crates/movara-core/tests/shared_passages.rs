//! Two ordinary opposing approaches feed a single shared track, then split
//! back into ordinary lanes. The order of the roads is not a right of way.
use movara_core::{
    OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset, parse_xodr,
    road_network::StopReason,
};

const WIDTH: &str = r#"<width sOffset="0" a="3.5" b="0" c="0" d="0"/>"#;
const DT: f64 = 0.02;

fn approach(id: u8, x: f64, link: &str, contact: &str) -> String {
    format!(
        r#"<road id="{id}" length="50" junction="-1">
        <link><{link} elementType="road" elementId="2" contactPoint="{contact}"/></link>
        <planView><geometry s="0" x="{x}" y="0" hdg="0" length="50"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="driving"><link><{link} id="-1"/></link>{WIDTH}</lane></left>
        <center><lane id="0"/></center>
        <right><lane id="-1" type="driving"><link><{link} id="-1"/></link>{WIDTH}</lane></right>
        </laneSection></lanes></road>"#
    )
}

fn passage(
    count: usize,
    reverse_storage: bool,
    model: TrafficModelPreset,
) -> (OpenWorldTraffic, [usize; 2]) {
    let sections=(0..count).map(|i|{
        let before=if i==0{r#"<predecessor id="1"/>"#}else{""};
        let after=if i+1==count{r#"<successor id="1"/>"#}else{""};
        let s=60*i/count;
        format!(r#"<laneSection s="{s}"><center><lane id="0"/></center>
        <right><lane id="-1" type="driving" direction="both">
        <link>{before}<predecessor id="-1"/>{after}<successor id="-1"/></link>{WIDTH}</lane></right></laneSection>"#)
    }).collect::<String>();
    let a = approach(1, -50., "successor", "start");
    let b = approach(3, 60., "predecessor", "end");
    let approaches = if reverse_storage { b + &a } else { a + &b };
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>{approaches}
        <road id="2" length="60" junction="-1">
        <link><predecessor elementType="road" elementId="1" contactPoint="end"/><successor elementType="road" elementId="3" contactPoint="start"/></link>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="60"><line/></geometry></planView>
        <lanes><laneOffset s="0" a="1.75" b="0" c="0" d="0"/>{sections}</lanes></road></OpenDRIVE>"#
    );
    let net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 1.).unwrap();
    let entries = ["1", "3"].map(|id| {
        *net.entry_lanes
            .iter()
            .find(|&&i| net.driving_lanes[i].key.road_id == id)
            .unwrap()
    });
    let config = TrafficFlowConfig {
        target_vehicle_count: 0,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        traffic_model: model,
        heterogeneity: 0.,
        cruise_speed_mps: 8.,
        ..Default::default()
    };
    (OpenWorldTraffic::new(net, config, 42).unwrap(), entries)
}

fn ordered_crossing(
    count: usize,
    reverse_storage: bool,
    model: TrafficModelPreset,
    first: usize,
) -> Vec<(u64, usize)> {
    let (mut world, entries) = passage(count, reverse_storage, model);
    let lead = world.try_enter_vehicle(entries[first]).unwrap().unwrap();
    let other = world
        .try_enter_vehicle(entries[1 - first])
        .unwrap()
        .unwrap();
    let mut served = Vec::new();
    let mut waited = false;
    let mut cleared = false;
    for tick in 0..2600 {
        world.step(DT).unwrap();
        assert!(world.native_impacts().is_empty());
        let mut inside = 0;
        for car in world.vehicles() {
            let lane = &world.network().driving_lanes[car.lane_index];
            if car.id == other
                && car.speed < 0.3
                && car
                    .longitudinal_step
                    .as_ref()
                    .is_some_and(|step| step.stop_reason == Some(StopReason::SharedLane))
            {
                waited = true;
                assert!(car.s_along_lane < lane.length - 2.2);
            }
            if lane.opposing_lane.is_some() {
                inside += 1;
                if car.id == other {
                    assert!(cleared, "wrong order: {served:?}");
                }
                if !served.iter().any(|&(id, _)| id == car.id) {
                    served.push((car.id, tick));
                }
            } else if car.id == lead && car.lane_index != entries[first] {
                cleared = true;
            }
        }
        assert!(inside <= 1);
        if world.vehicles().is_empty() {
            break;
        }
    }
    assert!(
        world.vehicles().is_empty(),
        "{model:?} {served:?} {:?}",
        world.vehicles()
    );
    assert!(
        waited && cleared,
        "{model:?} {served:?} waited={waited} cleared={cleared}"
    );
    assert_eq!(
        served.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [lead, other]
    );
    served
}

#[test]
fn simultaneous_arrivals_share_the_whole_passage_in_stable_order() {
    for count in [1, 3] {
        for first in [0, 1] {
            let run = |reversed| {
                ordered_crossing(count, reversed, TrafficModelPreset::IdmStandard, first)
            };
            assert_eq!(run(false), run(true));
        }
    }
}
#[test]
fn opposing_requests_feed_the_active_longitudinal_model() {
    use TrafficModelPreset::*;
    for model in [
        MovaraNative,
        IdmCautious,
        IdmAggressive,
        Gipps,
        Krauss,
        CarlaTm,
    ] {
        ordered_crossing(3, false, model, 0);
    }
}

#[test]
fn stalled_vehicle_in_middle_keeps_both_gates_honest_until_the_exit_is_clear() {
    use movara_core::road_network::AgentAction;
    let (mut world, entries) = passage(3, false, TrafficModelPreset::MovaraNative);
    let lead = world.try_enter_vehicle(entries[0]).unwrap().unwrap();
    for _ in 0..650 {
        world.step(DT).unwrap();
        let car = &world.vehicles()[0];
        let lane = &world.network().driving_lanes[car.lane_index];
        if lane.opposing_lane.is_some() && lane.key.section_index == 1 {
            break;
        }
    }
    let other = world.try_enter_vehicle(entries[1]).unwrap().unwrap();
    // The oncoming entrance itself is empty. A test of just its first lane
    // would let this driver enter a physically occupied single-track road.
    let stop = AgentAction {
        vehicle_id: lead,
        acceleration_mps2: -5.,
        next_lane_index: None,
    };
    for _ in 0..850 {
        world.step_with_actions(DT, &[stop]).unwrap();
        assert_eq!(world.vehicles().len(), 2);
        assert_eq!(world.vehicles()[1].lane_index, entries[1]);
        assert!(world.native_impacts().is_empty());
    }
    assert_eq!(
        world.network().driving_lanes[world.vehicles()[0].lane_index]
            .key
            .section_index,
        1
    );
    assert!(world.vehicles().iter().all(|v| v.speed < 0.15));
    assert_eq!(
        world.vehicles()[1]
            .longitudinal_step
            .as_ref()
            .unwrap()
            .stop_reason,
        Some(StopReason::SharedLane)
    );
    let third = world.try_enter_vehicle(entries[0]).unwrap().unwrap();
    let mut order = vec![];
    for _ in 0..3000 {
        world.step(DT).unwrap();
        assert!(world.native_impacts().is_empty());
        let mut direction = None;
        for car in world.vehicles() {
            let lane = &world.network().driving_lanes[car.lane_index];
            if lane.opposing_lane.is_some() {
                assert_eq!(
                    *direction.get_or_insert(lane.key.opposite),
                    lane.key.opposite
                );
                if !order.contains(&car.id) {
                    order.push(car.id);
                }
            }
        }
        if world.vehicles().is_empty() {
            break;
        }
    }
    assert_eq!(order, [lead, other, third]);
    assert_eq!(world.total_despawned(), 3);
    assert!(world.vehicles().is_empty());
    // No stale request survives an empty interval.
    for _ in 0..25 {
        world.step(DT).unwrap();
    }
    world.try_enter_vehicle(entries[1]).unwrap().unwrap();
    for _ in 0..1600 {
        world.step(DT).unwrap();
        assert!(world.vehicles().iter().all(|v| {
            v.longitudinal_step
                .as_ref()
                .is_none_or(|s| s.stop_reason != Some(StopReason::SharedLane))
        }));
        if world.vehicles().is_empty() {
            break;
        }
    }
    assert_eq!(world.total_despawned(), 4);
}
