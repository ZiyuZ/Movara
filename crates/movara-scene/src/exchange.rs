//! Static exchange from the current compiled revision. Never replay the source XML.
mod context;
mod infrastructure;
mod lanes;
mod lateral;
mod objects;
mod projection;
mod rail;
mod roadside;
mod sign_rules;

use crate::{RoadProject, invalid};
use movara_core::{CoreError, RoadNetwork, road_layout::*};
use xmlwriter::{Indent, Options, XmlWriter};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, serde::Serialize)]
pub struct XodrExport {
    pub xml: String,
    /// Details retained by the project, outside the static exchange profile.
    pub warnings: Vec<String>,
}

impl RoadProject {
    /// Export the editable layout after junction resolution. Verify connectivity
    /// by importing the generated document before handing it to the caller.
    pub fn export_xodr(&self) -> Result<XodrExport, CoreError> {
        let build = self.build()?;
        let resolved = build.resolved(self)?;
        let mut layout = resolved.clone();
        let net = build
            .network
            .as_ref()
            .ok_or_else(|| invalid("Cannot export an empty road project"))?;
        let mut warnings = self.import_warnings().to_vec();
        if let Some(only) = self.source_only() {
            warnings.push("Imported XML is regenerated from modeled fields only. Unmodeled attributes and extensions are omitted.".into());
            for (tag, n) in only {
                if tag == "geoReference" {
                    continue;
                }
                warnings.push(format!("Source-only element <{tag}> omitted ({n})"));
            }
        }
        projection::group_signals(&mut layout);
        crate::compile::guardrails::project(self.layout(), &mut layout, &build.spans, net)?;
        // Preserve unresolved bindings in the source project. A static file must not point at an absent controller.
        for j in &mut layout.junctions {
            j.context.controllers.retain(|binding| {
                let found = layout
                    .context
                    .controllers
                    .iter()
                    .any(|c| c.id == binding.id);
                if !found {
                    warnings.push(format!(
                        "Junction {}: omitted unresolved controller binding {} from export",
                        j.id, binding.id
                    ));
                }
                found
            });
        }
        if layout
            .roads
            .iter()
            .flat_map(|r| &r.lane_sections)
            .flat_map(|s| s.left.iter().chain(&s.right))
            .any(|l| l.taper.is_some())
        {
            warnings.push("Movara transition paths and zero-width tip contacts use movara.transition userData. Other readers see pavement widths and restricted lanes only.".into());
        }
        let ids = projection::Ids::new(&layout);
        let omitted = projection::normalize_pavement(&mut layout);
        if omitted > 0 {
            warnings.push(format!("Kept physical sidewalk and shoulder links. Omitted {omitted} duplicate outgoing lane links from junction entries."));
        }
        // Some independent readers only recognize decimal road and junction IDs.
        if ids.changed() {
            warnings.push("Generated numeric road and junction identifiers for exchange.".into());
        }
        if layout
            .roads
            .iter()
            .flat_map(|r| &r.objects)
            .any(|o| o.crossing_owner.is_some())
        {
            warnings.push("Crossing roles and junction bindings use movara.crossing metadata. Other readers may only retain the crossing geometry.".into());
        }
        ids.apply(&mut layout);
        let mut x = Xml(XmlWriter::new(Options {
            indent: Indent::Spaces(2),
            ..Default::default()
        }));
        x.0.write_declaration();
        x.start("OpenDRIVE");
        x.start("header");
        x.attr("revMajor", 1);
        x.attr("revMinor", 9);
        x.attr("name", &layout.name);
        x.header_context(&layout.context);
        x.end();
        if layout
            .roads
            .iter()
            .flat_map(|r| &r.objects)
            .any(|o| o.object_type == "-1")
        {
            warnings.push("Legacy object type -1 mapped to none".into());
        }
        if layout
            .roads
            .iter()
            .flat_map(|r| &r.objects)
            .any(|o| o.pavement.is_some())
        {
            warnings.push("Road marks use movara.pavement metadata. Other editors may ignore their symbol types.".into());
        }
        if layout
            .roads
            .iter()
            .flat_map(|r| &r.objects)
            .any(|o| o.details.surface.as_ref().is_some_and(|s| s.file.is_some()))
        {
            warnings.push("Object CRG references retain their paths. Supply the external surface files alongside the map.".into());
        }
        let tips = projection::TransitionTips::new(&layout);
        for (r, original) in layout.roads.iter().zip(&resolved.roads) {
            let source_id = build
                .spans
                .get(&original.id)
                .map_or(&original.id, |s| &s.road);
            x.road(r, source_id, &tips)?;
        }
        x.controllers(&layout.context);
        for (j, original) in layout.junctions.iter().zip(&resolved.junctions) {
            if !j.blocked_entries.is_empty() {
                return Err(invalid(format!(
                    "Junction {} contains blocked entries outside the static export profile",
                    original.id
                )));
            }
            x.junction(j);
        }
        x.junction_groups(&layout.context);
        x.stations(&layout.context);
        x.end();
        let xml = x.finish(&layout.context);
        // Procedural strips become editable flags again on import. Verify
        // them in world coordinates alongside the authored object checks.
        for (road, source) in layout.roads.iter_mut().zip(&resolved.roads) {
            road.objects.truncate(source.objects.len());
        }
        let restored = Self::from_xodr("export", xml.clone())?;
        let restored_build = restored.build()?;
        let restored_layout = restored_build.resolved(&restored)?;
        if layout.roads.len() != restored_layout.roads.len()
            || layout.context != restored_layout.context
            || layout
                .junctions
                .iter()
                .map(|j| &j.context)
                .ne(restored_layout.junctions.iter().map(|j| &j.context))
        {
            return Err(invalid(
                "Map, junction or signal controller context changed during exchange",
            ));
        }
        for (expected, actual) in layout.roads.iter().zip(&restored_layout.roads) {
            if expected.signal_references != actual.signal_references
                || expected.user_data != actual.user_data
                || expected.types != actual.types
                || expected
                    .signals
                    .iter()
                    .map(|s| &s.details)
                    .ne(actual.signals.iter().map(|s| &s.details))
            {
                return Err(invalid(format!(
                    "Road or signal metadata changed during export of road {}",
                    expected.id
                )));
            }
            if expected.lateral_surface != actual.lateral_surface {
                return Err(invalid(format!(
                    "Lateral surface changed during export of road {}",
                    expected.id
                )));
            }
            if expected.objects.len() != actual.objects.len()
                || expected.objects.iter().zip(&actual.objects).any(|(a, b)| {
                    a.id != b.id
                        || a.details != b.details
                        || a.outlines != b.outlines
                        || a.crossing_owner != b.crossing_owner
                })
            {
                return Err(invalid(format!(
                    "Object details changed during export of road {}",
                    expected.id
                )));
            }
            if expected.infrastructure != actual.infrastructure {
                return Err(invalid(format!(
                    "Structure, object reference or surface changed during export of road {}",
                    expected.id
                )));
            }
            if expected.railroad != actual.railroad {
                return Err(invalid(format!(
                    "Railroad contacts changed during export of road {}",
                    expected.id
                )));
            }
            if expected.temporary_lanes != actual.temporary_lanes {
                return Err(invalid(format!(
                    "Temporary layer changed during export of road {}",
                    expected.id
                )));
            }
            let metadata = |s: &movara_core::road_layout::LaneSection| {
                (
                    s.user_data.clone(),
                    s.center
                        .as_ref()
                        .map(|c| c.user_data.clone())
                        .unwrap_or_default(),
                )
            };
            if expected
                .lane_sections
                .iter()
                .map(metadata)
                .ne(actual.lane_sections.iter().map(metadata))
            {
                return Err(invalid(format!(
                    "Lane section metadata changed during export of road {}",
                    expected.id
                )));
            }
            let links = |road: &RoadSpec| {
                road.lane_sections
                    .iter()
                    .flat_map(|s| s.left.iter().chain(&s.right))
                    .map(|l| {
                        (
                            l.id,
                            l.lane_type.clone(),
                            l.taper,
                            l.predecessors.clone(),
                            l.successors.clone(),
                            l.road_works,
                            l.direction,
                            l.level,
                            l.properties.clone(),
                            l.user_data.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            if links(expected) != links(actual) {
                return Err(invalid(format!(
                    "Lane contacts changed during export of road {}",
                    expected.id
                )));
            }
        }
        let other = restored_build
            .network
            .as_ref()
            .ok_or_else(|| invalid("Empty road network after export"))?;
        if net.view.guardrails != other.view.guardrails {
            return Err(invalid("Guardrail geometry changed on OpenDRIVE reimport"));
        }
        if ids.changed() {
            // Check in both namespaces. First compile what another reader will
            // see. Then restore the project's names for a strict comparison.
            let mut original_names = restored_layout.clone();
            ids.inverse().apply(&mut original_names);
            check_network(net, &RoadNetwork::from_layout(&original_names, 2.5)?)?;
        } else {
            check_network(net, other)?;
        }
        Ok(XodrExport { xml, warnings })
    }
}

fn check_network(a: &RoadNetwork, b: &RoadNetwork) -> Result<(), CoreError> {
    if a.driving_lanes.len() != b.driving_lanes.len()
        || a.driving_lanes.iter().zip(&b.driving_lanes).any(|(x, y)| {
            x.key != y.key
                || x.successors != y.successors
                || x.merge_into != y.merge_into
                || x.speed_limit != y.speed_limit
                || x.speed_changes != y.speed_changes
                || x.polyline != y.polyline
                || x.widths != y.widths
        })
        || a.sidewalk_keys != b.sidewalk_keys
        || a.sidewalk_links != b.sidewalk_links
        || a.view.road_surfaces != b.view.road_surfaces
        || a.view.road_markings != b.view.road_markings
        || a.view.crosswalks != b.view.crosswalks
        || a.view.junction_corners != b.view.junction_corners
    {
        return Err(invalid(
            "Road geometry or connectivity changed on OpenDRIVE reimport",
        ));
    }
    Ok(())
}

struct Xml(XmlWriter);
fn contact(c: ContactPoint) -> &'static str {
    match c {
        ContactPoint::Start => "start",
        ContactPoint::End => "end",
    }
}
impl Xml {
    fn start(&mut self, name: &str) {
        self.0.start_element(name)
    }
    fn end(&mut self) {
        self.0.end_element()
    }
    fn attr(&mut self, key: &str, value: impl std::fmt::Display) {
        // xmlwriter escapes the delimiter only. Preserve whitespace through XML normalization.
        let mut v = value.to_string();
        if v.contains(['&', '<', '\n', '\r', '\t']) {
            v = v
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('\n', "&#10;")
                .replace('\r', "&#13;")
                .replace('\t', "&#9;");
        }
        self.0.write_attribute(key, &v);
    }
    fn polys(&mut self, name: &str, offset: &str, polys: &[CubicPoly]) {
        for p in polys {
            self.start(name);
            self.attr(offset, p.s0);
            for (k, v) in [("a", p.a), ("b", p.b), ("c", p.c), ("d", p.d)] {
                self.attr(k, v)
            }
            self.end();
        }
    }
    fn road(
        &mut self,
        r: &RoadSpec,
        source_id: &str,
        tips: &projection::TransitionTips,
    ) -> Result<(), CoreError> {
        self.start("road");
        self.attr("name", &r.name);
        self.attr("length", r.length);
        self.attr("id", &r.id);
        self.attr("junction", r.junction_id.as_deref().unwrap_or("-1"));
        self.attr("rule", if r.right_hand_traffic { "RHT" } else { "LHT" });
        if r.predecessor.is_some() || r.successor.is_some() {
            self.start("link");
            for (tag, link) in [("predecessor", &r.predecessor), ("successor", &r.successor)] {
                let Some(link) = link else { continue };
                self.start(tag);
                self.attr(
                    "elementType",
                    match link.element_type {
                        LinkElementType::Road => "road",
                        LinkElementType::Junction => "junction",
                    },
                );
                self.attr("elementId", &link.element_id);
                if let Some(point) = link.contact_point {
                    self.attr("contactPoint", contact(point))
                }
                self.end();
            }
            self.end();
        }
        for t in &r.types {
            self.start("type");
            self.attr("s", t.s);
            self.attr("type", &t.kind);
            if let Some(code) = &t.country {
                self.attr("country", code);
            }
            if let Some(speed) = t.speed {
                self.start("speed");
                match speed {
                    RoadSpeed::LimitMps(mps) => self.attr("max", mps),
                    RoadSpeed::Unlimited => self.attr("max", "no limit"),
                    RoadSpeed::Undefined => self.attr("max", "undefined"),
                }
                self.attr("unit", "m/s");
                self.end();
            }
            self.end();
        }
        self.start("planView");
        for g in &r.geometries {
            self.geometry(g)
        }
        self.end();
        if !r.elevations.is_empty() {
            self.start("elevationProfile");
            self.polys("elevation", "s", &r.elevations);
            self.end();
        }
        self.lateral(r);
        self.lanes(r, source_id, tips)?;
        self.roadside(r);
        self.surfaces(&r.infrastructure.surfaces);
        self.railroad(r);
        self.attributes(&r.user_data);
        self.end();
        Ok(())
    }
    fn geometry(&mut self, g: &PlanGeometry) {
        self.start("geometry");
        for (k, v) in [
            ("s", g.s),
            ("x", g.x),
            ("y", g.y),
            ("hdg", g.hdg),
            ("length", g.length),
        ] {
            self.attr(k, v)
        }
        self.primitive(g.kind);
        self.end();
    }
    fn primitive(&mut self, kind: PlanGeometryKind) {
        match kind {
            PlanGeometryKind::Line => self.start("line"),
            PlanGeometryKind::Arc { curvature } => {
                self.start("arc");
                self.attr("curvature", curvature)
            }
            PlanGeometryKind::Spiral {
                curv_start,
                curv_end,
            } => {
                self.start("spiral");
                self.attr("curvStart", curv_start);
                self.attr("curvEnd", curv_end)
            }
            PlanGeometryKind::ParamPoly3 {
                a_u,
                b_u,
                c_u,
                d_u,
                a_v,
                b_v,
                c_v,
                d_v,
                arc_length_range,
            } => {
                self.start("paramPoly3");
                for (k, v) in [
                    ("aU", a_u),
                    ("bU", b_u),
                    ("cU", c_u),
                    ("dU", d_u),
                    ("aV", a_v),
                    ("bV", b_v),
                    ("cV", c_v),
                    ("dV", d_v),
                ] {
                    self.attr(k, v)
                }
                self.attr(
                    "pRange",
                    if arc_length_range {
                        "arcLength"
                    } else {
                        "normalized"
                    },
                );
            }
        }
        self.end();
    }
    fn junction(&mut self, j: &JunctionSpec) {
        self.start("junction");
        self.attr("name", &j.name);
        self.attr("id", &j.id);
        if j.direct {
            self.attr("type", "direct")
        }
        if let Some(span) = &j.context.span {
            self.attr("type", "virtual");
            self.attr("mainRoad", &span.main_road);
            self.attr("sStart", span.start);
            self.attr("sEnd", span.end);
            if let Some(v) = &span.orientation {
                self.attr("orientation", v)
            }
        }
        for c in &j.connections {
            self.start("connection");
            self.attr("id", &c.id);
            self.attr("incomingRoad", &c.incoming_road);
            self.attr(
                if j.direct {
                    "linkedRoad"
                } else {
                    "connectingRoad"
                },
                &c.connecting_road,
            );
            self.attr("contactPoint", contact(c.contact_point));
            for l in &c.lane_links {
                self.start("laneLink");
                self.attr("from", l.from);
                self.attr("to", l.to);
                if let Some(m) = l.overlap_zone {
                    self.attr("overlapZone", m)
                }
                self.end();
            }
            self.end();
        }
        self.junction_context(&j.context);
        self.surfaces(&j.context.surfaces);
        self.attributes(&j.context.user_data);
        self.end();
    }
}
