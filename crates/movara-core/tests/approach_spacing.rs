//! Opposing requests to change lanes before two separate movements.
use movara_core::{
    RoadNetwork, TrafficModelPreset, VehicleModel, World, WorldConfig, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};

#[test]
fn opposing_shifts_must_not_queue_abreast_before_a_solid_line() {
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="a" length="400" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="400"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
          <lane id="-1" type="driving"><link><successor id="-1"/></link>
           <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
           <roadMark sOffset="0" type="broken" laneChange="both"/>
           <roadMark sOffset="160" type="solid" laneChange="none"/></lane>
          <lane id="-2" type="driving"><link><successor id="-2"/></link>
           <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        </right></laneSection>
        <laneSection s="200"><right>
          <lane id="-1" type="driving"><link><predecessor id="-1"/></link>
           <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
           <roadMark sOffset="0" type="solid" laneChange="none"/></lane>
          <lane id="-2" type="driving"><link><predecessor id="-2"/></link>
           <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let key = |lane_id, section_index| {
        net.driving_lanes
            .iter()
            .find(|lane| lane.key.lane_id == lane_id && lane.key.section_index == section_index)
            .unwrap()
            .key
            .clone()
    };
    let car = |source, target| PlacedVehicle {
        name: format!("Lane {source}"),
        model: Some(VehicleModel::Model3),
        headsign: None,
        start: Location {
            key: key(source, 0),
            x: 88.,
            y: 3.5 * (source as f64 + 0.5),
        },
        speed_mps: 8.,
        exit: Some(key(target, 1)),
        stops: None,
        curb_stop: None,
    };
    let cfg = WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        cruise_speed_mps: 12.,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        ..Default::default()
    };
    for reverse in [false, true] {
        let mut pop = Population {
            vehicles: vec![car(-1, -2), car(-2, -1)],
            ..Default::default()
        };
        if reverse {
            pop.vehicles.reverse();
        }
        let mut w =
            World::new_with_population(net.clone(), cfg, 11, vec![], &pop, (vec![], 20)).unwrap();
        for _ in 0..1200 {
            w.step(0.05).unwrap();
            assert!(w.impacts().is_empty());
            if w.vehicles().is_empty() {
                break;
            }
        }
        assert!(
            w.vehicles().is_empty(),
            "{:?}",
            w.vehicles()
                .iter()
                .map(|car| car.pose.position)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_queue_beyond_two_short_sections_is_visible_before_the_first_seam() {
    use movara_core::simulation::demand::FlowStop;
    let mut sections = String::new();
    for s in [0, 100, 119, 131] {
        sections.push_str(&format!(
            r#"
        <laneSection s="{s}"><right><lane id="-1" type="driving">
          <link><predecessor id="-1"/><successor id="-1"/></link>
          <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection>"#
        ));
    }
    let doc = parse_xodr(&format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="exit" length="260" junction="-1">
        <type s="0" type="town"><speed max="50" unit="km/h"/></type>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="260"><line/></geometry></planView>
        <lanes>{sections}</lanes></road></OpenDRIVE>"#,
    ))
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let point = |i: usize, x| Location {
        key: net.driving_lanes[i].key.clone(),
        x,
        y: -1.75,
    };
    let car = |model, start, speed_mps, stops| PlacedVehicle {
        name: format!("{model:?}"),
        model: Some(model),
        headsign: None,
        start,
        speed_mps,
        exit: Some(net.driving_lanes[3].key.clone()),
        stops,
        curb_stop: None,
    };
    let pop = Population {
        vehicles: vec![
            car(
                VehicleModel::Model3,
                point(3, 131.5),
                1.,
                Some(vec![FlowStop {
                    next_headsign: None,
                    name: None,
                    at: point(3, 134.5),
                    seconds: 14.,
                }]),
            ),
            car(VehicleModel::Xingyuan, point(0, 51.), 13.88, None),
        ],
        ..Default::default()
    };
    let cfg = WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        cruise_speed_mps: 13.89,
        ..Default::default()
    };
    for dt in [0.025, 0.05, 0.1] {
        let mut w =
            World::new_with_population(net.clone(), cfg, 11, vec![], &pop, (vec![], 20)).unwrap();
        let (mut last, mut peak) = (13.88, 0.0_f64);
        let mut stopped = false;
        for _ in 0..(32. / dt) as usize {
            w.step(dt).unwrap();
            assert!(w.impacts().is_empty(), "{dt} s step: {:?}", w.impacts());
            if let Some(v) = w.vehicles().iter().find(|v| v.id == 2) {
                peak = peak.max((last - v.speed) / dt);
                last = v.speed;
                stopped |= v.speed < 0.1 && v.pose.position.x > 120.;
                if v.pose.position.x > 142. {
                    break;
                }
            }
        }
        assert!(stopped && last > 2., "did not queue and restart");
        assert!(peak < 4., "peak braking {peak} at step {dt}");
    }
}

