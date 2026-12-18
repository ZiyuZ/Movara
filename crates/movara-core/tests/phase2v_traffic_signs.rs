use movara_core::{
    OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset, parse_xodr,
};

fn road(id: u32, x: f64, y: f64, heading: f64, signs: &str) -> String {
    format!(
        r#"<road id="{id}" length="140" junction="-1" rule="RHT">
      <planView><geometry s="0" x="{x}" y="{y}" hdg="{heading}" length="140"><line/></geometry></planView>
      <lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
      <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>
      </laneSection></lanes><signals>{signs}</signals></road>"#
    )
}

fn flow(roads: String, count: usize, model: TrafficModelPreset) -> OpenWorldTraffic {
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8" name="Signs"/>{roads}</OpenDRIVE>"#
    );
    let net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 1.0).unwrap();
    OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: count,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            traffic_model: model,
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

fn single(signs: &str, model: TrafficModelPreset) -> OpenWorldTraffic {
    flow(road(1, 0.0, 0.0, 0.0, signs), 1, model)
}

const MODELS: [TrafficModelPreset; 4] = [
    TrafficModelPreset::IdmStandard,
    TrafficModelPreset::Krauss,
    TrafficModelPreset::Gipps,
    TrafficModelPreset::CarlaTm,
];

#[test]
fn native_entry_can_stop_at_a_sign_just_inside_the_network() {
    let mut sim = flow(
        road(
            1,
            0.,
            0.,
            0.,
            r#"<signal id="s" type="206" s="5.2" t="0" zOffset="0" dynamic="no" orientation="+"/>"#,
        ),
        0,
        TrafficModelPreset::MovaraNative,
    );
    let entry = sim.network().entry_lanes[0];
    sim.try_enter_vehicle(entry).unwrap().unwrap();
    let mut stopped = false;
    for _ in 0..500 {
        sim.step(0.02).unwrap();
        let car = &sim.vehicles()[0];
        stopped |= car.speed < 0.05 && (2.4..=3.05).contains(&car.s_along_lane);
        if car.s_along_lane > 6. {
            assert!(stopped, "car crossed the stop sign without stopping");
            return;
        }
    }
    panic!("entry did not resume after yielding");
}

#[test]
fn stop_once_before_line_then_resume_for_each_model() {
    for model in MODELS {
        let mut sim = single(
            r#"<signal id="s" type="206" s="55" t="0" zOffset="0" dynamic="no" orientation="+"/>"#,
            model,
        );
        let mut stationary = 0;
        let mut passed = false;
        for _ in 0..600 {
            sim.step(0.05).unwrap();
            let car = &sim.vehicles()[0];
            if car.speed < 1e-6 && (52.15..=52.81).contains(&car.s_along_lane) {
                stationary += 1;
            }
            if car.s_along_lane > 65.0 {
                passed = true;
                break;
            }
        }
        assert!(
            passed && (20..=50).contains(&stationary),
            "{model:?} passed={passed} stationary={stationary} {:?}",
            sim.vehicles()[0]
        );
    }
}

#[test]
fn speed_cap_changes_at_sign_and_is_replaced() {
    for model in MODELS {
        let mut sim = single(
            r#"
          <signal id="b" type="274" s="75" t="0" zOffset="0" dynamic="no" orientation="+" value="36" unit="km/h"/>
          <signal id="a" type="274" s="45" t="0" zOffset="0" dynamic="no" orientation="+" value="18" unit="km/h"/>"#,
            model,
        );
        assert!(sim.vehicles()[0].speed > 8.0);
        let mut capped = false;
        let mut resumed = false;
        for _ in 0..500 {
            sim.step(0.05).unwrap();
            let car = &sim.vehicles()[0];
            if (45.0..75.0).contains(&car.s_along_lane) {
                assert!(car.speed <= 5.0 + 1e-8);
                capped = true;
            }
            if car.s_along_lane > 105.0 {
                resumed = car.speed > 6.0 && car.speed <= 10.0;
                break;
            }
        }
        assert!(capped && resumed, "{model:?}");
    }
}

