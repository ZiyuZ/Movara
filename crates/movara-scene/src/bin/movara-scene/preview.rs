//! Self-contained north-up review sheet. Draw the compiled lane boundaries,
//! including junction connectors, rather than approximating road widths.
use movara_core::Vec3;
use movara_scene::junction_options;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write};

fn xy(p: &Value) -> [f64; 2] {
    [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]
}

fn title(item: &Value) -> String {
    item["id"]
        .as_str()
        .unwrap()
        .replace(
            |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'),
            " ",
        )
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The CLI passes a validated draft together with its compiled network.
pub fn render(
    project: &Value,
    scene: &Value,
    network: &movara_core::RoadNetwork,
) -> Result<String, String> {
    let roads = project["roads"].as_array().unwrap();
    let buildings = scene["buildings"].as_array().unwrap();
    let plazas = scene["plazas"].as_array().unwrap();
    let trees = scene["trees"].as_array().unwrap();

    let (mut min, mut max) = (network.bounds_min, network.bounds_max);
    let mut include = |[x, y]: [f64; 2], radius: f64| {
        min.x = min.x.min(x - radius);
        min.y = min.y.min(y - radius);
        max.x = max.x.max(x + radius);
        max.y = max.y.max(y + radius);
    };
    for lane in &network.road_surfaces {
        for p in lane.inner_boundary.iter().chain(&lane.outer_boundary) {
            include([p.x, p.y], 0.);
        }
    }
    for item in plazas.iter().chain(buildings) {
        for p in item["footprint"].as_array().unwrap() {
            include(xy(p), 0.);
        }
    }
    for tree in trees {
        include(
            xy(&tree["position"]),
            tree["crown_diameter"].as_f64().unwrap() * 0.5,
        );
    }
    let scale = (1120. / (max.x - min.x)).min(720. / (max.y - min.y));
    let map_height = ((max.y - min.y) * scale + 88.).max(240.).ceil();
    let project_xy = |[x, y]: [f64; 2]| {
        (
            640. + (x - (min.x + max.x) * 0.5) * scale,
            68. + map_height * 0.5 - (y - (min.y + max.y) * 0.5) * scale,
        )
    };
    let points = |coords: &mut dyn Iterator<Item = [f64; 2]>| {
        let mut s = String::new();
        for p in coords {
            let (x, y) = project_xy(p);
            write!(s, "{x:.3},{y:.3} ").unwrap();
        }
        s
    };

    let mut rules = BTreeMap::new();
    for road in roads {
        let id = road["id"].as_i64().unwrap();
        for turn in road["turns"].as_array().into_iter().flatten() {
            let cross = turn["cross"].as_i64().unwrap();
            let allowed = turn["allowed"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" / ");
            rules
                .entry([id.min(cross), id.max(cross)])
                .or_insert_with(Vec::new)
                .push(format!(
                    "R{id} at R{cross}   ·   lane {:+}   ·   {allowed}",
                    turn["lane"].as_i64().unwrap()
                ));
        }
    }
    let rows = rules.values().map(Vec::len).sum::<usize>();
    let height = map_height + 122. + rows as f64 * 28.;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="{height}" viewBox="0 0 1280 {height}" font-family="Segoe UI,Arial,sans-serif" font-size="16" fill="#213c43">
<title>Movara road plan</title>
<rect width="1280" height="{height}" fill="#fcfcf9"/>
<rect y="68" width="1280" height="{map_height}" fill="#e7eee7"/>
<text x="32" y="43" font-size="23" font-weight="700">Movara  /  Road plan</text>
<text x="1200" y="42" text-anchor="end">{} roads  ·  {} buildings  ·  {} plazas  ·  {} trees</text>
<path d="M1241 13 l-9 23 9 -5 9 5Z"/><text x="1241" y="55" text-anchor="middle" font-weight="700">N</text>
"##,
        roads.len(),
        buildings.len(),
        plazas.len(),
        trees.len()
    );
    for (items, color, outline) in [
        (plazas, "#f6e7c8", "#bda982"),
        (buildings, "#dba980", "#955e44"),
    ] {
        for item in items {
            let path = points(&mut item["footprint"].as_array().unwrap().iter().map(xy));
            let name = title(item);
            writeln!(svg,r#"<polygon points="{path}" stroke="{outline}" fill="{color}" stroke-linejoin="round"><title>{name}</title></polygon>"#).unwrap();
        }
    }
    for tree in trees {
        let (x, y) = project_xy(xy(&tree["position"]));
        let r = tree["crown_diameter"].as_f64().unwrap() * 0.5 * scale;
        writeln!(svg,r##"<circle cx="{x:.2}" cy="{y:.2}" r="{r:.2}" fill="#68a483" fill-opacity=".85" stroke="#347056"><title>{}</title></circle>"##,title(tree)).unwrap();
    }
    let planar = |p: &Vec3| [p.x, p.y];
    let elevated = |path: &[Vec3]| path.iter().any(|p| p.z > 0.);
    for (deck, color) in [(false, "#465760"), (true, "#24788b")] {
        for lane in &network.road_surfaces {
            if elevated(&lane.inner_boundary) != deck {
                continue;
            }
            let path = points(
                &mut lane
                    .inner_boundary
                    .iter()
                    .chain(lane.outer_boundary.iter().rev())
                    .map(planar),
            );
            writeln!(
                svg,
                r#"<polygon points="{path}" fill="{color}" stroke="{color}" stroke-width=".65"/>"#
            )
            .unwrap();
        }
        for mark in &network.road_markings {
            if elevated(&mark.polyline) != deck {
                continue;
            }
            let path = points(&mut mark.polyline.iter().map(planar));
            let paint = if mark.spec.color == "yellow" {
                "#ffc964"
            } else {
                "#f5f7f6"
            };
            let dash = if mark.spec.kind == "broken" {
                format!("{:.2} {:.2}", (scale * 3.).max(2.), (scale * 4.).max(3.))
            } else {
                "none".into()
            };
            let width = (mark.spec.width * scale).max(0.65);
            writeln!(svg,r#"<polyline points="{path}" stroke="{paint}" stroke-width="{width:.2}" stroke-dasharray="{dash}" fill="none"/>"#).unwrap();
        }
    }
    for road in roads {
        let (x, y) = project_xy(xy(&road[if road.get("branch_of").is_some() {
            "end"
        } else {
            "start"
        }]));
        let id = road["id"].as_i64().unwrap();
        let half = 11 + id.to_string().len() * 5;
        let width = half * 2;
        let color = if road["elevation"].as_f64().unwrap_or_default() > 0. {
            "#107285"
        } else {
            "#193740"
        };
        writeln!(svg,r#"<g transform="translate({x:.2} {y:.2})"><rect x="-{half}" y="-13" width="{width}" height="26" rx="5" fill="{color}" stroke="white"/><text y="5" text-anchor="middle" fill="white" font-weight="700">R{id}</text></g>"#).unwrap();
    }

    let foot = map_height + 68.;
    let unit = 10f64.powf((160. / scale).log10().floor());
    let metres = if 5. * unit * scale <= 160. {
        5. * unit
    } else if 2. * unit * scale <= 160. {
        2. * unit
    } else {
        unit
    };
    let length = metres * scale;
    writeln!(svg,r##"<g transform="translate(32 {foot})">
<path d="M0 22v9h{length:.2}v-9" stroke="#213c43" stroke-width="3" fill="none"/>
<text x="180" y="33">{metres} m</text>
<g transform="translate(430 20)">
<rect width="14" height="14" fill="#24788b"/><text x="22" y="13">Bridge</text>
<rect x="120" width="14" height="14" fill="#dba980"/><text x="142" y="13">Building</text>
<rect x="245" width="14" height="14" fill="#f6e7c8" stroke="#bda982"/><text x="267" y="13">Plaza</text>
<circle cx="362" cy="7" r="7" fill="#68a483"/><text x="378" y="13">Tree</text>
<circle cx="480" cy="7" r="7" fill="#bd452c"/><text x="496" y="13">Allowed turns by lane</text>
</g></g>"##).unwrap();
    if !rules.is_empty() {
        let options = junction_options(&project.to_string()).map_err(|e| e.to_string())?;
        let mut row = foot + 69.;
        for (i, (pair, lines)) in rules.iter().enumerate() {
            let junction = options
                .as_array()
                .unwrap()
                .iter()
                .find(|j| j["roads"] == json!(pair))
                .ok_or("Missing turn location")?;
            let (x, y) = project_xy(xy(&junction["position"]));
            let tag = i + 1;
            writeln!(svg,r##"<g transform="translate({x:.2} {y:.2})"><circle r="13" stroke="white" fill="#bd452c"/><text y="5" text-anchor="middle" fill="white" font-weight="700">{tag}</text></g>"##).unwrap();
            for line in lines {
                writeln!(svg,r##"<text x="32" y="{row}"><tspan fill="#bd452c" font-weight="700">{tag}</tspan><tspan x="88">{line}</tspan></text>"##).unwrap();
                row += 28.;
            }
        }
    }
    svg.push_str("</svg>");
    Ok(svg)
}
#[cfg(test)]
mod tests {
    use super::*;
    use movara_scene::{compile_road_project, edit_draft};

    fn render(project: &Value, scene: &Value) -> Result<String, String> {
        let draft = edit_draft(project.clone(), scene.clone(), json!([]))?;
        let network = compile_road_project(&project.to_string()).map_err(|e| e.to_string())?;
        super::render(project, &draft["scene"], &network)
    }

    #[test]
    fn map_includes_both_directions_and_escapes_scene_ids() {
        let project = json!({"version":1,"roads":[{"id":12,"start":[0,0],"end":[100,0],"forward":2,"reverse":1,"bend":18}]});
        let scene = json!({"trees":[{"id":"oak & <pine>","height":10,"position":[15,55,0],"crown_diameter":4}],
            "buildings":[{"id":"hall","elevation":0,"height":10,"footprint":[[0,50],[5,50],[5,60],[0,60]]}]});
        let sheet = render(&project, &scene).unwrap();
        assert!(sheet.contains("oak &amp; &lt;pine&gt;") && sheet.contains(">hall</title>"));
        assert!(sheet.contains(">R12</text>"));
        assert_eq!(sheet.matches("<polygon ").count(), 4);
        assert!(sheet.contains("stroke-dasharray="));
        assert_eq!(sheet, render(&project, &scene).unwrap());
    }

    #[test]
    fn turn_note_references_source_roads_and_signed_lane() {
        let project = json!({"version":1,"grid":true,"roads":[
            {"id":1,"start":[-60,0],"end":[60,0],"forward":1,"reverse":1,"turns":[{"cross":2,"lane":-1,"allowed":["left"]}]},
            {"id":2,"start":[0,-60],"end":[0,60],"forward":1,"reverse":1}
        ]});
        let sheet = render(&project, &json!({})).unwrap();
        assert!(sheet.contains("R1 at R2   ·   lane -1   ·   left"));
        assert!(sheet.contains("translate(640.00 "));
    }

    #[test]
    fn bridge_surfaces_overlay_ground() {
        let project = json!({"version":1,"roads":[
            {"id":1,"start":[-180,0],"end":[180,0],"forward":1,"reverse":1,"elevation":7,"ramp_length":115},
            {"id":2,"start":[0,-60],"end":[0,60],"forward":1,"reverse":1}
        ]});
        let sheet = render(&project, &json!({})).unwrap();
        assert!(sheet.find("#465760").unwrap() < sheet.find("#24788b").unwrap());
        assert!(sheet.matches("#24788b").count() > 1);
    }
}
