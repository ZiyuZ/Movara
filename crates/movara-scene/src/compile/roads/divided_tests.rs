//! Split carriageways under a bridge meeting a single cross street.
use super::*;
use crate::model::{DividedRoad, ReferenceControl};
use movara_core::road_layout::{LaneTaper, TaperMode};

fn carriageway(id: i64, sign: f64) -> AuthoredRoad {
    let mut road = crate::straight_road(
        id,
        [-130. * sign, -10. * sign],
        [130. * sign, -10. * sign],
        true,
    )
    .unwrap();
    road.auto_junctions = false;
    road.reference_controls.push(ReferenceControl {
        s: 130.,
        dx: 0.,
        dy: 0.,
    });
    let section = &mut road.lane_sections[0];
    section.left.remove(0);
    section.left[0].id = 1;
    let mut cycle = lane(-3, true);
    cycle.lane_type = "biking".into();
    cycle.widths[0].a = 2.6;
    section.right[1].id = -4;
    section.right.insert(1, lane(-2, true));
    section.right.insert(2, cycle);
    road
}

#[test]
fn imported_corridor_has_four_outside_corners_and_two_through_cycle_paths() {
    let a = carriageway(1, 1.);
    let b = carriageway(2, -1.);
    let cross = crate::straight_road(3, [0., -130.], [0., 130.], true).unwrap();
    assert!(can_intersect_import(&a) && can_intersect_import(&b));
    let mut invalid = a.clone();
    invalid.lane_sections[0].right[1].lane_type = "biking".into();
    assert!(!can_intersect_import(&invalid));
    for roads in [vec![a.clone(), b.clone(), cross.clone()], vec![cross, b, a]] {
        let layout = ProjectLayout {
            name: "Divided".into(),
            roads,
            divided_roads: vec![DividedRoad {
                forward: "1".into(),
                reverse: "2".into(),
                median: 20.,
            }],
            ..Default::default()
        };
        let mut ids = JunctionIds::default();
        ids.refresh(&layout, false).unwrap();
        let built = resolve(&layout, &Default::default(), &ids).unwrap();
        assert_eq!(built.junctions.len(), 1);
        let corners: Vec<_> = built
            .roads
            .iter()
            .filter(|r| r.name == "Sidewalk corner")
            .collect();
        assert_eq!(corners.len(), 4);
        for link in corners {
            assert!(
                link.id.contains("3:") || link.id.contains("3@1:"),
                "{}",
                link.id
            );
        }
        let paths: Vec<_> = built
            .roads
            .iter()
            .filter(|r| {
                r.junction_id.is_some() && r.lane_sections[0].right[0].lane_type == "biking"
            })
            .collect();
        assert_eq!(paths.len(), 2);
        for link in paths {
            let (from, to) = link.id.split_once('>').unwrap();
            assert_eq!(from.chars().next(), to.chars().next());
        }
        movara_core::RoadNetwork::from_layout(&built, 1.).unwrap();
    }
}

#[test]
fn through_cycle_path_matches_both_edges_of_an_asymmetric_junction() {
    let mut road = crate::straight_road(1, [-100., 0.], [100., 0.], true).unwrap();
    let cross = crate::straight_road(2, [0., -100.], [0., 100.], true).unwrap();
    let mut extra = lane(-2, true);
    extra.tapers.push(LaneTaper {
        tip: 92.5,
        wide: 107.5,
        mode: TaperMode::Shared,
    });
    let mut bike = lane(-3, true);
    bike.lane_type = "biking".into();
    bike.widths[0].a = 2.5;
    let side = &mut road.lane_sections[0].right;
    side[1].id = -4;
    side.insert(1, extra);
    side.insert(2, bike);
    let layout = ProjectLayout {
        name: "Crossing".into(),
        roads: vec![road, cross],
        ..Default::default()
    };
    let mut ids = JunctionIds::default();
    ids.refresh(&layout, false).unwrap();
    let built = resolve(&layout, &Default::default(), &ids).unwrap();
    let net = movara_core::RoadNetwork::from_layout(&built, 0.5).unwrap();
    let path = net
        .driving_lanes
        .iter()
        .find(|l| l.bicycle_only && l.is_junction_lane)
        .unwrap();
    assert_eq!(path.predecessors.len(), 1);
    assert_eq!(path.successors.len(), 1);
    let incoming = &net.driving_lanes[path.predecessors[0]];
    let outgoing = &net.driving_lanes[path.successors[0]];
    assert!(incoming.bicycle_only && outgoing.bicycle_only);
    let start = net.sample_lane_pose(path.index, 0.).unwrap();
    let end = net.sample_lane_pose(path.index, path.length).unwrap();
    assert!(start.position.y - end.position.y > 3.);
    for (a, b) in [
        (
            start,
            net.sample_lane_pose(incoming.index, incoming.length)
                .unwrap(),
        ),
        (end, net.sample_lane_pose(outgoing.index, 0.).unwrap()),
    ] {
        assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 0.01);
        assert!((a.yaw - b.yaw).abs() < 0.04);
    }
}