#[test]
fn flashing_beacon_slows_approach_without_mandatory_stop() {
    let mut sim = single(
        r#"<signal id="w" type="1000008" s="50" t="0" zOffset="0" dynamic="yes" orientation="+"/>"#,
        MODELS[0],
    );
    for _ in 0..400 {
        sim.step(0.05).unwrap();
        let car = &sim.vehicles()[0];
        assert!(car.speed > 0.0);
        if (38.0..62.0).contains(&car.s_along_lane) {
            assert!(car.speed <= 8.0);
        }
        if car.s_along_lane > 90.0 {
            assert!(car.speed > 8.0);
            return;
        }
    }
    panic!("did not clear warning zone");
}

#[test]
fn yield_sign_overrides_id_at_crossing() {
    for signed in [0, 1] {
        let sign =
            r#"<signal id="y" type="205" s="42" t="0" zOffset="0" dynamic="no" orientation="+"/>"#;
        let mut signs = ["", ""];
        signs[signed] = sign;
        let roads = road(1, 0.0, 1.75, 0.0, signs[0])
            + &road(2, 48.25, -50.0, std::f64::consts::FRAC_PI_2, signs[1]);
        let mut sim = flow(roads, 2, MODELS[0]);
        let mut order = Vec::new();
        for _ in 0..300 {
            sim.step(0.05).unwrap();
            for car in sim.vehicles() {
                if car.s_along_lane > 50.0 && !order.contains(&car.lane_index) {
                    order.push(car.lane_index);
                }
            }
            if order.len() == 2 {
                break;
            }
        }
        assert_eq!(order, [1 - signed, signed]);
    }
}

fn reverse_sections(signs: &str) -> String {
    format!(
        r#"<road id="1" length="140" junction="-1" rule="RHT">
      <planView><geometry s="0" x="0" y="0" hdg="0" length="140"><line/></geometry></planView>
      <lanes>
        <laneSection s="0"><left><lane id="1" type="driving"><link><successor id="1"/></link>
          <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></left><center><lane id="0" type="none"/></center></laneSection>
        <laneSection s="70"><left><lane id="1" type="driving"><link><predecessor id="1"/></link>
          <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></left><center><lane id="0" type="none"/></center></laneSection>
      </lanes><signals>{signs}</signals></road>"#
    )
}

#[test]
fn reverse_lane_stops_before_entering_signed_successor() {
    let roads = reverse_sections(
        r#"<signal id="s" type="206" s="69.996" t="0" zOffset="0" dynamic="no" orientation="-"/>"#,
    );
    let mut sim = flow(roads, 1, MODELS[0]);
    let mut waiting = 0;
    for _ in 0..500 {
        sim.step(0.05).unwrap();
        let car = &sim.vehicles()[0];
        if car.speed == 0.0 {
            assert!((72.19..73.0).contains(&car.pose.position.x));
            waiting += 1;
        }
        if car.pose.position.x < 60.0 {
            assert!(waiting >= 20);
            return;
        }
    }
    panic!("car never entered the successor");
}

#[test]
fn reverse_limit_survives_section_change_and_ignores_opposite_sign() {
    let roads = reverse_sections(
        r#"
        <signal id="a" type="274" s="100" t="0" zOffset="0" dynamic="no" orientation="-" unit="m/s" value="5"/>
        <signal id="b" type="274" s="58" t="0" zOffset="0" dynamic="no" orientation="+" unit="m/s" value="1"/>"#,
    );
    let mut sim = flow(roads, 1, MODELS[0]);
    for _ in 0..600 {
        sim.step(0.05).unwrap();
        let car = &sim.vehicles()[0];
        if car.pose.position.x <= 100.0 {
            assert!(car.speed <= 5.0);
        }
        if car.pose.position.x < 40.0 {
            assert!(car.speed > 4.0);
            return;
        }
    }
    panic!("car never cleared second section");
}

