use movara_core::*;

fn junction(
    traffic_model: TrafficModelPreset,
    right_turn_on_red: bool,
) -> (World, usize, usize, f64) {
    let xml = r#"<OpenDRIVE>
  <header revMajor="1" revMinor="8"/>
  <road id="1" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="-70" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="101" name="sig_s" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals><objects><object id="5" name="StopLine" type="roadMark" s="56" t="-1.75" zOffset="0" hdg="1.5707963267948966" length="3.5" width="0.4"/></objects>
  </road>
  <road id="3" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="10" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="4" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="-70" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="102" name="sig_w" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="102" length="15.707963267948966" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="15.707963267948966"><arc curvature="-0.1"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="103" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="4" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="-10" y="0" hdg="0" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <junction id="10" name="J10">
    <connection id="1" incomingRoad="1" connectingRoad="102" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
    <connection id="2" incomingRoad="4" connectingRoad="103" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
  </junction>
</OpenDRIVE>"#;

    let net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.).unwrap();
    let lane = |id: &str| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.road_id == id)
            .unwrap()
            .index
    };
    let (right, west) = (lane("1"), lane("4"));
    let config = WorldConfig {
        traffic_model,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        ..Default::default()
    };
    let mut w = World::new(net, config, 5).unwrap();
    let jid = w.junction_signals()[0].junction_id;
    w.set_junction_signal(
        jid,
        JunctionTiming {
            right_turn_on_red,
            ..Default::default()
        },
        JunctionSignalOverride::HoldEastWestGreen,
    )
    .unwrap();

    // Finish yellow and all-red clearance before admitting either driver.
    assert!((0..500).any(|_| {
        w.step(0.02).unwrap();
        w.junction_signals()[0].east_west == SignalColor::Green
    }));
    let paint = w
        .network()
        .view
        .pavement_marks
        .iter()
        .find(|m| m.kind == road_layout::PavementKind::StopLine)
        .unwrap();
    let edge = paint.road_s - paint.width / 2.;
    (w, right, west, edge - config.vehicle_length / 2.)
}

#[test]
fn red_holds_the_front_bumper_behind_the_stripe_until_green() {
    for model in [
        TrafficModelPreset::MovaraNative,
        TrafficModelPreset::IdmStandard,
    ] {
        let (mut w, right, _, limit) = junction(model, false);
        let id = w.try_enter_vehicle(right).unwrap().unwrap();
        let mut stopped = 0;
        for _ in 0..900 {
            w.step(0.02).unwrap();
            assert_eq!(w.junction_signals()[0].north_south, SignalColor::Red);
            let c = w.vehicles().iter().find(|c| c.id == id).unwrap();
            assert_eq!(c.lane_index, right);
            let gap = limit - c.s_along_lane;
            assert!(gap >= 0., "{model:?} crossed stop line by {} m", -gap);
            if c.speed < 0.05 && gap < 2. {
                stopped += 1;
            }
        }
        assert!(stopped > 50);
        let signal = &w.junction_signals()[0];
        w.set_junction_signal(
            signal.junction_id,
            signal.timing.clone(),
            JunctionSignalOverride::HoldNorthSouthGreen,
        )
        .unwrap();
        assert!((0..600).any(|_| {
            w.step(0.02).unwrap();
            let car = w.vehicles().iter().find(|v| v.id == id).unwrap();
            if w.junction_signals()[0].north_south == SignalColor::Red {
                assert_eq!(car.lane_index, right);
                assert!(limit - car.s_along_lane >= 0.);
            }
            car.lane_index != right
        }));
    }
}

#[test]
fn red_turn_waits_for_through_traffic_then_merges_behind_it() {
    let (mut w, right, west, limit) = junction(TrafficModelPreset::IdmStandard, true);
    let turn = w.try_enter_vehicle(right).unwrap().unwrap();
    let (mut crossed, mut clear, mut waited, mut moving) = (false, false, false, false);
    let mut other = None;
    let footprint = Footprint::Rectangle {
        length: WorldConfig::default().vehicle_length,
        width: WorldConfig::default().vehicle_width,
    };
    for tick in 0..1100 {
        if tick == 200 {
            other = Some(w.try_enter_vehicle(west).unwrap().unwrap());
        }
        w.step(0.02).unwrap();
        let signal = &w.junction_signals()[0];
        assert_eq!(
            (signal.north_south, signal.east_west),
            (SignalColor::Red, SignalColor::Green)
        );
        let c = w.vehicles().iter().find(|c| c.id == turn).unwrap();
        let road = |v: &Vehicle| w.network().driving_lanes[v.lane_index].key.road_id.as_str();
        if let Some(id) = other {
            if let Some(p) = w.vehicles().iter().find(|v| v.id == id) {
                assert!(!contact::footprints_overlap(
                    footprint, c.pose, footprint, p.pose
                ));
                crossed |= road(p) == "103";
                clear |= crossed && road(p) == "3";
                waited |= road(p) == "103"
                    && c.speed < 0.05
                    && (0.0..2.).contains(&(limit - c.s_along_lane));
            } else {
                assert!(clear);
            }
        }
        if !clear {
            assert_eq!(c.lane_index, right);
            assert!(c.s_along_lane <= limit);
        }
        if moving {
            assert!(c.speed > 0.1, "car stopped again after release");
        }
        moving |= c.s_along_lane > limit && c.lane_index == right;
        if road(c) == "3" {
            assert!(waited && clear && moving);
            return;
        }
    }
    panic!("the red-turn movement never reached the common exit");
}

#[test]
fn carla_tm_consumes_the_selected_connectors_in_order() {
    let (mut world, _, west, _) = junction(TrafficModelPreset::CarlaTm, false);
    let id = world.try_enter_vehicle(west).unwrap().unwrap();
    let lane = |road: &str| {
        world
            .network()
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == road)
            .unwrap()
            .index
    };
    let (connector, exit) = (lane("103"), lane("3"));
    world.set_carla_tm_route(id, &[connector, exit]).unwrap();
    // An invalid replacement must leave the committed route intact.
    assert!(world.set_carla_tm_route(id, &[exit]).is_err());
    let mut crossed = false;
    for _ in 0..1500 {
        let car = world
            .vehicles()
            .iter()
            .find(|vehicle| vehicle.id == id)
            .unwrap();
        if car.lane_index == connector {
            assert!(car.carla_tm_route().eq([exit]));
            crossed = true;
        } else if car.lane_index == exit {
            assert!(crossed && car.carla_tm_route().next().is_none());
            return;
        } else {
            assert_eq!(car.lane_index, west);
            assert!(car.carla_tm_route().eq([connector, exit]));
        }
        world.step(0.02).unwrap();
    }
    panic!("CARLA TM did not finish the specified movement");
}