#[test]
fn shared_tip_keeps_the_cycle_track_and_the_motor_merge_separate() {
    // Both directions share one physical curb with their cycle tracks.
    // A marker strip is present on only one side of the street.
    let mut road = crate::straight_road(1, [-130., 0.], [130., 0.], true).unwrap();
    let section = &mut road.lane_sections[0];
    for (sign, side) in [(1, &mut section.left), (-1, &mut section.right)] {
        let walk = side.pop().unwrap();
        let mut extra = lane(2 * sign, true);
        extra.tapers.push(LaneTaper {
            wide: 80.,
            tip: 140.,
            mode: TaperMode::Shared,
        });
        side.push(extra);
        if sign > 0 {
            let mut separator = lane(3, true);
            separator.lane_type = "border".into();
            separator.widths[0].a = 1.;
            side.push(separator);
        }
        let mut bike = lane((side.len() as i32 + 1) * sign, true);
        bike.lane_type = "biking".into();
        bike.widths[0].a = 2.5;
        side.push(bike);
        side.push(walk);
        side.last_mut().unwrap().id = side.len() as i32 * sign;
    }
    let layout = ProjectLayout {
        name: "Road with cycle tracks".into(),
        roads: vec![road],
        ..Default::default()
    };
    let built = resolve(&layout, &Default::default(), &JunctionIds::default()).unwrap();
    let net = movara_core::RoadNetwork::from_layout(&built, 1.).unwrap();
    let mut forks = 0;
    let mut merges = 0;
    for lane in &net.driving_lanes {
        if lane.bicycle_only {
            assert!(lane.predecessors.len() <= 1 && lane.successors.len() <= 1);
        }
        forks += usize::from(lane.successors.len() == 2);
        merges += usize::from(lane.predecessors.len() == 2);
        for &next in &lane.successors {
            let other = &net.driving_lanes[next];
            assert_eq!(lane.bicycle_only, other.bicycle_only);
            let a = net
                .sample_lane_pose(lane.index, lane.length)
                .unwrap()
                .position;
            let b = net.sample_lane_pose(next, 0.).unwrap().position;
            assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
        }
    }
    assert_eq!((forks, merges), (1, 1));
}

#[test]
fn only_a_fully_trimmed_taper_can_cross_a_junction_cut() {
    let mut r = crate::straight_road(1, [0., 0.], [200., 0.], true).unwrap();
    let mut pocket = lane(-2, true);
    pocket.tapers.push(LaneTaper {
        tip: 92.5,
        wide: 107.5,
        mode: TaperMode::Shared,
    });
    r.lane_sections[0].right[1].id = -3;
    r.lane_sections[0].right.insert(1, pocket);
    let mut cuts = vec![Cut {
        visit: 0,
        at: 100.,
        setback: [14., 17.],
        junction: Some(0),
    }];
    let mut reserved = vec![(86., 117.)];
    tapers::add_cuts(&r, &mut cuts, &mut reserved).unwrap();
    assert_eq!(cuts.len(), 1);
    for s in [86., 75.] {
        r.lane_sections[0].right[1].tapers[0].tip = s;
        assert!(tapers::add_cuts(&r, &mut cuts, &mut reserved).is_err());
    }
}