#[test]
fn explicit_lane_range_leaves_parallel_lane_unrestricted() {
    let roads = road(1,0.0,0.0,0.0,r#"<signal id="a" type="274" s="0" t="0" zOffset="0" dynamic="no" orientation="+" unit="m/s" value="4">
        <validity fromLane="-1" toLane="-1"/></signal>"#)
        .replace("</right>",r#"<lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>"#);
    let sim = flow(roads, 2, MODELS[0]);
    assert_eq!(sim.vehicles().len(), 2);
    for car in sim.vehicles() {
        let id = sim.network().driving_lanes[car.lane_index].key.lane_id;
        assert_eq!(car.speed <= 4.0, id == -1);
    }
}

#[test]
fn scenario_basic_stops_on_the_approach_before_the_connector() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/maps/ScenarioBasic/ScenarioBasic.xodr");
    if !file.exists() {
        return;
    }
    let mut net =
        RoadNetwork::from_opendrive(&movara_core::parse_xodr_file(&file).unwrap(), 2.5).unwrap();
    let marker = net
        .signals
        .iter()
        .find(|m| m.sign == Some(movara_core::TrafficSign::Stop))
        .unwrap();
    let connector = marker.lane_indices[0];
    let approach = net.driving_lanes[connector].predecessors[0];
    let length = net.driving_lanes[approach].length;
    net.entry_lanes = vec![approach];
    let mut sim = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    assert_eq!(sim.vehicles()[0].lane_index, approach);
    let mut stationary = 0;
    for _ in 0..1600 {
        sim.step(0.05).unwrap();
        let car = &sim.vehicles()[0];
        if car.lane_index == connector {
            assert!(stationary >= 20);
            return;
        }
        if car.speed == 0.0 && (2.1..2.9).contains(&(length - car.s_along_lane)) {
            stationary += 1;
        }
    }
    panic!("car did not enter the signed connector");
}

#[test]
fn referenced_stop_applies_on_approach_without_duplicating_the_post() {
    let approach = road(
        1,
        0.,
        0.,
        0.,
        r#"<signalReference id="post" s="55" t="0" orientation="-">
        <validity fromLane="-1" toLane="-1"/></signalReference>"#,
    );
    let post = road(
        2,
        0.,
        20.,
        0.,
        r#"<signal id="post" country="OpenDRIVE" type="206" s="7" t="1" zOffset="2" dynamic="no" orientation="+">
        <validity fromLane="0" toLane="0"/></signal>"#,
    );
    let mut sim = flow(approach + &post, 1, TrafficModelPreset::CarlaTm);
    let markers = &sim.network().signals;
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0].road_s, 7.);
    assert!(markers[0].lane_indices.is_empty());
    assert_eq!(markers[0].references[0].lane_indices, vec![0]);
    assert_eq!(markers[0].references[0].road_s, 55.);
    let mut stopped = 0;
    for _ in 0..600 {
        sim.step(0.05).unwrap();
        let car = &sim.vehicles()[0];
        assert_eq!(car.lane_index, 0);
        if car.speed == 0. && (52.15..=52.81).contains(&car.s_along_lane) {
            stopped += 1;
        }
        if car.s_along_lane > 65. {
            assert!((20..=50).contains(&stopped));
            return;
        }
    }
    panic!("vehicle failed to resume");
}

#[test]
fn unresolved_signal_reference_is_an_import_error() {
    let road = road(
        1,
        0.,
        0.,
        0.,
        r#"<signalReference id="missing" s="3" t="0" orientation="+"/>"#,
    );
    let xml = format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{road}</OpenDRIVE>"#);
    let error = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 1.).unwrap_err();
    assert!(error.to_string().contains("unknown signal missing"));
}
