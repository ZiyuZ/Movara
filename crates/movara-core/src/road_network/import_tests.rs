//! Check the compiled network against the source XML and observed movement.
use super::*;
use crate::opendrive::parse_xodr;
use std::collections::BTreeMap;

fn compile(roads: &str) -> Result<RoadNetwork, CoreError> {
    let xml = format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{roads}</OpenDRIVE>"#);
    RoadNetwork::from_opendrive(&parse_xodr(&xml)?, 2.)
}

fn traffic(network: RoadNetwork, cars: usize, walkers: usize) -> OpenWorldTraffic {
    OpenWorldTraffic::new(
        network,
        TrafficFlowConfig {
            target_vehicle_count: cars,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(walkers),
            cruise_speed_mps: 25.,
            heterogeneity: 0.,
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

#[test]
fn town10_speed_and_sidewalk_connections_match_source() {
    let xml = include_str!("../../../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.5).unwrap();
    let doc = roxmltree::Document::parse(xml).unwrap();
    let roads: BTreeMap<_, _> = doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("road"))
        .map(|n| (n.attribute("id").unwrap(), n))
        .collect();
    let mut counts = BTreeMap::new();
    for (&id, road) in &roads {
        for speed in road
            .children()
            .filter(|n| n.has_tag_name("type"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("speed"))
        {
            assert_eq!(speed.attribute("unit"), Some("mph"));
            let mph: u32 = speed.attribute("max").unwrap().parse().unwrap();
            for lane in net.driving_lanes.iter().filter(|l| l.key.road_id == id) {
                *counts.entry(mph).or_insert(0) += 1;
                let expected = f64::from(mph) * 1609.344 / 3600.;
                assert!((lane.speed_limit_at(0.) - expected).abs() < 1e-9);
                assert!((lane.speed_limit_at(lane.length) - expected).abs() < 1e-9);
            }
        }
    }
    assert_eq!(counts, BTreeMap::from([(40, 70), (50, 16)]));

    // Isolate movement across sidewalk seams from optional crosswalk choices.
    net.crosswalks.clear();
    let indices: BTreeMap<_, _> = net
        .sidewalk_keys
        .iter()
        .enumerate()
        .map(|(i, k)| ((k.road_id.clone(), k.lane_id.to_string()), i))
        .collect();
    let mut world = traffic(net, 0, 1);
    let mut walked = 0;
    for link in doc.descendants().filter(|n| n.has_tag_name("laneLink")) {
        let c = link.parent().unwrap();
        let road = roads[c.attribute("connectingRoad").unwrap()];
        let lane = road
            .descendants()
            .find(|n| n.has_tag_name("lane") && n.attribute("id") == link.attribute("to"))
            .unwrap();
        if lane.attribute("type") != Some("sidewalk") {
            continue;
        }
        let incoming = indices[&(
            c.attribute("incomingRoad").unwrap().into(),
            link.attribute("from").unwrap().into(),
        )];
        let connector = indices[&(
            c.attribute("connectingRoad").unwrap().into(),
            link.attribute("to").unwrap().into(),
        )];
        let (entry, exit) = if c.attribute("contactPoint") == Some("start") {
            ("predecessor", "successor")
        } else {
            ("successor", "predecessor")
        };
        let road_end = |name: &str| {
            road.children()
                .find(|n| n.has_tag_name("link"))
                .unwrap()
                .children()
                .find(|n| n.has_tag_name(name))
                .unwrap()
        };
        let outgoing = indices[&(
            road_end(exit).attribute("elementId").unwrap().into(),
            lane.descendants()
                .find(|n| n.has_tag_name(exit))
                .unwrap()
                .attribute("id")
                .unwrap()
                .into(),
        )];
        // In right-hand traffic negative lane IDs follow increasing road s.
        let at_end = (road_end(entry).attribute("contactPoint") == Some("end"))
            == link.attribute("from").unwrap().starts_with('-');
        let mut edge = [
            SidewalkEnd {
                path: incoming,
                at_end,
            },
            SidewalkEnd {
                path: connector,
                at_end: (entry == "successor") == link.attribute("to").unwrap().starts_with('-'),
            },
        ];
        edge.sort();
        assert!(world.network.sidewalk_links.contains(&edge));
        let p = &mut world.pedestrians[0];
        let path = &world.sidewalks[incoming];
        p.sidewalk_index = incoming;
        p.direction = if at_end { 1. } else { -1. };
        p.s_along_path = if at_end { path.length() - 0.01 } else { 0.01 };
        p.pose = path.walk_pose(p.s_along_path, p.direction).unwrap();
        p.behavior = PedestrianBehaviorState::SidewalkWalk {
            waypoint_index: incoming,
        };
        p.walk = Default::default();
        p.speed = p.walk.pace;
        world.pedestrians = world.advance_pedestrians(&world.signals, 0.05).unwrap();
        assert_eq!(
            world.pedestrians[0].sidewalk_index, connector,
            "from {incoming}"
        );
        for _ in 0..2000 {
            world.pedestrians = world.advance_pedestrians(&world.signals, 0.05).unwrap();
            if world.pedestrians[0].sidewalk_index != connector {
                break;
            }
        }
        assert_eq!(
            world.pedestrians[0].sidewalk_index, outgoing,
            "via {connector}"
        );
        walked += 1;
    }
    assert_eq!(walked, 28);
}

const SEGMENTS: &str = r#"<road id="1" length="120" junction="-1">
    <type s="0" type="town"><speed max="36" unit="km/h"/></type>
    <type s="30" type="town"><speed max="5"/></type>
    <type s="60" type="town"><speed max="9"/></type>
    <planView><geometry s="0" x="0" y="0" hdg="0" length="120"><line/></geometry></planView>
    <lanes><laneSection s="0">
    <left><lane id="1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>
    <speed sOffset="45" max="7"/><speed sOffset="70" max="18" unit="km/h"/></lane></left>
    <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>
    </laneSection></lanes></road>"#;

#[test]
fn speed_boundaries_follow_reference_s_in_both_directions() {
    let net = compile(SEGMENTS).unwrap();
    let lane = |id| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.lane_id == id)
            .unwrap()
    };
    for (s, forward, backward) in [
        (0., 10., 10.),
        (29.99, 10., 10.),
        (30., 5., 5.),
        (45., 5., 7.),
        (60., 9., 7.),
        (70., 9., 5.),
        (120., 9., 5.),
    ] {
        assert_eq!(lane(-1).speed_limit_at(s), forward);
        assert_eq!(lane(1).speed_limit_at(120. - s), backward);
    }
    for invalid in ["-1", "NaN", "inf"] {
        assert!(compile(&SEGMENTS.replace("max=\"36\"", &format!("max=\"{invalid}\""))).is_err());
    }
    assert!(compile(&SEGMENTS.replace("km/h", "knots")).is_err());
    assert!(compile(&SEGMENTS.replace("sOffset=\"70\"", "sOffset=\"120\"")).is_err());
}

#[test]
fn motorist_brakes_for_road_type_change_then_accelerates() {
    let road = format!(
        "{}{}",
        SEGMENTS.split_once("<left>").unwrap().0,
        SEGMENTS.split_once("</left>").unwrap().1
    );
    let mut world = traffic(compile(&road).unwrap(), 1, 0);
    let mut observed = [false; 3];
    for _ in 0..500 {
        let v = &world.vehicles()[0];
        let s = v.s_along_lane;
        if s < 10. && v.speed > 9.9 {
            observed[0] = true;
        }
        if (25.0..30.).contains(&s) && v.speed < 9. {
            observed[1] = true;
        }
        if (30.0..60.).contains(&s) {
            assert!(v.speed <= 5.01, "{s} {}", v.speed);
        }
        if s > 70. && v.speed > 6. {
            observed[2] = true;
            break;
        }
        world.step(0.05).unwrap();
    }
    assert_eq!(observed, [true; 3]);
}

#[test]
fn junction_only_sidewalk_links_keep_both_branches_and_exclude_nearer_path() {
    let road = |id: u32, x: f64, j: i32, link: &str| {
        format!(
            r#"
        <road id="{id}" junction="{j}" length="20">{link}
        <planView><geometry s="0" x="{x}" y="0" hdg="0" length="20"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road>"#
        )
    };
    let roads = [
        road(1,0.,-1,r#"<link><successor elementType="junction" elementId="7"/></link>"#),
        road(2,20.,-1,""),road(3,20.1,7,""),road(4,20.2,7,""),
        r#"<junction id="7">
        <connection id="1" incomingRoad="1" connectingRoad="3" contactPoint="start"><laneLink from="-2" to="-2"/></connection>
        <connection id="2" incomingRoad="1" connectingRoad="4" contactPoint="start"><laneLink from="-2" to="-2"/></connection>
        </junction>"#.into()
    ].concat();
    let net = compile(&roads).unwrap();
    let paths = walking::connect_sidewalks(&net).unwrap();
    assert_eq!(paths[0].exits[1], [(2, 1.), (3, 1.)]);
    assert_eq!(paths[2].exits[0], [(0, -1.)]);
    assert_eq!(paths[3].exits[0], [(0, -1.)]);
    assert!(paths[1].exits[0].is_empty());
    let mut world = traffic(net, 0, 1);
    let p = &mut world.pedestrians[0];
    p.sidewalk_index = 0;
    p.behavior = PedestrianBehaviorState::SidewalkWalk { waypoint_index: 0 };
    p.s_along_path = 18.;
    p.direction = 1.;
    p.pose = world.sidewalks[0].walk_pose(18., 1.).unwrap();
    let id = p.id;
    let target = SidewalkPosition { sidewalk: 2, s: 4. };
    world.set_pedestrian_destination(id, Some(target)).unwrap();
    assert!(
        world
            .set_pedestrian_destination(id, Some(SidewalkPosition { sidewalk: 1, s: 1. }))
            .is_err()
    );
    for _ in 0..150 {
        world.step(0.05).unwrap();
        if world.pedestrians[0].has_arrived() {
            break;
        }
    }
    assert_eq!(world.pedestrians[0].sidewalk_index, 2);
    assert_eq!(world.pedestrians[0].s_along_path, 4.);
    assert!(world.pedestrians[0].has_arrived());
    assert!(compile(&roads.replace("x=\"20.1\"", "x=\"21\"")).is_err());
}

#[test]
fn lane_override_ends_at_section_and_posted_speed_has_priority() {
    let net = compile(r#"<road id="1" length="100" junction="-1">
        <type s="0" type="town"><speed max="12"/></type>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
        <lanes>
        <laneSection s="0"><right><lane id="-1" type="driving">
        <link><successor id="-1"/></link><width sOffset="0" a="3" b="0" c="0" d="0"/>
        <speed sOffset="20" max="8"/></lane></right></laneSection>
        <laneSection s="50"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3" b="0" c="0" d="0"/>
        <speed sOffset="10" max="5"/></lane></right></laneSection></lanes>
        <signals><signal id="b" type="274" s="75" t="0" zOffset="0" dynamic="no" orientation="+" value="36" unit="km/h"/></signals>
        </road>"#).unwrap();
    let signs = signs::LaneSigns::build(&net).unwrap();
    assert_eq!(net.driving_lanes[0].speed_limit_at(49.), 8.);
    let second = &net.driving_lanes[1];
    assert_eq!(signs[1].limit_at(second, 0.), 12.);
    assert_eq!(signs[1].limit_at(second, 10.), 5.);
    assert_eq!(signs[1].limit_at(second, 25.), 10.);
}

#[test]
fn through_routes_exclude_zero_speed_intervals_even_when_the_entry_is_open() {
    let net = compile(&SEGMENTS.replace("max=\"5\"", "max=\"0\"")).unwrap();
    let lane = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -1)
        .unwrap();
    assert!(!net.is_motor_entry(lane.index));
    assert!(!lane.can_traverse_from(29.));
    assert!(lane.can_traverse_from(60.));
}

#[test]
fn unknown_and_unrestricted_limits_remain_distinct() {
    use crate::road_layout::RoadSpeed;
    let xml = format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{SEGMENTS}</OpenDRIVE>"#)
        .replace("max=\"5\"", "max=\"undefined\"")
        .replace("max=\"9\"", "max=\"no limit\"");
    let map = parse_xodr(&xml).unwrap();
    assert_eq!(
        map.layout.roads[0].types[1].speed,
        Some(RoadSpeed::Undefined)
    );
    assert_eq!(
        map.layout.roads[0].types[2].speed,
        Some(RoadSpeed::Unlimited)
    );
    assert!(RoadNetwork::from_opendrive(&map, 2.).is_err());
    // An overriding lane rule can cover the entire unrestricted interval.
    let covered = SEGMENTS
        .replace("max=\"36\"", "max=\"no limit\"")
        .replace("<width", r#"<speed sOffset="0" max="6"/><width"#);
    let net = compile(&covered).unwrap();
    assert!(
        net.driving_lanes
            .iter()
            .all(|l| l.speed_limit_at(if l.road_s_direction > 0. {
                0.
            } else {
                l.length
            }) == 6.)
    );
}
