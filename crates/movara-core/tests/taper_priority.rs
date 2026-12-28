//! Motorway on-ramp with a smooth, 100 m wide-to-zero transition.
use movara_core::{
    RoadNetwork, TrafficModelPreset, VehicleModel, World, WorldConfig, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};

#[test]
fn abreast_at_speed_the_disappearing_lane_gives_way_before_the_overlap() {
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
      <road id="a" length="100" junction="-1">
       <link><successor elementType="road" elementId="b" contactPoint="start"/></link>
       <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
       <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving">
         <link><successor id="-1"/></link>
         <width sOffset="0" a="3.55" b="0" c="0" d="0"/>
         <speed sOffset="0" max="22.22" unit="m/s"/>
        </lane>
        <lane id="-2" type="driving">
         <width sOffset="0" a="3.55" b="0" c="-0.001065" d="0.0000071"/>
         <speed sOffset="0" max="22.22" unit="m/s"/>
         <userData code="movara.transition">
            <taper wide="0" tip="100" mode="shared"/><successor id="-1"/>
         </userData>
        </lane>
       </right></laneSection></lanes>
      </road>
      <road id="b" length="300" junction="-1">
       <link><predecessor elementType="road" elementId="a" contactPoint="end"/></link>
       <planView><geometry s="0" x="100" y="0" hdg="0" length="300"><line/></geometry></planView>
       <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving">
         <link><predecessor id="-1"/></link>
         <width sOffset="0" a="3.55" b="0" c="0" d="0"/>
         <speed sOffset="0" max="22.22" unit="m/s"/>
        </lane>
       </right></laneSection></lanes>
      </road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let car = |lane, x, y, speed, model| {
        let spec = net
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == lane && l.key.road_id == "a")
            .unwrap();
        PlacedVehicle {
            model: Some(model),
            headsign: None,
            name: format!("Lane {lane}"),
            start: Location {
                key: spec.key.clone(),
                x,
                y,
            },
            speed_mps: speed,
            exit: None,
            stops: None,
            curb_stop: None,
        }
    };
    for reverse in [false, true] {
        let mut pop = Population {
            vehicles: vec![
                car(-2, 4.45, -5.31, 20.54, VehicleModel::ModelY),
                car(-1, 4.2, -1.775, 20.8, VehicleModel::Gl8),
            ],
            ..Default::default()
        };
        if reverse {
            pop.vehicles.reverse();
        }
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            cruise_speed_mps: 22.22,
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            ..Default::default()
        };
        let mut w =
            World::new_with_population(net.clone(), cfg, 11, vec![], &pop, (vec![], 20)).unwrap();
        for _ in 0..240 {
            w.step(0.05).unwrap();
            assert!(w.impacts().is_empty());
        }
        let rows = w.vehicles();
        assert_eq!(rows.len(), 2);
        let main = usize::from(!reverse);
        let ramp = rows[1 - main].pose.position.x;
        assert!(ramp > 100. && rows[main].pose.position.x - ramp > 5.);
    }
}

#[test]
fn direct_junction_carries_both_paths_at_a_shared_tip() {
    // The outer lane becomes zero-width at s=100. The junction has just
    // one physical contact in each direction. There is no physical lane
    // -2 to contact beyond the merge and no extra lane +2 before the fan.
    let side = |tag, id: i32, wide| {
        let mut lanes = format!(
            r#"<{tag}><lane id="{id}" type="driving">
            <width sOffset="0" a="3.55" b="0" c="0" d="0"/></lane>"#
        );
        if wide {
            lanes.push_str(&format!(
                r#"<lane id="{}" type="driving">
                <width sOffset="0" a="3.55" b="0" c="-0.001065" d="0.0000071"/>
                <userData code="movara.transition">
                  <taper wide="0" tip="100" mode="shared"/>
                </userData>
            </lane>"#,
                2 * id
            ));
        }
        format!("{lanes}</{tag}>")
    };
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>"#);
    for (i, x, link) in [(1, 0, "successor"), (2, 100, "predecessor")] {
        xml.push_str(&format!(r#"<road id="{i}" length="100" junction="-1">
            <link><{link} elementType="junction" elementId="6"/></link>
            <planView><geometry s="0" x="{x}" y="0" hdg="0" length="100"><line/></geometry></planView>
            <lanes><laneSection s="0">{}{}</laneSection></lanes>
        </road>"#,side("left",1,i==1),side("right",-1,i==1)));
    }
    xml.push_str(
        r#"<junction id="6" type="direct">
        <connection id="0" incomingRoad="1" linkedRoad="2" contactPoint="start">
            <laneLink from="-1" to="-1"/>
        </connection>
        <connection id="1" incomingRoad="2" linkedRoad="1" contactPoint="end">
            <laneLink from="1" to="1"/>
        </connection>
    </junction></OpenDRIVE>"#,
    );
    let net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 1.).unwrap();
    let lane = |road, id| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.road_id == road && l.key.lane_id == id)
            .unwrap()
    };
    let through = lane("2", -1);
    let approach = lane("2", 1);
    for id in [1, 2] {
        let left = lane("1", id);
        let right = lane("1", -id);
        assert_eq!(left.predecessors, [approach.index]);
        assert!(approach.successors.contains(&left.index));
        assert_eq!(right.successors, [through.index]);
        assert!(through.predecessors.contains(&right.index));
        assert!(!net.exit_lanes.contains(&right.index));
        assert!(!net.entry_lanes.contains(&left.index));
        for path in [left, right] {
            let strip = net
                .view
                .road_surfaces
                .iter()
                .find(|s| s.key == path.key)
                .unwrap();
            if id == 2 {
                let travel = strip.travel_path.as_ref().unwrap();
                assert_eq!(travel, &path.polyline);
                let tip = if path.key.lane_id > 0 {
                    travel[0]
                } else {
                    *travel.last().unwrap()
                };
                assert!((tip.x - 100.).abs() < 1e-6);
                assert!((tip.y.abs() - 1.775).abs() < 1e-6);
            } else {
                assert!(strip.travel_path.is_none());
            }
        }
    }
}
