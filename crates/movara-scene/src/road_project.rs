//! Version 1 stores reference lines in core XY metres.
mod alignment;
pub(crate) mod bezier;
pub(crate) mod profile;
pub(crate) use bezier::insert_smooth;
mod path;
pub(crate) mod section;
pub(crate) use path::{editable_geometry, path_geometry};
mod fit;
pub use fit::{FitReport, curved_street};
pub(crate) use fit::{extend_street, fit_extension, fit_street, prepend_street};
mod authoring;
mod imported_widths;
pub use imported_widths::{WidthSeam, width_seams};
mod junction;
use super::invalid;
pub use authoring::edit_draft;
pub(crate) use authoring::validate_scene;
pub use junction::junction_options;
pub use junction::streets::{
    ImportedMovement, can_intersect_import, imported_movements, source_station, street_station,
};
pub(crate) use junction::streets::{
    JunctionDelta, JunctionIds, check_explicit, resolve, resolve_with_spans, segment, validate_axis,
};
use junction::validate_turns;
use movara_core::contact::footprints_overlap;
use movara_core::road_layout::{
    CubicPoly, LaneSection, LaneSpec, PlanGeometry, PlanGeometryKind, RoadLayout, RoadMarkSpec,
    RoadSpec, RoadTangent,
};
use movara_core::{CoreError, Footprint, Pose3, RoadNetwork};
use serde::Deserialize;
use std::collections::BTreeMap;

