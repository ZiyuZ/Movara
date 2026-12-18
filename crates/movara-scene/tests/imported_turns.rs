use movara_core::{CoreError, OpenWorldTraffic, TrafficFlowConfig};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

#[test]
fn town10_entry_permission_applies_to_both_link_sources_and_live_traffic() -> Result<(), CoreError>
{
    let mut p = RoadProject::import_xodr(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr"),
    )?;
    let net = p.compile()?.unwrap();
    let source = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "7" && l.key.lane_id == 1 && l.successors.len() == 2)
        .unwrap();
    let find = |id: &str| {
        *source
            .successors
            .iter()
            .find(|&&i| net.driving_lanes[i].key.road_id == id)
            .unwrap()
    };
    let (closed, open) = (find("24"), find("90"));
    let permission = |i: usize, allowed| LayoutEdit::ImportedTurn {
        id: "23".into(),
        from: source.key.clone(),
        via: net.driving_lanes[i].key.clone(),
        allowed,
    };
    let mut changed = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![permission(closed, false)]),
        )?
        .unwrap();
    assert_eq!(changed.driving_lanes[source.index].successors, [open]);
    assert!(
        !changed.driving_lanes[closed]
            .predecessors
            .contains(&source.index)
    );
    assert!(!changed.entry_lanes.contains(&closed));
    assert_eq!(changed.road_surfaces, net.road_surfaces);
    assert_eq!(changed.sidewalk_links, net.sidewalk_links);
    let base = p.base();
    for invalid in [open, source.index] {
        assert!(
            p.transact(base, ProjectAction::Apply(vec![permission(invalid, false)]))
                .is_err()
        );
        assert_eq!(base, p.base());
    }
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(
        saved.compile()?.unwrap().driving_lanes[source.index].successors,
        [open]
    );
    saved.transact(saved.base(), ProjectAction::Undo)?;
    assert_eq!(saved.layout().junctions[0].blocked_entries.len(), 0);
    saved.transact(saved.base(), ProjectAction::Redo)?;
    let restored = saved
        .transact(
            saved.base(),
            ProjectAction::Apply(vec![permission(closed, true)]),
        )?
        .unwrap();
    assert_eq!(
        restored.driving_lanes[source.index].successors,
        source.successors
    );

    changed.entry_lanes = vec![source.index];
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        changed,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..5000 {
        world.step(0.02)?;
        for car in world.vehicles() {
            assert_ne!(car.lane_index, closed);
            if car.lane_index == open {
                return Ok(());
            }
        }
    }
    panic!("Vehicle did not enter the permitted connector");
}

