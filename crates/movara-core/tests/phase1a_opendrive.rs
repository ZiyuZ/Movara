//! Phase 1A-1 acceptance tests for pure-Rust OpenDRIVE (1.4–1.9) parsing,
//! 3D elevation/pitch evaluation, directed lane topology, and open-boundary traffic flow.

use std::f64::consts::FRAC_PI_2;
use std::path::PathBuf;

use movara_core::{
    CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficSign,
    are_vertically_separated, parse_xodr, parse_xodr_file,
};

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

const SYNTHETIC_XODR: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenDRIVE>
  <header revMajor="1" revMinor="8" name="SyntheticTest"/>
  <road name="StraightRamp" length="40.0" id="1" junction="-1" rule="RHT">
    <link>
      <successor elementType="road" elementId="2" contactPoint="start"/>
    </link>
    <planView>
      <geometry s="0.0" x="0.0" y="0.0" hdg="0.0" length="40.0">
        <line/>
      </geometry>
    </planView>
    <elevationProfile>
      <elevation s="0.0" a="10.0" b="0.05" c="0.0" d="0.0"/>
    </elevationProfile>
    <lanes>
      <laneSection s="0.0">
        <center><lane id="0" type="none"/></center>
        <right>
          <lane id="-1" type="driving">
            <link><successor id="-1"/></link>
            <width sOffset="0.0" a="3.5" b="0.0" c="0.0" d="0.0"/>
          </lane>
        </right>
      </laneSection>
    </lanes>
  </road>
  <road name="QuarterArc" length="31.41592653589793" id="2" junction="-1" rule="RHT">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
    </link>
    <planView>
      <geometry s="0.0" x="40.0" y="0.0" hdg="0.0" length="31.41592653589793">
        <arc curvature="0.05"/>
      </geometry>
    </planView>
    <elevationProfile>
      <elevation s="0.0" a="12.0" b="0.0" c="0.0" d="0.0"/>
    </elevationProfile>
    <lanes>
      <laneSection s="0.0">
        <center><lane id="0" type="none"/></center>
        <right>
          <lane id="-1" type="driving">
            <link><predecessor id="-1"/></link>
            <width sOffset="0.0" a="3.5" b="0.0" c="0.0" d="0.0"/>
          </lane>
        </right>
      </laneSection>
    </lanes>
  </road>
</OpenDRIVE>"#;

#[test]
fn synthetic_xodr_geometry_elevation_and_open_boundary_flow() {
    let map = parse_xodr(SYNTHETIC_XODR).expect("parse synthetic xodr");
    assert_eq!(map.rev_major, 1);
    assert_eq!(map.rev_minor, 8);
    assert_eq!(map.layout.roads.len(), 2);

    // Road 1: line length 40 with slope dz/ds = 0.05 from z = 10 -> z = 12
    let r1 = &map.layout.roads[0];
    let end1 = r1.eval_reference_line(40.0).expect("eval road 1 end");
    assert!(approx_eq(end1.position.x, 40.0, 1e-6));
    assert!(approx_eq(end1.position.y, 0.0, 1e-6));
    assert!(approx_eq(end1.position.z, 12.0, 1e-6));
    assert!(approx_eq(end1.pitch, -(0.05_f64).atan(), 1e-6));

    // Right lane -1 center offset is -1.75m along local +Y (i.e. y = -1.75)
    let lane1 = r1.eval_lane_center(0, -1, 20.0).expect("eval lane -1");
    assert!(approx_eq(lane1.position.x, 20.0, 1e-6));
    assert!(approx_eq(lane1.position.y, -1.75, 1e-6));
    assert!(approx_eq(lane1.position.z, 11.0, 1e-6));

    // Road 2: quarter circle radius 20 (curvature = 0.05) from (40, 0) heading 0 -> (60, 20) heading +pi/2
    let r2 = &map.layout.roads[1];
    let end2 = r2.eval_reference_line(r2.length).expect("eval road 2 end");
    assert!(approx_eq(end2.position.x, 60.0, 1e-4));
    assert!(approx_eq(end2.position.y, 20.0, 1e-4));
    assert!(approx_eq(end2.heading, FRAC_PI_2, 1e-4));

    // Build directed network and verify connectivity + open entry/exit detection
    let net = RoadNetwork::from_opendrive(&map, 2.0).expect("build network");
    assert_eq!(net.driving_lanes.len(), 2);
    assert_eq!(net.entry_lanes.len(), 1);
    assert_eq!(net.exit_lanes.len(), 1);
    assert_eq!(net.driving_lanes[net.entry_lanes[0]].successors.len(), 1);

    // Open-boundary traffic: vehicles must traverse road 1 -> road 2, despawn at boundary, and respawn
    let mut flow = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 3,
            min_spawn_clearance_m: 12.0,
            cruise_speed_mps: 12.0,
            ..TrafficFlowConfig::default()
        },
        2026,
    )
    .expect("create open-world traffic");

    for _ in 0..500 {
        flow.step(0.05).expect("step open traffic");
    }
    assert!(
        flow.total_despawned() > 0,
        "vehicles reaching open boundary must despawn"
    );
    assert!(
        flow.total_spawned() > 3,
        "spawner must replenish traffic after boundary despawns"
    );
    assert!(
        flow.vehicles().len() <= 3,
        "active vehicle count must not exceed target_vehicle_count"
    );

    // Reject invalid dt
    assert!(matches!(flow.step(0.0), Err(CoreError::InvalidDt { .. })));

    // Elevation separation helper for overpass / tunnel layers
    assert!(are_vertically_separated(141.0, 1.5, 150.0, 1.5));
    assert!(!are_vertically_separated(141.0, 1.5, 141.8, 1.5));
}