const WIDTH: f64 = 3.5;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: i64,
    roads: Vec<Road>,
    #[serde(default)]
    grid: bool,
    // Visual instances belong to the client. Never include them in the runtime network.
    #[serde(default, rename = "models")]
    _models: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Road {
    id: i64,
    start: [f64; 2],
    end: [f64; 2],
    forward: i32,
    reverse: i32,
    branch_of: Option<i64>,
    #[serde(default)]
    bend: f64,
    #[serde(default)]
    elevation: f64,
    #[serde(default)]
    ramp_length: f64,
    #[serde(default, deserialize_with = "turn_records")]
    turns: Vec<LaneTurns>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaneTurns {
    cross: i64,
    lane: i32,
    allowed: Vec<String>,
}

// Require named fields. Serde also accepts positional arrays for structs.
fn turn_records<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<LaneTurns>, D::Error> {
    Vec::<serde_json::Map<String, serde_json::Value>>::deserialize(input)?
        .into_iter()
        .map(|record| serde_json::from_value(record.into()).map_err(serde::de::Error::custom))
        .collect()
}

impl Road {
    fn spec(&self, geometry: PlanGeometry, elevations: Vec<CubicPoly>) -> RoadSpec {
        let id = self.id;
        RoadSpec {
            infrastructure: Default::default(),
            railroad: None,
            user_data: vec![],
            auto_junctions: false,
            roundabout: false,
            junction_crosswalk_width: None,
            control_points: vec![],
            corner_radii: vec![],
            tangents: vec![],
            reference_controls: vec![],
            reference_base: vec![],
            ramp_anchor: None,
            id: id.to_string(),
            name: format!("Road {id}"),
            length: geometry.length,
            junction_id: None,
            right_hand_traffic: true,
            types: Vec::new(),
            predecessor: None,
            successor: None,
            geometries: vec![geometry],
            elevations,
            bank_angles: vec![],
            lateral_surface: Default::default(),
            lane_offsets: vec![],
            temporary_lanes: None,
            lane_sections: vec![LaneSection {
                user_data: vec![],
                length: None,
                s: 0.0,
                center: Some(lane(0, true)),
                left: (1..=self.reverse)
                    .map(|i| lane(i, i == self.reverse))
                    .collect(),
                right: (1..=self.forward)
                    .map(|i| lane(-i, i == self.forward))
                    .collect(),
            }],
            signals: vec![],
            signal_references: vec![],
            objects: vec![],
        }
    }
}

/// Two-way straight local street with sidewalks. The scene compiler resolves crossings on the authored axes.
pub fn straight_street(
    id: i64,
    start: [f64; 2],
    end: [f64; 2],
    crossing: bool,
) -> Result<RoadSpec, CoreError> {
    let road = Road {
        id,
        start,
        end,
        forward: 1,
        reverse: 1,
        branch_of: None,
        bend: 0.,
        elevation: 0.,
        ramp_length: 0.,
        turns: vec![],
    };
    if id <= 0 {
        return Err(invalid("Road ID must be positive"));
    }
    let geometry = path_geometry(&[start, end], &[])?[0];
    let mut spec = road.spec(geometry, vec![]);
    spec.auto_junctions = true;
    let section = &mut spec.lane_sections[0];
    section::set_walk(&mut section.right, -1, true);
    section::set_walk(&mut section.left, 1, true);
    spec.junction_crosswalk_width = crossing.then_some(3.);
    Ok(spec)
}

fn street_crossing(id: String, s: f64, width: f64) -> movara_core::RoadObjectSpec {
    movara_core::RoadObjectSpec {
        temporary: false,
        invalidated: false,
        radius: None,
        crossing_owner: None,
        id,
        name: "Crosswalk".into(),
        pavement: None,
        outlines: vec![],
        details: Default::default(),
        object_type: "crosswalk".into(),
        s,
        t: 0.,
        z_offset: 0.,
        hdg: std::f64::consts::FRAC_PI_2,
        length: 2. * WIDTH,
        width,
        height: 0.,
    }
}

fn parse_project(json: &str) -> Result<Project, CoreError> {
    let project: Project = serde_json::from_str(json).map_err(invalid)?;
    if project.version != 1 {
        return Err(invalid(format!(
            "Unsupported road project version {}",
            project.version
        )));
    }
    Ok(project)
}

#[derive(serde::Serialize)]
struct Station {
    road_id: i64,
    station: f64,
    length: f64,
    position: [f64; 3],
    heading: f64,
    tangent: [f64; 2],
    grade: f64,
    left_edge: [f64; 3],
    right_edge: [f64; 3],
}

/// Sample an editable road before junction splitting, independently of other roads.
/// Station is planar arc length in metres. Edges follow increasing station.
pub fn road_station(
    project: &str,
    road_id: i64,
    station: f64,
) -> Result<serde_json::Value, CoreError> {
    let sample = sample_station(&parse_project(project)?, road_id, station)?;
    serde_json::to_value(sample).map_err(invalid)
}

fn sample_station(project: &Project, road_id: i64, station: f64) -> Result<Station, CoreError> {
    let mut matches = project.roads.iter().filter(|road| road.id == road_id);
    let road = matches
        .next()
        .ok_or_else(|| invalid(format!("Unknown road ID {road_id}")))?;
    if matches.next().is_some() {
        return Err(invalid(format!("Duplicate road ID {road_id}")));
    }
    let (geometry, elevations) = alignment::reference(road)?;
    let length = geometry.length;
    if !(0.0..=length).contains(&station) {
        return Err(invalid(format!(
            "Road {road_id} station {station} is outside [0, {length}]"
        )));
    }
    let sample = road
        .spec(geometry, elevations)
        .eval_reference_line(station)?;
    let p = sample.position;
    let (sin, cos) = sample.heading.sin_cos();
    let edge = |offset: f64| [p.x - offset * sin, p.y + offset * cos, p.z];
    Ok(Station {
        road_id,
        station,
        length,
        position: [p.x, p.y, p.z],
        heading: sample.heading,
        tangent: [cos, sin],
        grade: -sample.pitch.tan(),
        left_edge: edge(f64::from(road.reverse) * WIDTH),
        right_edge: edge(-f64::from(road.forward) * WIDTH),
    })
}

/// Compile a local editor draft through the same network builder as XODR.
pub fn compile_road_project(json: &str) -> Result<RoadNetwork, CoreError> {
    #[derive(Deserialize)]
    struct Header {
        version: i64,
    }
    if serde_json::from_str::<Header>(json)
        .map_err(invalid)?
        .version
        == 2
    {
        let project: crate::RoadProject = serde_json::from_str(json).map_err(invalid)?;
        return project
            .compile()?
            .ok_or_else(|| invalid("Draw at least one road before starting a trial"));
    }
    let project = parse_project(json)?;
    if project.roads.is_empty() {
        return Err(invalid("Draw at least one road before starting a trial"));
    }
    let turns = validate_turns(&project)?;
    let mut sources = BTreeMap::new();
    let mut branches = BTreeMap::new();
    let mut crossings = Vec::new();
    let mut joins = Vec::new();
    let mut occupied: Vec<alignment::Corridor> = Vec::new();
    for road in &project.roads {
        let id = road.id;
        let (geometry, corridor) = alignment::build(road)?;
        if let Some(parent) = road.branch_of
            && !project.grid
            && branches.insert(parent, id).is_some()
        {
            return Err(invalid(format!("Road {parent} supports only one branch")));
        }
        for (prior, prior_road) in occupied.iter().zip(&project.roads) {
            let other = prior.id;
            if id == other {
                return Err(invalid(format!("Duplicate road ID {id}")));
            }
            if road.branch_of == Some(other) || prior.parent == Some(id) {
                if !corridor.at_grade() || !prior.at_grade() {
                    return Err(invalid(format!(
                        "Junction roads {id} and {other} must be straight and at grade"
                    )));
                }
            } else if project.grid
                && corridor.at_grade()
                && prior.at_grade()
                && let Some(pair) = junction::continuation(road, prior_road)
            {
                joins.push(pair);
            } else if corridor.intersects(prior) {
                if project.grid && corridor.at_grade() && prior.at_grade() {
                    crossings.push((other.min(id), other.max(id)));
                    continue;
                }
                if !corridor.elevations.is_empty() || !prior.elevations.is_empty() {
                    return Err(invalid(format!(
                        "Roads {other} and {id} need 5 m of vertical clearance across their full widths"
                    )));
                }
                return Err(invalid(format!(
                    "Roads {other} and {id} touch or overlap. Leave a gap between roads."
                )));
            }
        }
        let elevations = corridor.elevations.clone();
        occupied.push(corridor);
        sources.insert(id, (road.branch_of, road.spec(geometry, elevations)));
    }
    let mut roads = Vec::new();
    let mut junctions = Vec::new();
    for (&id, (parent, _)) in &sources {
        if let Some(parent) = parent {
            if !matches!(sources.get(parent), Some((None, _))) {
                return Err(invalid(format!(
                    "Branch {id} needs a straight main road {parent}"
                )));
            }
            crossings.push((id.min(*parent), id.max(*parent)));
        }
    }
    junction::grid(
        sources,
        crossings,
        joins,
        &turns,
        &mut roads,
        &mut junctions,
        project.grid,
    )?;
    let map = RoadLayout {
        divided_roads: vec![],
        context: Default::default(),
        name: "Road project".into(),
        roads,
        junctions,
    };
    let mut network = RoadNetwork::from_layout(&map, 2.5)?;
    if !turns.is_empty() {
        // An outbound lane with all incoming movements prohibited is still
        // inside the map. Only spawn traffic at an open end of a source road.
        let segments: BTreeMap<_, _> = map.roads.iter().map(|r| (&r.id, r)).collect();
        network.entry_lanes.retain(|&i| {
            let key = &network.driving_lanes[i].key;
            let road = segments[&key.road_id];
            if key.lane_id < 0 {
                road.predecessor.is_none()
            } else {
                road.successor.is_none()
            }
        });
    }
    Ok(network)
}

pub(crate) fn lane(id: i32, solid: bool) -> LaneSpec {
    LaneSpec {
        user_data: vec![],
        level: false,
        tapers: vec![],
        width_controls: vec![],
        seam_width: None,
        id,
        direction: None,
        lane_type: if id == 0 { "none" } else { "driving" }.into(),
        widths: if id == 0 {
            vec![]
        } else {
            vec![CubicPoly {
                s0: 0.0,
                a: WIDTH,
                b: 0.0,
                c: 0.0,
                d: 0.0,
            }]
        },
        road_marks: vec![RoadMarkSpec {
            s_offset: 0.0,
            kind: if solid { "solid" } else { "broken" }.into(),
            color: if id == 0 { "yellow" } else { "white" }.into(),
            weight: "standard".into(),
            material: "standard".into(),
            width: 0.15,
            height: 0.0,
            lane_change: if solid { "none" } else { "both" }.into(),
            type_name: None,
            type_width: None,
            lines: vec![],
            sway: vec![],
        }],
        predecessors: Default::default(),
        successors: Default::default(),
        road_works: false,
        speeds: Vec::new(),
        properties: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use movara_core::{OpenDriveSession, OpenWorldTraffic, TrafficFlowConfig};
    use serde_json::{Value, json};

    fn road() -> Value {
        json!({"id":7,"start":[0,0],"end":[10,0],"forward":2,"reverse":1})
    }

    #[test]
    fn station_reports_asymmetric_edges_even_before_crossings_are_resolved() {
        let project = json!({"version":1,"roads":[crossing(1, 0),road()]}).to_string();
        let p = road_station(&project, 7, 10.0).unwrap();
        assert_eq!(p["position"], json!([10.0, 0.0, 0.0]));
        assert_eq!(p["tangent"], json!([1.0, 0.0]));
        assert_eq!(p["left_edge"], json!([10.0, 3.5, 0.0]));
        assert_eq!(p["right_edge"], json!([10.0, -7.0, 0.0]));
    }

    #[test]
    fn station_uses_arc_length_for_either_bend_direction() {
        for bend in [-20.0, 20.0] {
            let mut arc = crossing(1, 0);
            arc["bend"] = json!(bend);
            let project = json!({"version":1,"roads":[arc]}).to_string();
            let start = road_station(&project, 1, 0.0).unwrap();
            let length = start["length"].as_f64().unwrap();
            assert!(length > 120.0);
            assert!(start["heading"].as_f64().unwrap() * bend > 0.0);
            let mid = road_station(&project, 1, length / 2.0).unwrap();
            assert!(mid["position"][0].as_f64().unwrap().abs() < 1e-9);
            assert!((mid["position"][1].as_f64().unwrap() - bend).abs() < 1e-9);
            assert!(mid["heading"].as_f64().unwrap().abs() < 1e-9);
        }
    }

    #[test]
    fn station_follows_both_ramps_and_the_deck() {
        let project = json!({"version":1,"roads":[bridge()]}).to_string();
        let peak = 1.5 * 7.0 / 115.0;
        for (s, z, grade) in [
            (57.5, 3.5, peak),
            (190., 7., 0.),
            (322.5, 3.5, -peak),
            (380., 0., 0.),
        ] {
            let p = road_station(&project, 1, s).unwrap();
            for key in ["position", "left_edge", "right_edge"] {
                assert!((p[key][2].as_f64().unwrap() - z).abs() < 1e-9);
            }
            assert!((p["grade"].as_f64().unwrap() - grade).abs() < 1e-9);
            assert!((p["left_edge"][0].as_f64().unwrap() + 3.5).abs() < 1e-9);
        }
    }

    #[test]
    fn station_rejects_invalid_inputs_and_ambiguous_ids() {
        let project = json!({"version":1,"roads":[road()]}).to_string();
        for s in [-0.1, 10.1, f64::NAN, f64::INFINITY] {
            assert!(road_station(&project, 7, s).is_err());
        }
        assert!(road_station(&project, 8, 0.).is_err());
        let mut invalid = road();
        invalid["forward"] = json!(0);
        for roads in [json!([invalid]), json!([road(), road()])] {
            assert!(road_station(&json!({"version":1,"roads":roads}).to_string(), 7, 0.).is_err());
        }
    }

    fn compile(roads: Vec<Value>) -> Result<RoadNetwork, CoreError> {
        compile_road_project(&json!({"version":1,"roads":roads}).to_string())
    }

    #[test]
    fn elevated_arc_crosses_without_creating_a_junction() {
        let mut arc = json!({"id":1,"start":[-100,0],"end":[100,0],"forward":1,"reverse":1,"bend":30,"elevation":7});
        let ground = json!({"id":2,"start":[0,20],"end":[0,60],"forward":1,"reverse":1});
        let net = compile(vec![arc.clone(), ground.clone()]).unwrap();
        assert!(net.signals.is_empty());
        assert_eq!(net.entry_lanes.len(), 4);
        for lane in net.driving_lanes.iter().filter(|l| l.key.road_id == "1") {
            let points = &lane.polyline;
            assert!(points.iter().all(|p| (p.z - 7.0).abs() < 1e-6));
            assert!((points[points.len() / 2].y - 30.0).abs() < 2.0);
            assert!(lane.length > 200.0);
        }
        arc["elevation"] = json!(0);
        assert!(compile(vec![arc.clone(), ground]).is_err());
        arc["bend"] = json!(-71);
        assert!(compile(vec![arc]).is_err());
    }

    fn bridge() -> Value {
        json!({"id":1,"start":[0,-190],"end":[0,190],"forward":1,"reverse":1,
               "elevation":7,"ramp_length":115})
    }

    fn crossing(id: i32, y: i32) -> Value {
        json!({"id":id,"start":[-60,y],"end":[60,y],"forward":1,"reverse":1})
    }

    #[test]
    fn ramps_return_to_ground_and_clear_both_crossings() {
        let net = compile(vec![bridge(), crossing(2, -56), crossing(3, 56)]).unwrap();
        assert_eq!(net.entry_lanes.len(), 6);
        assert!(net.signals.is_empty());
        for lane in net.driving_lanes.iter().filter(|l| l.key.road_id == "1") {
            let points = &lane.polyline;
            assert!(points[0].z.abs() < 1e-9 && points.last().unwrap().z.abs() < 1e-9);
            for p in points {
                let t = ((190.0 - p.y.abs()) / 115.0).min(1.0);
                assert!((p.z - 7.0 * t * t * (3.0 - 2.0 * t)).abs() < 1e-9);
            }
        }
        let road: Road = serde_json::from_value(bridge()).unwrap();
        let (_, corridor) = alignment::build(&road).unwrap();
        let profile = &corridor.elevations;
        for (poly, end) in profile.iter().zip([115., 265., 380.]) {
            assert!(poly.deriv(poly.s0).abs() < 1e-9 && poly.deriv(end).abs() < 1e-9);
        }
    }

    #[test]
    fn checks_ramp_clearance_across_the_whole_road_in_either_order() {
        for side in [-1, 1] {
            // At |y|=114 the centre clears 5 m but the outer edge does not.
            assert!(compile(vec![bridge(), crossing(2, 114 * side)]).is_err());
            assert!(compile(vec![crossing(2, 114 * side), bridge()]).is_err());
            assert!(compile(vec![bridge(), crossing(2, 105 * side)]).is_ok());
            let mut upper = crossing(2, 114 * side);
            upper["elevation"] = json!(10);
            assert!(compile(vec![bridge(), upper]).is_err());
        }
    }

    #[test]
    fn ramp_limits_use_arc_length_and_allow_a_shared_crest() {
        let mut draft = bridge();
        for ramp in [-1, 104, 191] {
            draft["ramp_length"] = json!(ramp);
            assert!(compile(vec![draft.clone()]).is_err());
        }
        draft["bend"] = json!(50);
        assert!(compile(vec![draft.clone()]).is_ok());
        draft["bend"] = json!(0);
        for ramp in [0, 105, 190] {
            draft["ramp_length"] = json!(ramp);
            assert!(compile(vec![draft.clone()]).is_ok());
        }
        draft["elevation"] = json!(0);
        assert!(compile(vec![draft]).is_err());
        assert!(compile(vec![bridge()]).is_ok());
    }

    fn tee(main: i32, branch: i32, side: i32) -> Vec<Value> {
        vec![
            json!({"id":7,"start":[-48,-64],"end":[48,64],"forward":main,"reverse":main}),
            json!({"id":9,"start":[0,0],"end":[-48*side,36*side],"forward":branch,"reverse":branch,"branch_of":7}),
        ]
    }

    #[test]
    fn rotated_tees_connect_all_lanes_and_bind_the_stop_only_to_inbound_traffic() {
        for (main, branch, side) in [(1, 1, 1), (2, 1, -1), (4, 3, 1), (1, 4, -1)] {
            let mut draft = tee(main, branch, side);
            draft.reverse();
            let net = compile(draft).unwrap();
            assert_eq!(net.entry_lanes.len(), (main * 2 + branch) as usize);
            assert_eq!(net.exit_lanes.len(), net.entry_lanes.len());
            let sign = &net.signals[0];
            assert_eq!(sign.sign, Some(movara_core::TrafficSign::Stop));
            assert_eq!(sign.lane_indices.len(), branch as usize);
            assert!(sign.lane_indices.iter().all(|&i| {
                let key = &net.driving_lanes[i].key;
                key.road_id == "9" && key.lane_id > 0
            }));
            assert_eq!(
                net.pavement_marks[0].kind,
                movara_core::road_layout::PavementKind::StopLine
            );
            assert_eq!(net.pavement_marks[0].length, WIDTH * f64::from(branch));
            for lane in &net.driving_lanes {
                if lane.is_junction_lane {
                    assert_eq!(lane.predecessors.len(), 1);
                    assert_eq!(lane.successors.len(), 1);
                    assert!(lane.length > 10.);
                }
                for &i in &lane.successors {
                    let next = &net.driving_lanes[i];
                    let a = lane.polyline.last().unwrap();
                    let b = next.polyline[0];
                    assert!(
                        (a.x - b.x).hypot(a.y - b.y) < 1e-6,
                        "{:?} to {:?}",
                        lane.key,
                        next.key
                    );
                }
            }
        }
    }

    #[test]
    fn traffic_stops_then_drives_through_the_tee() {
        use std::collections::BTreeSet;
        for count in [1, 2] {
            let net = compile(tee(count, 1, 1)).unwrap();
            let config = TrafficFlowConfig {
                target_vehicle_count: net.entry_lanes.len(),
                target_cyclist_count: Some(0),
                ..Default::default()
            };
            let branch = net.signals[0].lane_indices[0];
            let mut session =
                OpenDriveSession::new(OpenWorldTraffic::new(net, config, 2026).unwrap());
            let car = session
                .traffic()
                .vehicles()
                .iter()
                .find(|v| v.lane_index == branch)
                .unwrap()
                .id;
            let mut stopped = 0;
            let mut exited = false;
            let mut paths = BTreeSet::new();
            for _ in 0..6000 {
                session.step(0.02).unwrap();
                let traffic = session.traffic();
                for v in traffic.vehicles() {
                    let lane = &traffic.network().driving_lanes[v.lane_index];
                    if v.id == car {
                        if lane.index == branch && v.speed < 0.01 {
                            stopped += 1;
                        }
                        if lane.successors.is_empty() {
                            exited = true;
                        }
                    }
                    if lane.is_junction_lane {
                        let lanes = &traffic.network().driving_lanes;
                        let from = &lanes[lane.predecessors[0]].key;
                        let to = &lanes[lane.successors[0]].key;
                        paths.insert((from.road_id.clone(), to.road_id.clone()));
                    }
                }
            }
            assert!(stopped >= 50, "stopped {stopped} ticks");
            assert!(exited, "{count} lanes, used {paths:?}");
            assert!(paths.contains(&("9".into(), "7:end".into())));
            assert!(paths.contains(&("9".into(), "7".into())));
            assert!(paths.iter().any(|(_, to)| to == "9"));
            assert!(paths.iter().any(|(from, to)| from != "9" && to != "9"));
            assert!(session.traffic().total_despawned() > 10);
        }
    }

    #[test]
    fn rejects_invalid_branch_geometry_and_parentage() {
        for (key, val) in [
            ("branch_of", json!(9)),
            ("branch_of", json!(42)),
            ("end", json!([-36, 42])),
            ("start", json!([10, 10])),
            ("end", json!([-12, 9])),
        ] {
            let mut roads = tee(1, 1, 1);
            roads[1][key] = val;
            assert!(compile(roads).is_err());
        }
        let mut roads = tee(1, 1, 1);
        roads.push(
            json!({"id":10,"branch_of":7,"start":[0,0],"end":[48,-36],"forward":1,"reverse":1}),
        );
        assert!(compile(roads).unwrap_err().to_string().contains("only one"));
    }

    #[test]
    fn asymmetric_road_preserves_lane_keys_direction_and_markings() {
        let net = compile(vec![road()]).unwrap();
        assert_eq!(net.driving_lanes.len(), 3);
        assert_eq!(net.road_markings.len(), 4);
        assert_eq!(
            net.road_markings
                .iter()
                .filter(|mark| mark.spec.kind == "broken")
                .count(),
            1
        );
        for lane in &net.driving_lanes {
            assert_eq!(lane.key.road_id, "7");
            let start = lane.polyline[0];
            let (x, y) = match lane.key.lane_id {
                -1 => (0., -1.75),
                -2 => (0., -5.25),
                1 => (10., 1.75),
                _ => panic!("unexpected lane"),
            };
            assert_eq!((start.x, start.y), (x, y));
            assert_eq!(lane.polyline.last().unwrap().x, 10. - x);
            assert!(lane.widths.iter().all(|&width| width == WIDTH));
        }
    }

    #[test]
    fn shortest_trial_moves_and_replenishes_traffic() {
        let net = compile(vec![road()]).unwrap();
        let config = TrafficFlowConfig {
            target_vehicle_count: net.driving_lanes.len(),
            target_cyclist_count: Some(0),
            ..Default::default()
        };
        let mut session = OpenDriveSession::new(OpenWorldTraffic::new(net, config, 2026).unwrap());
        assert_eq!(session.traffic().vehicles().len(), 3);
        session.step(0.02).unwrap();
        assert!(
            session
                .traffic()
                .vehicles()
                .iter()
                .all(|v| v.s_along_lane > 5.0)
        );
        for _ in 0..100 {
            session.step(0.02).unwrap();
            assert!(!session.traffic().vehicles().is_empty());
        }
        assert!(session.traffic().total_despawned() >= 3);
    }

    #[test]
    fn checks_road_surfaces_including_wider_forward_side() {
        for (start, end) in [
            ([5, -20], [5, 20]),
            ([10, 0], [20, 0]),
            ([0, -10], [20, -10]),
            ([-10, 0], [5, 0]),
        ] {
            let other = json!({"id":9,"start":start,"end":end,"forward":1,"reverse":1});
            assert!(
                compile(vec![road(), other])
                    .unwrap_err()
                    .to_string()
                    .contains("7 and 9")
            );
        }
        let other = json!({"id":9,"start":[0,8],"end":[20,8],"forward":1,"reverse":1});
        let net = compile(vec![road(), other]).unwrap();
        assert_eq!(net.entry_lanes.len(), 5);
        assert_eq!(net.exit_lanes.len(), 5);
    }

    #[test]
    fn rejects_invalid_drafts_before_network_build() {
        assert!(compile_road_project("invalid").is_err());
        assert!(
            compile_road_project(r#"{"version":999,"roads":[]}"#)
                .unwrap_err()
                .to_string()
                .contains("version 999")
        );
        assert!(compile(vec![]).is_err());
        assert!(
            compile(vec![road(), road()])
                .unwrap_err()
                .to_string()
                .contains("Duplicate")
        );
        for (key, value) in [
            ("id", json!(0)),
            ("id", json!(-1)),
            ("forward", json!(5)),
            ("reverse", json!(0)),
            ("forward", json!(1.5)),
            ("end", json!([9.99, 0])),
            ("end", json!([5001, 0])),
        ] {
            let mut bad = road();
            bad[key] = value;
            assert!(compile(vec![bad]).is_err());
        }
    }
}
