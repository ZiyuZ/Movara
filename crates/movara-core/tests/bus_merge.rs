//! A via point upstream of a stop line still bounds a lane-change sweep.
use movara_core::{
    RoadNetwork, TrafficModelPreset, VehicleModel, World, WorldConfig, parse_xodr,
    simulation::{
        demand::FlowStop,
        population::{Location, PlacedVehicle, Population},
    },
};

#[test]
fn a_bus_can_complete_a_late_shift_before_an_intermediate_waypoint() {
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
      <road id="main" length="350" junction="-1">
      <planView><geometry s="0" x="0" y="0" hdg="0" length="350"><line/></geometry></planView>
      <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
      <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
      </right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let curb = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -2)
        .unwrap();
    let inside = &net.driving_lanes[curb.left_adjacent_lane.unwrap()];
    for (speed, room) in [(3., 13.), (5., 19.), (7., 20.), (9., 24.)] {
        let pop = Population {
            vehicles: vec![PlacedVehicle {
                name: "City bus".into(),
                model: Some(VehicleModel::HigerA10),
                headsign: None,
                start: Location {
                    key: inside.key.clone(),
                    x: 46.,
                    y: -1.75,
                },
                speed_mps: speed,
                exit: Some(curb.key.clone()),
                stops: Some(vec![FlowStop {
                    next_headsign: None,
                    name: None,
                    at: Location {
                        key: curb.key.clone(),
                        x: 46. + room,
                        y: -5.25,
                    },
                    seconds: 0.,
                }]),
                curb_stop: None,
            }],
            ..Default::default()
        };
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            cruise_speed_mps: 9.,
            ..Default::default()
        };
        let mut w =
            World::new_with_population(net.clone(), cfg, 11, vec![], &pop, (vec![], 20)).unwrap();
        for _ in 0..250 {
            w.step(0.05).unwrap();
            let bus = &w.vehicles()[0];
            if bus.pose.position.x >= 46. + room {
                assert_eq!(bus.lane_index, curb.index);
            }
        }
        assert!(
            w.vehicles()[0].pose.position.x > 46. + room + 8.,
            "speed {speed}, runout {room}"
        );
    }
}