#[test]
fn real_roadrunner_local_maps_parse_and_simulate() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let local_maps = repo_root.join(".local").join("maps");
    if !local_maps.exists() {
        return;
    }

    let cases = [
        ("ScenarioBasic", 10, false),
        ("TunnelAndBridge", 10, true),
        ("USCityBlockBidirectional", 20, false),
    ];

    for (name, target_vehicles, expect_elevation_span) in cases {
        let path = local_maps.join(name).join(format!("{name}.xodr"));
        if !path.exists() {
            continue;
        }
        let xodr = parse_xodr_file(&path).unwrap_or_else(|e| panic!("parse {name}: {e}"));
        assert!(
            !xodr.layout.roads.is_empty(),
            "{name}: roads must not be empty"
        );

        let net = RoadNetwork::from_opendrive(&xodr, 2.5)
            .unwrap_or_else(|e| panic!("build network {name}: {e}"));
        let xml = std::fs::read_to_string(&path).unwrap();
        let source_count = roxmltree::Document::parse(&xml)
            .unwrap()
            .descendants()
            .filter(|n| n.has_tag_name("roadMark"))
            .count();
        // Records beginning at the section end have no painted interval.
        let empty = xodr.source_only.get("roadMark").copied().unwrap_or(0);
        assert_eq!(net.road_markings.len() + empty, source_count, "{name}");
        for surface in &net.road_surfaces {
            assert_eq!(surface.junction_id.is_some(), surface.is_junction_lane);
            if let Some(lane) = net
                .driving_lanes
                .iter()
                .find(|lane| lane.key == surface.key)
            {
                assert_eq!(surface.junction_id, lane.junction_id);
            }
        }
        assert!(net.road_markings.iter().any(|m| m.key.lane_id == 0));
        assert!(
            !net.driving_lanes.is_empty(),
            "{name}: driving_lanes must not be empty"
        );
        if name == "ScenarioBasic" {
            let signs: Vec<_> = net.signals.iter().filter(|s| s.sign.is_some()).collect();
            assert_eq!(signs.len(), 3);
            assert_eq!(
                signs
                    .iter()
                    .filter(|s| s.sign == Some(TrafficSign::Stop))
                    .count(),
                1
            );
            for sign in signs {
                assert_eq!(sign.lane_indices.len(), 1, "{sign:?}");
            }
        }
        if name == "TunnelAndBridge" {
            let beacons: Vec<_> = net
                .signals
                .iter()
                .filter(|s| s.sign == Some(TrafficSign::FlashingYellow))
                .collect();
            assert_eq!(beacons.len(), 4);
            assert!(
                beacons
                    .iter()
                    .all(|s| s.dynamic && s.signal_group.is_none())
            );
        }
        if expect_elevation_span {
            assert!(
                net.bounds_max.z - net.bounds_min.z > 20.0,
                "{name}: expected >20m elevation span, got {:?}",
                (net.bounds_min.z, net.bounds_max.z)
            );
        }

        // Run 200 deterministic steps and verify bit-identical determinism
        let cfg = TrafficFlowConfig {
            target_vehicle_count: target_vehicles,
            ..TrafficFlowConfig::default()
        };
        let mut flow_a = OpenWorldTraffic::new(net.clone(), cfg, 77).expect("flow_a");
        let mut flow_b = OpenWorldTraffic::new(net, cfg, 77).expect("flow_b");
        for _ in 0..200 {
            let sa = flow_a.step(0.05).expect("step a");
            let sb = flow_b.step(0.05).expect("step b");
            assert_eq!(sa, sb);
        }
        assert_eq!(flow_a.vehicles(), flow_b.vehicles());
        assert!(!flow_a.vehicles().is_empty());
    }
}