#[test]
fn town10_add_offset_through_link_and_restore_original() -> Result<(), CoreError> {
    let mut p = RoadProject::import_xodr(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr"),
    )?;
    let old = p.compile()?.unwrap();
    let before = p.layout().clone();
    let edit = |to: &str, target| {
        ProjectAction::Apply(vec![LayoutEdit::JunctionLinks {
            id: "23".into(),
            links: [movara_scene::StreetLink {
                visits: [0; 2],
                from: "6".into(),
                lane: -1,
                to: to.into(),
                target,
            }]
            .into(),
        }])
    };
    for (id, target) in [("7", -1), ("1", -1), ("6", 1), ("7", -99)] {
        let base = p.base();
        assert!(p.transact(base, edit(id, target)).is_err());
        assert_eq!(base, p.base());
    }
    let net = p.transact(p.base(), edit("7", -2))?.unwrap();
    assert_eq!(p.layout(), &before);
    let resolved = p.resolved_layout()?;
    let moves =
        movara_scene::imported_movements(&net, &resolved.junctions[0], &before.junctions[0])?;
    let extra = moves.iter().find(|m| m.manual).unwrap();
    let lanes = &net.driving_lanes;
    assert_eq!(lanes[extra.from].key.lane_id, -1);
    assert_eq!(lanes[extra.to].key.lane_id, -2);
    let via = extra.via[0];
    assert!(lanes[extra.from].successors.contains(&via));
    assert_eq!(lanes[via].successors, [extra.to]);
    for (a, b) in [(extra.from, via), (via, extra.to)] {
        let u = lanes[a].polyline.last().unwrap();
        let v = lanes[b].polyline[0];
        assert!((u.x - v.x).hypot(u.y - v.y) < 1e-5);
    }
    let direct = moves
        .iter()
        .find(|m| !m.manual && m.from == extra.from)
        .unwrap();
    let restrict = LayoutEdit::ImportedTurn {
        id: "23".into(),
        from: lanes[extra.from].key.clone(),
        via: lanes[direct.via[0]].key.clone(),
        allowed: false,
    };
    let mut forced = p
        .transact(p.base(), ProjectAction::Apply(vec![restrict]))?
        .unwrap();
    assert_eq!(forced.driving_lanes[extra.from].successors, [via]);
    assert!(p.transact(p.base(), edit("7", -1)).is_err());
    assert!(
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::JunctionLinks {
                id: "23".into(),
                links: Default::default()
            }])
        )
        .is_err()
    );
    forced.entry_lanes = vec![extra.from];
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        forced,
        TrafficFlowConfig {
            traffic_model: movara_core::TrafficModelPreset::CarlaTm,
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let actor = world.vehicles()[0].id;
    assert!(world.set_tm_route(actor, &[direct.via[0]]).is_err());
    world.set_tm_route(actor, &[via, extra.to])?;
    let mut used = false;
    for _ in 0..5000 {
        world.step(0.02)?;
        let car = world.tm_vehicle(actor)?;
        used |= car.lane_index == via;
        if car.lane_index == extra.to {
            break;
        }
    }
    assert!(used);
    assert_eq!(world.tm_vehicle(actor)?.lane_index, extra.to);
    p.transact(p.base(), ProjectAction::Undo)?;
    let saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(
        saved.compile()?.unwrap().driving_lanes.len(),
        old.driving_lanes.len() + 1
    );
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), old);
    assert_eq!(p.transact(p.base(), ProjectAction::Redo)?.unwrap(), net);
    let removed = p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::JunctionLinks {
            id: "23".into(),
            links: Default::default(),
        }]),
    )?;
    assert_eq!(removed.unwrap(), old);
    Ok(())
}

#[test]
fn choose_a_branch_after_a_shared_connector_entry() -> Result<(), CoreError> {
    let mut p =
        RoadProject::from_xodr("Fork", include_str!("fixtures/connector_fork.xodr").into())?;
    let net = p.compile()?.unwrap();
    let moves = |p: &RoadProject, net: &movara_core::RoadNetwork| {
        let j = &p.layout().junctions[0];
        movara_scene::imported_movements(net, j, j)
    };
    let paths = moves(&p, &net)?;
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].via[0], paths[1].via[0]);
    assert_ne!(paths[0].gate, paths[1].gate);
    let apply = |[a, b]: [usize; 2], allowed| {
        ProjectAction::Apply(vec![LayoutEdit::ImportedTurn {
            id: "J".into(),
            from: net.driving_lanes[a].key.clone(),
            via: net.driving_lanes[b].key.clone(),
            allowed,
        }])
    };
    for i in 0..2 {
        let gate = paths[i].gate;
        let changed = p.transact(p.base(), apply(gate, false))?.unwrap();
        let current = moves(&p, &changed)?;
        assert_eq!(current.len(), 2);
        assert!(!current[i].allowed && current[1 - i].allowed);
        assert_eq!(current[i].gate, gate);
        assert_eq!(
            changed.driving_lanes[gate[0]].successors,
            [paths[1 - i].via[1]]
        );
        assert_eq!(changed.entry_lanes, net.entry_lanes);
        assert_eq!(changed.exit_lanes, net.exit_lanes);
        assert!(
            p.transact(p.base(), apply(paths[1 - i].gate, false))
                .is_err()
        );
        assert_eq!(p.transact(p.base(), apply(gate, true))?.unwrap(), net);
    }
    Ok(())
}