#[test]
fn a_shorter_inside_arc_does_not_defer_a_shift_to_the_last_few_metres() {
    let doc = parse_xodr(
        r#"
      <OpenDRIVE><header revMajor="1" revMinor="8"/>
      <road id="bend" length="300" junction="-1">
        <type s="0" type="town"><speed max="50" unit="km/h"/></type>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="300">
          <arc curvature="0.0004"/>
        </geometry></planView>
        <lanes>
          <laneSection s="0"><right>
            <lane id="-1" type="driving"><link><successor id="-1"/></link>
              <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
            <lane id="-2" type="driving"><link><successor id="-2"/></link>
              <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
          </right></laneSection>
          <laneSection s="200"><right>
            <lane id="-1" type="driving"><link><predecessor id="-1"/></link>
              <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
              <roadMark sOffset="0" type="broken" laneChange="both"/>
              <roadMark sOffset="24" type="solid" laneChange="none"/></lane>
            <lane id="-2" type="driving"><link><predecessor id="-2"/></link>
              <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
          </right></laneSection>
        </lanes>
      </road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 1.).unwrap();
    let index = |s, l| {
        net.driving_lanes
            .iter()
            .find(|a| a.key.section_index == s && a.key.lane_id == l)
            .unwrap()
            .index
    };
    let (inside, outside) = (index(0, -1), index(0, -2));
    let (short, exit) = (index(1, -1), index(1, -2));
    let route = |s| {
        net.route_from_position(inside, s, &net.driving_lanes[exit].key)
            .unwrap()
    };
    assert_eq!(route(50.), [inside, outside, exit]);
    // Already too late for the comfortable opening. Keep the legal one.
    assert_eq!(route(195.), [inside, short, exit]);
}

#[test]
fn a_stopped_bus_and_a_car_requesting_each_others_lane_can_exchange_places() {
    use movara_core::simulation::demand::FlowStop;
    let lanes = |first: bool| {
        let link = if first { "successor" } else { "predecessor" };
        let marks = if first {
            r#"<roadMark sOffset="0" type="broken" laneChange="both"/>
               <roadMark sOffset="302.5" type="solid" laneChange="none"/>"#
        } else {
            r#"<roadMark sOffset="0" type="solid" laneChange="none"/>"#
        };
        (-4..0)
            .map(|id| {
                format!(
                    r#"<lane id="{id}" type="driving"><link><{link} id="{id}"/></link>
              <width sOffset="0" a="3.4" b="0" c="0" d="0"/>{marks}</lane>"#
                )
            })
            .collect::<String>()
    };
    let doc = parse_xodr(&format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="a" length="450" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="450"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>{}</right></laneSection>
          <laneSection s="350"><right>{}</right></laneSection></lanes></road></OpenDRIVE>"#,
        lanes(true),
        lanes(false)
    ))
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 1.).unwrap();
    let key = |lane_id, section_index| {
        net.driving_lanes
            .iter()
            .find(|lane| lane.key.lane_id == lane_id && lane.key.section_index == section_index)
            .unwrap()
            .key
            .clone()
    };
    let point = |id, x| Location {
        key: key(id, 0),
        x,
        y: 3.4 * (id as f64 + 0.5),
    };
    let car = |model, start, target, stops| PlacedVehicle {
        name: format!("{model:?}"),
        model: Some(model),
        headsign: None,
        start,
        speed_mps: 0.,
        exit: Some(key(target, 1)),
        stops,
        curb_stop: None,
    };
    // Route 83 crosses three lanes for a left, while the sedan must
    // reach a booking point in the kerb lane before the solid marking.
    let pop = Population {
        vehicles: vec![
            car(VehicleModel::HigerA10, point(-4, 232.54), -1, None),
            car(
                VehicleModel::QinPlusEV,
                point(-3, 232.1),
                -4,
                Some(vec![FlowStop {
                    next_headsign: None,
                    name: None,
                    at: point(-4, 245.1),
                    seconds: 0.,
                }]),
            ),
            car(VehicleModel::Gl8, point(-4, 222.68), -4, None),
        ],
        ..Default::default()
    };
    let cfg = WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        ..Default::default()
    };
    for dt in [0.05, 0.025, 0.1] {
        let mut w =
            World::new_with_population(net.clone(), cfg, 11, vec![], &pop, (vec![], 20)).unwrap();
        for _ in 0..(65. / dt) as usize {
            w.step(dt).unwrap();
            assert!(w.impacts().is_empty(), "{dt} s step: {:?}", w.impacts());
            if w.vehicles().is_empty() {
                break;
            }
        }
        assert!(
            w.vehicles().is_empty(),
            "{dt} s step: {:?}",
            w.vehicles()
                .iter()
                .map(|v| (v.id, v.pose.position))
                .collect::<Vec<_>>()
        );
    }
}