#[test]
fn two_divided_corridors_share_one_intersection_in_both_import_orders() {
    let mut roads = vec![
        carriageway(1, 1.),
        carriageway(2, -1.),
        carriageway(3, 1.),
        carriageway(4, -1.),
    ];
    let turn = 78_f64.to_radians();
    let (sn, cs) = turn.sin_cos();
    for r in &mut roads[2..] {
        for g in &mut r.geometries {
            (g.x, g.y) = (cs * g.x - sn * g.y, sn * g.x + cs * g.y);
            g.hdg += turn;
        }
    }
    for _ in 0..2 {
        let layout = ProjectLayout {
            name: "Two medians".into(),
            roads: roads.clone(),
            divided_roads: vec![
                DividedRoad {
                    forward: "1".into(),
                    reverse: "2".into(),
                    median: 20.,
                },
                DividedRoad {
                    forward: "3".into(),
                    reverse: "4".into(),
                    median: 20.,
                },
            ],
            ..Default::default()
        };
        let mut ids = JunctionIds::default();
        ids.refresh(&layout, false).unwrap();
        let built = resolve(&layout, &Default::default(), &ids).unwrap();
        assert_eq!(built.junctions.len(), 1);
        let corners = built
            .roads
            .iter()
            .filter(|r| r.name == "Sidewalk corner")
            .count();
        assert_eq!(corners, 4);
        let cycles = built
            .roads
            .iter()
            .filter(|r| {
                r.junction_id.is_some() && r.lane_sections[0].right[0].lane_type == "biking"
            })
            .count();
        assert_eq!(cycles, 4);
        for i in 1..=4 {
            assert!(
                built
                    .roads
                    .iter()
                    .any(|r| r.id == format!("{i}:-1>{i}@1:-1"))
            );
        }
        movara_core::RoadNetwork::from_layout(&built, 1.).unwrap();
        // The same plan-view overlap must be ignored on distinct levels.
        let mut separated = layout.clone();
        for r in &mut separated.roads {
            if matches!(r.id.as_str(), "1" | "2") {
                r.elevations = profile::blend(r.length, 8., 8., 0., 0.);
            }
        }
        let mut ids = JunctionIds::default();
        ids.refresh(&separated, false).unwrap();
        assert!(
            resolve(&separated, &Default::default(), &ids)
                .unwrap()
                .junctions
                .is_empty()
        );
        let mut freeway = layout;
        for road in &mut freeway.roads {
            road.types = vec![movara_core::road_layout::RoadType {
                s: 0.,
                country: None,
                kind: "motorway".into(),
                speed: None,
            }];
        }
        ids.refresh(&freeway, false).unwrap();
        assert!(
            resolve(&freeway, &Default::default(), &ids)
                .unwrap()
                .junctions
                .is_empty()
        );
        roads.reverse();
    }
}

#[test]
fn free_import_continues_both_cycle_tracks_and_sidewalks() {
    let mut first = crate::straight_road(1, [0., 0.], [120., 0.], true).unwrap();
    let mut second = crate::straight_road(2, [120., 0.], [240., 0.], true).unwrap();
    for r in [&mut first, &mut second] {
        let sec = &mut r.lane_sections[0];
        for (sign, side) in [(1, &mut sec.left), (-1, &mut sec.right)] {
            side[1].id = 3 * sign;
            let mut path = lane(2 * sign, true);
            path.lane_type = "biking".into();
            path.widths[0].a = 2.5;
            side.insert(1, path);
        }
    }
    second.auto_junctions = false;
    second.reference_controls.push(ReferenceControl {
        s: 60.,
        dx: 0.,
        dy: 0.,
    });
    let mut layout = ProjectLayout {
        name: "Seam".into(),
        roads: vec![first, second],
        ..Default::default()
    };
    let mut ids = JunctionIds::default();
    ids.refresh(&layout, false).unwrap();
    let built = resolve(&layout, &Default::default(), &ids).unwrap();
    for r in &built.roads {
        let sec = &r.lane_sections[0];
        for l in sec.left.iter().chain(&sec.right) {
            assert_eq!(
                if r.id == "1" {
                    l.successors.clone()
                } else {
                    l.predecessors.clone()
                },
                l.id.into()
            );
        }
    }
    movara_core::RoadNetwork::from_layout(&built, 1.).unwrap();
    layout.roads[1].lane_sections[0].left[1].lane_type = "shoulder".into();
    assert!(resolve(&layout, &Default::default(), &ids).is_err());
}