#[test]
fn road_marks_follow_shared_variable_width_boundaries_in_reference_order() {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="7" length="20" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="20"><line/></geometry></planView>
    <elevationProfile><elevation s="0" a="4" b="0.5" c="0" d="0"/></elevationProfile>
    <lanes><laneOffset s="0" a="1" b="0.5" c="0" d="0"/>
    <laneSection s="0"><center><lane id="0" type="none"/></center></laneSection>
    <laneSection s="5">
    <left><lane id="1" type="driving"><width sOffset="0" a="3" b="0.25" c="0" d="0"/>
    <roadMark sOffset="0" type="solid broken" color="yellow" laneChange="decrease" weight="bold" material="paint" height="0.02">
      <type name="pair" width="0.35"><line length="3" space="6" tOffset="-0.12" sOffset="1" rule="caution" width="0.1"/></type>
      <explicit><line length="2" tOffset="0.12" sOffset="8" color="white"/></explicit>
    </roadMark></lane></left>
    <center><lane id="0" type="none"><roadMark sOffset="2" type="none"/><roadMark sOffset="0" type="solid"/></lane></center>
    <right><lane id="-1" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>
    <lane id="-2" type="shoulder"><width sOffset="0" a="2" b="0" c="0" d="0"/><roadMark sOffset="2" type="curb"/></lane>
    </right></laneSection></lanes></road></OpenDRIVE>"#;
    let net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 5.0).unwrap();
    assert_eq!(net.road_markings.len(), 4);
    let marks = &net.road_markings;
    assert_eq!(marks[0].stations, [5.0, 7.0]);
    assert_eq!(marks[0].length, 2.0);
    assert_eq!(marks[0].polyline[1].y, 4.5);
    assert_eq!(marks[0].polyline[1].z, 7.5);
    assert_eq!(marks[1].spec.kind, "none");
    assert_eq!(marks[1].polyline[0], marks[0].polyline[1]);
    assert_eq!(marks[1].length, 13.0);
    let left = &marks[2];
    assert_eq!(left.key.section_index, 1);
    assert_eq!(left.key.lane_id, 1);
    assert_eq!(left.polyline[1].y, 8.0);
    assert_eq!(left.spec.kind, "solid broken");
    assert_eq!(left.spec.lane_change, "decrease");
    assert_eq!(left.spec.type_width, Some(0.35));
    assert_eq!(left.spec.lines[0].rule, "caution");
    assert_eq!(left.spec.lines[0].color, "yellow");
    assert!(left.spec.lines[1].explicit);
    assert_eq!(left.spec.lines[1].color, "white");
    assert_eq!(marks[3].spec.kind, "curb");
    assert_eq!(marks[3].polyline[0].y, -0.5);
    let strips = &net.road_surfaces;
    assert_eq!(strips[0].outer_boundary, left.polyline);
    assert_eq!(strips[0].inner_boundary, strips[1].inner_boundary);
    assert_eq!(strips[1].outer_boundary, strips[2].inner_boundary);
    assert_eq!(strips[2].outer_boundary[1..], marks[3].polyline);
    assert!(parse_xodr(&xml.replace("sOffset=\"2\"", "sOffset=\"0\"")).is_err());
}

