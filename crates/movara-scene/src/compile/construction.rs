//! Shared geometry constructors.
use crate::model::{AuthoredLane, AuthoredRoad, AuthoredSection};
use crate::{
    compile::{path_geometry, section},
    invalid,
};

use movara_core::{CoreError, CubicPoly, road_layout::RoadMarkSpec};

pub(crate) const WIDTH: f64 = 3.5;

/// Two-way straight local road with sidewalks. The scene compiler resolves crossings on the authored axes.
pub fn straight_road(
    id: i64,
    start: [f64; 2],
    end: [f64; 2],
    crossing: bool,
) -> Result<AuthoredRoad, CoreError> {
    if id <= 0 {
        return Err(invalid("Road ID must be positive"));
    }
    let geometry = path_geometry(&[start, end], &[])?[0];
    let mut spec = AuthoredRoad {
        auto_junctions: true,
        roundabout: false,
        junction_crosswalk_width: None,
        control_points: vec![],
        corner_radii: vec![],
        tangents: vec![],
        reference_controls: vec![],
        stencils: vec![],
        reference_base: vec![],
        median_guardrail: false,
        bike_guardrail: false,
        ramp_anchor: None,
        spec: movara_core::RoadSpec {
            shifted_reference: false,

            infrastructure: Default::default(),
            railroad: None,
            user_data: vec![],
            id: id.to_string(),
            name: format!("Road {id}"),
            length: geometry.length,
            junction_id: None,
            right_hand_traffic: true,
            types: Vec::new(),
            predecessor: None,
            successor: None,
            geometries: vec![geometry],
            elevations: vec![],
            bank_angles: vec![],
            lateral_surface: Default::default(),
            lane_offsets: vec![],
            temporary_lanes: None,
            lane_sections: vec![AuthoredSection {
                user_data: vec![],
                length: None,
                s: 0.0,
                center: Some(lane(0, true)),
                left: vec![lane(1, true)],
                right: vec![lane(-1, true)],
            }],
            signals: vec![],
            signal_references: vec![],
            objects: vec![],
        },
    };
    let section = &mut spec.lane_sections[0];
    section::set_walk(&mut section.right, -1, true);
    section::set_walk(&mut section.left, 1, true);
    spec.junction_crosswalk_width = crossing.then_some(3.);
    Ok(spec)
}

pub(crate) fn road_crossing(id: String, s: f64, width: f64) -> movara_core::RoadObjectSpec {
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

pub(crate) fn lane(id: i32, solid: bool) -> AuthoredLane {
    AuthoredLane {
        tapers: vec![],
        width_controls: vec![],
        seam_width: None,
        spec: movara_core::LaneSpec {
            taper: None,
            user_data: vec![],
            level: false,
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
        },
    }
}