// Two elevated, banked approaches. The outer lane first appears in the
// second section. Both original connectors retain their own lane pair.
#[test]
fn elevated_offset_link_matches_the_terminal_sections() -> Result<(), CoreError> {
    fn lane(id: i32, from: i32, to: i32) -> String {
        let mut links = String::new();
        if from != 0 {
            links.push_str(&format!(r#"<predecessor id="{from}"/>"#));
        }
        if to != 0 {
            links.push_str(&format!(r#"<successor id="{to}"/>"#));
        }
        format!(
            r#"<lane id="{id}" type="driving"><link>{links}</link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>"#
        )
    }
    let section = |s, lanes: String| {
        format!(
            r#"<laneSection s="{s}"><center><lane id="0" type="none"/></center><right>{lanes}</right></laneSection>"#
        )
    };
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="4"/>"#);
    for (id, x, z, link, sections) in [
        (
            "A",
            -60,
            5.,
            r#"<successor elementType="junction" elementId="J"/>"#,
            section(0, lane(-1, 0, -1)) + &section(30, lane(-1, -1, 0) + &lane(-2, -1, 0)),
        ),
        (
            "B",
            60,
            6.2,
            r#"<predecessor elementType="junction" elementId="J"/>"#,
            section(0, lane(-1, 0, 0) + &lane(-2, 0, 0)),
        ),
        (
            "C",
            0,
            5.6,
            r#"<predecessor elementType="road" elementId="A" contactPoint="end"/><successor elementType="road" elementId="B" contactPoint="start"/>"#,
            section(0, lane(-1, -1, -1) + &lane(-2, -2, -2)),
        ),
    ] {
        let junction = if id == "C" { "J" } else { "-1" };
        xml.push_str(&format!(
            r#"<road id="{id}" length="60" junction="{junction}"><link>{link}</link>
<planView><geometry s="0" x="{x}" y="0" hdg="0" length="60"><line/></geometry></planView>
<elevationProfile><elevation s="0" a="{z}" b="0.01" c="0" d="0"/></elevationProfile>
<lateralProfile><superelevation s="0" a="0.04" b="0" c="0" d="0"/></lateralProfile>
<lanes>{sections}</lanes></road>"#
        ));
    }
    xml.push_str(r#"<junction id="J"><connection id="0" incomingRoad="A" connectingRoad="C" contactPoint="start"><laneLink from="-1" to="-1"/><laneLink from="-2" to="-2"/></connection></junction></OpenDRIVE>"#);
    let mut p = RoadProject::from_xodr("Ramp", xml)?;
    let edit = LayoutEdit::JunctionLinks {
        id: "J".into(),
        links: [movara_scene::StreetLink {
            from: "A".into(),
            lane: -2,
            to: "B".into(),
            target: -1,
            visits: [0; 2],
        }]
        .into(),
    };
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![edit]))?
        .unwrap();
    let layout = p.resolved_layout()?;
    let paths =
        movara_scene::imported_movements(&net, &layout.junctions[0], &p.layout().junctions[0])?;
    let m = paths.iter().find(|m| m.manual).unwrap();
    assert_eq!(net.driving_lanes[m.from].key.section_index, 1);
    let new = &net.driving_lanes[m.via[0]].key.road_id;
    let path = layout.roads.iter().find(|r| &r.id == new).unwrap();
    for (s, edge) in [
        (0., layout.roads[0].eval_lane_center(1, -2, 60.)?),
        (path.length, layout.roads[1].eval_lane_center(0, -1, 0.)?),
    ] {
        let p = path.eval_lane_center(0, -1, s)?;
        assert!((edge.position.z - p.position.z).abs() < 1e-7);
        assert!((edge.pitch - p.pitch).abs() < 1e-7);
        assert!((edge.roll - p.roll).abs() < 1e-7);
    }
    Ok(())
}

#[test]
fn merged_inlets_keep_independent_exits_on_a_shared_lane() -> Result<(), CoreError> {
    // Both lanes of A feed the same section of C, then fork into B.
    let xml=include_str!("fixtures/connector_fork.xodr")
        .replacen("</right>",r#"<lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>"#,1)
        .replace("</connection>",r#"<laneLink from="-2" to="-1"/></connection>"#);
    let mut p = RoadProject::from_xodr("Merge and fork", xml)?;
    let initial = p.compile()?.unwrap();
    let moves = |p: &RoadProject, net: &movara_core::RoadNetwork| {
        let j = &p.layout().junctions[0];
        movara_scene::imported_movements(net, j, j)
    };
    let paths = moves(&p, &initial)?;
    assert_eq!(paths.len(), 4);
    let closed = &paths[0];
    let other = paths
        .iter()
        .find(|m| m.from != closed.from && m.to == closed.to)
        .unwrap();
    let open = paths
        .iter()
        .find(|m| m.from == closed.from && m.to != closed.to)
        .unwrap();
    assert_eq!(closed.via, other.via);
    let edit = |m: &movara_scene::ImportedMovement, allowed| {
        assert_eq!(m.gate, [m.from, m.to]);
        ProjectAction::Apply(vec![LayoutEdit::ImportedTurn {
            id: "J".into(),
            from: initial.driving_lanes[m.from].key.clone(),
            via: initial.driving_lanes[m.to].key.clone(),
            allowed,
        }])
    };
    let changed = p.transact(p.base(), edit(closed, false))?.unwrap();
    assert_eq!(changed.driving_lanes, initial.driving_lanes);
    let build = p.build()?;
    let at = |i: usize| {
        let part = build
            .topology
            .intervals
            .iter()
            .find(|p| p.drive == Some(i))
            .unwrap();
        movara_scene::LaneLocation {
            key: part.source.clone(),
            station: (part.start + part.end) * 0.5,
        }
    };
    assert_eq!(build.topology.imported["J"].len(), 4);
    // One gate is closed, but a driver starting far enough upstream can
    // change lanes before the junction or after taking the other exit.
    let bypass = build.motor_path(&at(closed.from), &at(closed.to))?.unwrap();
    let mut before = vec![closed.from, other.from];
    before.extend(&other.via);
    before.push(other.to);
    let mut after = vec![open.from];
    after.extend(&open.via);
    after.extend([open.to, closed.to]);
    assert!(
        bypass == before || bypass == after,
        "illegal movement {bypass:?}"
    );
    // With only five metres on either side neither change fits.
    let mut approach = at(closed.from);
    let mut departure = at(closed.to);
    approach.station = 55.;
    departure.station = 5.;
    assert!(build.motor_path(&approach, &departure)?.is_none());
    for m in [open, other] {
        let mut expected = vec![m.from];
        expected.extend(&m.via);
        expected.push(m.to);
        assert_eq!(build.motor_path(&at(m.from), &at(m.to))?, Some(expected));
    }
    let current = moves(&p, &changed)?;
    assert_eq!(current.iter().filter(|m| !m.allowed).count(), 1);
    assert_eq!(
        current.iter().find(|m| !m.allowed).unwrap().gate,
        closed.gate
    );
    assert!(p.transact(p.base(), edit(open, false)).is_err());
    let route = |m: &movara_scene::ImportedMovement| {
        let mut path = m.via.clone();
        path.push(m.to);
        path
    };
    for selected in [open, other] {
        let mut net = changed.clone();
        net.entry_lanes = vec![selected.from];
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                traffic_model: movara_core::TrafficModelPreset::CarlaTm,
                target_vehicle_count: 1,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let car = world.vehicles()[0].id;
        if selected.from == closed.from {
            assert!(world.set_tm_route(car, &route(closed)).is_err());
        }
        world.set_tm_route(car, &route(selected))?;
        let mut reached = false;
        for _ in 0..3000 {
            world.step(0.02)?;
            let lane = world.tm_vehicle(car)?.lane_index;
            if lane == selected.via[0] && selected.from == closed.from {
                assert!(world.set_tm_route(car, &route(closed)[1..]).is_err());
            }
            if lane == selected.to {
                reached = true;
                break;
            }
        }
        assert!(reached);
    }
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.compile()?.unwrap(), changed);
    assert_eq!(p.transact(p.base(), edit(closed, true))?.unwrap(), initial);
    Ok(())
}