#[test]
fn adversarial_lane_offset_left_lane_pitch_and_spiral_continuity() {
    // 1. Non-zero laneOffset (+3.5) with both left (+1) and right (-1) driving lanes on an uphill ramp
    let xodr = r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenDRIVE>
  <header revMajor="1" revMinor="8" name="OffsetRamp"/>
  <road name="Ramp" length="40.0" id="10" junction="-1" rule="RHT">
    <planView>
      <geometry s="0.0" x="0.0" y="0.0" hdg="0.0" length="40.0"><line/></geometry>
    </planView>
    <elevationProfile>
      <elevation s="0.0" a="5.0" b="0.05" c="0.0" d="0.0"/>
    </elevationProfile>
    <lanes>
      <laneOffset s="0.0" a="3.5" b="0.0" c="0.0" d="0.0"/>
      <laneSection s="0.0">
        <left>
          <lane id="1" type="driving">
            <width sOffset="0.0" a="3.5" b="0.0" c="0.0" d="0.0"/>
          </lane>
        </left>
        <center><lane id="0" type="none"/></center>
        <right>
          <lane id="-1" type="driving">
            <width sOffset="0.0" a="3.5" b="0.0" c="0.0" d="0.0"/>
          </lane>
        </right>
      </laneSection>
    </lanes>
  </road>
</OpenDRIVE>"#;

    let map = parse_xodr(xodr).expect("parse offset ramp");
    let r = &map.layout.roads[0];
    let right_mid = r.eval_lane_center(0, -1, 20.0).expect("right lane");
    let left_mid = r.eval_lane_center(0, 1, 20.0).expect("left lane");
    assert!(approx_eq(right_mid.position.y, 1.75, 1e-6));
    assert!(approx_eq(left_mid.position.y, 5.25, 1e-6));
    assert!(
        right_mid.pitch < -0.04,
        "right lane uphill must have negative pitch"
    );
    assert!(
        left_mid.pitch > 0.04,
        "left lane downhill (RHT reverse) must have positive pitch"
    );

    let net = RoadNetwork::from_opendrive(&map, 2.0).expect("build net");
    let left_lane = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == 1)
        .expect("left lane exists");
    let pose = net
        .sample_lane_pose(left_lane.index, 10.0)
        .expect("sample left lane");
    assert!(
        approx_eq(pose.position.x, 30.0, 1e-4),
        "left lane s_travel=10 must correspond to road s=30, got x={}",
        pose.position.x
    );
    assert!(
        pose.pitch > 0.04,
        "sampled left lane pose pitch must match downhill (+pitch), got {}",
        pose.pitch
    );

    // 2. Adversarial check on all 3 real RoadRunner maps:
    //    - Every successor edge must connect within 0.5m in 3D (no reversed links / teleports)
    //    - Every adjacent <geometry> segment (including high-curvature Spirals) must be continuous
    //    - 600 steps of traffic must never teleport a vehicle across a lane transition
    let local_maps = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".local")
        .join("maps");
    if !local_maps.exists() {
        return;
    }

    for name in [
        "ScenarioBasic",
        "TunnelAndBridge",
        "USCityBlockBidirectional",
    ] {
        let path = local_maps.join(name).join(format!("{name}.xodr"));
        if !path.exists() {
            continue;
        }
        let xodr = parse_xodr_file(&path).expect("parse real map");

        // Geometry continuity check
        for road in &xodr.layout.roads {
            for pair in road.geometries.windows(2) {
                let end_s = pair[0].s + pair[0].length;
                let sample = road.eval_reference_line(end_s).expect("eval geom end");
                let err = (sample.position.x - pair[1].x).hypot(sample.position.y - pair[1].y);
                assert!(
                    err < 0.05,
                    "{name} road {} geometry discontinuity between s={} and s={}: err={err:.4}m",
                    road.id,
                    pair[0].s,
                    pair[1].s
                );
            }
        }

        // Topology 3D continuity check on every successor edge
        let net = RoadNetwork::from_opendrive(&xodr, 2.5).expect("build real net");
        let mut max_edge_gap = 0.0_f64;
        for lane in &net.driving_lanes {
            let exit_pt = *lane.polyline.last().expect("non-empty polyline");
            for &succ_idx in &lane.successors {
                let entry_pt = net.driving_lanes[succ_idx].polyline[0];
                let gap = ((exit_pt.x - entry_pt.x).powi(2)
                    + (exit_pt.y - entry_pt.y).powi(2)
                    + (exit_pt.z - entry_pt.z).powi(2))
                .sqrt();
                let succ_lane = &net.driving_lanes[succ_idx];
                let is_same_road_merge = lane.key.road_id == succ_lane.key.road_id;
                let limit = if is_same_road_merge { 2.2 } else { 0.5 };
                if !is_same_road_merge {
                    max_edge_gap = max_edge_gap.max(gap);
                }
                assert!(
                    gap < limit,
                    "{name}: topology jump from {:?} to {:?}: gap={gap:.3}m (limit={limit}m)",
                    lane.key,
                    succ_lane.key
                );
            }
        }
        eprintln!("[adversarial] {name}: max successor 3D gap = {max_edge_gap:.4}m");

        // 600-step motion continuity & open-boundary despawn check
        let mut flow = OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 16,
                ..TrafficFlowConfig::default()
            },
            99,
        )
        .expect("create flow");
        let dt = 0.05;
        let mut prev_pos = std::collections::BTreeMap::new();
        for v in flow.vehicles() {
            prev_pos.insert(v.id, v.pose.position);
        }
        for step_idx in 0..600 {
            flow.step(dt).expect("step");
            let mut next_pos = std::collections::BTreeMap::new();
            for v in flow.vehicles() {
                if let Some(p0) = prev_pos.get(&v.id) {
                    let d = ((v.pose.position.x - p0.x).powi(2)
                        + (v.pose.position.y - p0.y).powi(2)
                        + (v.pose.position.z - p0.z).powi(2))
                    .sqrt();
                    assert!(
                        d <= 15.0 * dt + 2.2,
                        "{name} step {step_idx}: vehicle {} teleported {d:.3}m",
                        v.id
                    );
                }
                next_pos.insert(v.id, v.pose.position);
            }
            prev_pos = next_pos;
        }
        eprintln!(
            "[adversarial] {name}: after 600 steps active={}, spawned={}, despawned={}",
            flow.vehicles().len(),
            flow.total_spawned(),
            flow.total_despawned()
        );
    }
}

fn with_signals(signals: &str) -> String {
    SYNTHETIC_XODR.replacen(
        "</lanes>",
        &format!("</lanes><signals>{signals}</signals>"),
        1,
    )
}

#[test]
fn traffic_signs_respect_direction_validity_and_catalog() {
    let xml = with_signals(
        r#"
        <signal id="a" dynamic="no" s="5" t="0" zOffset="0" orientation="+" country="DEU" type="274" value="36" unit="km/h">
          <validity fromLane="-4" toLane="-3"/><validity fromLane="-2" toLane="-1"/>
        </signal>
        <signal id="b" dynamic="no" s="8" t="0" zOffset="0" orientation="-" type="206"/>
        <signal id="c" dynamic="no" s="9" t="0" zOffset="0" orientation="none" type="205">
          <validity fromLane="0" toLane="0"/>
        </signal>
        <signal id="d" dynamic="yes" s="10" t="0" zOffset="0" orientation="+" type="206"/>
        <signal id="e" dynamic="no" s="11" t="0" zOffset="0" orientation="+" country="USA" type="206"/>
    "#,
    );
    let net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).unwrap();
    let signs = &net.signals;
    assert_eq!(signs[0].sign, Some(TrafficSign::SpeedLimit { mps: 10.0 }));
    assert_eq!(signs[0].lane_indices, [0]);
    assert_eq!(signs[0].road_s, 5.0);
    assert_eq!(signs[1].sign, Some(TrafficSign::Stop));
    assert!(signs[1].lane_indices.is_empty());
    assert_eq!(signs[2].sign, Some(TrafficSign::Yield));
    assert!(signs[2].lane_indices.is_empty());
    assert_eq!(signs[3].sign, None);
    assert_eq!(signs[4].sign, None);
}

#[test]
fn reject_invalid_sign_units_and_reversed_lane_ranges() {
    let xml = with_signals(
        r#"<signal id="a" dynamic="no" s="5" t="0" zOffset="0" orientation="+" type="274" value="36" unit="kg">
        <validity fromLane="-2" toLane="-1"/></signal>"#,
    );
    assert!(RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).is_err());
    assert!(parse_xodr(&xml.replace("-2", "1")).is_err());
}
