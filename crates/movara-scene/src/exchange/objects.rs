use super::*;

impl Xml {
    pub(super) fn maybe(&mut self, key: &str, v: Option<impl std::fmt::Display>) {
        if let Some(v) = v {
            self.attr(key, v);
        }
    }
    fn object_repeat(&mut self, r: &ObjectRepeat) {
        self.start("repeat");
        self.attr("s", r.s);
        self.attr("length", r.length);
        self.attr("distance", r.distance);
        for (key, pair) in [("t", r.t), ("height", r.height), ("zOffset", r.z_offset)] {
            self.attr(&format!("{key}Start"), pair[0]);
            self.attr(&format!("{key}End"), pair[1]);
        }
        for (key, pair) in [
            ("width", r.width),
            ("length", r.object_length),
            ("radius", r.radius),
        ] {
            self.maybe(&format!("{key}Start"), pair[0]);
            self.maybe(&format!("{key}End"), pair[1]);
        }
        self.maybe("detachFromReferenceLine", r.detached);
        for (key, v) in ["bT", "cT", "dT"].into_iter().zip(r.lateral_coefficients) {
            self.maybe(key, v);
        }
        self.end();
    }
    fn corners(&mut self, refs: &[u64]) {
        for id in refs {
            self.start("cornerReference");
            self.attr("id", id);
            self.end();
        }
    }
    fn object_markings(&mut self, values: &[ObjectMarking]) {
        if values.is_empty() {
            return;
        }
        self.start("markings");
        for m in values {
            self.start("marking");
            self.maybe("side", m.side.as_ref());
            self.maybe("weight", m.weight.as_ref());
            self.maybe("width", m.width);
            self.attr("color", &m.color);
            self.maybe("zOffset", m.z_offset);
            self.attr("spaceLength", m.space_length);
            self.attr("lineLength", m.line_length);
            self.attr("startOffset", m.start_offset);
            self.attr("stopOffset", m.stop_offset);
            self.corners(&m.corners);
            self.end();
        }
        self.end();
    }
    fn skeleton(&mut self, lines: &[ObjectPolyline]) {
        if lines.is_empty() {
            return;
        }
        self.start("skeleton");
        for line in lines {
            self.start("polyline");
            self.maybe("id", line.id);
            for p in &line.vertices {
                match p.position {
                    VertexPosition::Road { s, t, dz } => {
                        self.start("vertexRoad");
                        self.maybe("s", s);
                        self.maybe("t", t);
                        self.maybe("dz", dz);
                    }
                    VertexPosition::Local { u, v, z } => {
                        self.start("vertexLocal");
                        self.maybe("u", u);
                        self.maybe("v", v);
                        self.maybe("z", z);
                    }
                }
                self.maybe("id", p.id);
                self.maybe("intersectionPoint", p.intersection);
                self.maybe("radius", p.radius);
                self.end();
            }
            self.end();
        }
        self.end();
    }
    fn details(&mut self, d: &ObjectDetails) {
        for m in &d.materials {
            self.start("material");
            self.maybe("surface", m.surface.as_ref());
            self.maybe("friction", m.friction);
            self.maybe("roughness", m.roughness);
            self.maybe("roadMarkColor", m.road_mark_color.as_ref());
            self.end();
        }
        self.validity(&d.validity);
        if let Some(p) = &d.parking {
            self.start("parkingSpace");
            self.attr("access", &p.access);
            self.maybe("restrictions", p.restrictions.as_ref());
            self.end();
        }
        self.object_markings(&d.markings);
        if !d.borders.is_empty() {
            self.start("borders");
            for b in &d.borders {
                self.start("border");
                self.attr("type", &b.kind);
                self.attr("outlineId", b.outline_id);
                self.attr("width", b.width);
                self.maybe("useCompleteOutline", b.complete);
                self.corners(&b.corners);
                self.end();
            }
            self.end();
        }
        if let Some(s) = &d.surface {
            self.start("surface");
            self.start("CRG");
            self.maybe("file", s.file.as_ref());
            self.maybe("hideRoadSurfaceCRG", s.hide_road_surface);
            self.maybe("zScale", s.z_scale);
            self.end();
            self.end();
        }
        self.skeleton(&d.skeleton);
        self.attributes(&d.user_data);
    }
    pub(super) fn objects(&mut self, r: &RoadSpec) {
        if !r.objects.is_empty()
            || !r.infrastructure.references.is_empty()
            || !r.infrastructure.structures.is_empty()
        {
            self.start("objects");
            for o in &r.objects {
                self.start("object");
                self.attr("id", &o.id);
                self.status(o.temporary, o.invalidated);
                if let Some(radius) = o.radius {
                    self.attr("radius", radius)
                }
                self.attr("name", &o.name);
                self.attr(
                    "type",
                    if o.object_type == "-1" {
                        "none"
                    } else {
                        &o.object_type
                    },
                );
                for (k, v) in [
                    ("s", o.s),
                    ("t", o.t),
                    ("zOffset", o.z_offset),
                    ("hdg", o.hdg),
                    ("length", o.length),
                    ("width", o.width),
                    ("height", o.height),
                ] {
                    if !matches!(k, "width" | "length") || o.length != 0. || o.width != 0. {
                        self.attr(k, v)
                    }
                }
                let d = &o.details;
                self.maybe("subtype", d.subtype.as_ref());
                self.maybe("orientation", d.orientation.as_ref());
                self.maybe("pitch", d.pitch);
                self.maybe("roll", d.roll);
                self.maybe("validLength", d.valid_length);
                self.maybe("perpToRoad", d.perpendicular);
                self.maybe("dynamic", d.dynamic.map(|v| if v { "yes" } else { "no" }));
                for r in &d.repeats {
                    self.object_repeat(r);
                }
                if !o.outlines.is_empty() {
                    self.start("outlines");
                    for outline in &o.outlines {
                        self.start("outline");
                        self.maybe("id", outline.id);
                        self.maybe("fillType", outline.fill_type.as_ref());
                        self.maybe("outer", outline.outer);
                        self.maybe("closed", outline.closed);
                        self.maybe("laneType", outline.lane_type.as_ref());
                        for point in &outline.points {
                            match *point {
                                OutlinePoint::CurveLocal {
                                    id,
                                    u,
                                    v,
                                    z,
                                    height,
                                    hdg,
                                    length,
                                    kind,
                                } => {
                                    self.start("curveLocal");
                                    self.maybe("id", id);
                                    for (key, value) in [
                                        ("u", u),
                                        ("v", v),
                                        ("z", z),
                                        ("height", height),
                                        ("hdg", hdg),
                                        ("length", length),
                                    ] {
                                        self.attr(key, value)
                                    }
                                    self.primitive(kind);
                                }
                                OutlinePoint::Local {
                                    id,
                                    u,
                                    v,
                                    z,
                                    height,
                                } => {
                                    self.start("cornerLocal");
                                    self.maybe("id", id);
                                    self.attr("u", u);
                                    self.attr("v", v);
                                    self.attr("z", z);
                                    self.attr("height", height)
                                }
                                OutlinePoint::Road {
                                    id,
                                    s,
                                    t,
                                    dz,
                                    height,
                                } => {
                                    self.start("cornerRoad");
                                    self.maybe("id", id);
                                    self.attr("s", s);
                                    self.attr("t", t);
                                    self.attr("dz", dz);
                                    self.attr("height", height)
                                }
                            }
                            self.end();
                        }
                        self.object_markings(&outline.markings);
                        self.end();
                    }
                    self.end();
                }
                self.details(d);
                if let Some(owner) = &o.crossing_owner {
                    self.start("userData");
                    self.attr("code", "movara.crossing");
                    match owner {
                        CrossingOwner::Midblock => self.start("midblock"),
                        CrossingOwner::Refuge => self.start("refuge"),
                        CrossingOwner::Approach(key) => {
                            self.start("approach");
                            self.attr("junction", &key.junction);
                            self.attr("sourceRoad", &key.road);
                            self.attr("visit", key.visit);
                            self.attr("side", key.side);
                        }
                    }
                    self.end();
                    self.end();
                }
                if let Some(kind) = o.pavement.filter(|_| o.object_type == "roadMark") {
                    self.start("userData");
                    self.attr("code", "movara.pavement");
                    self.attr(
                        "value",
                        serde_json::to_value(kind).unwrap().as_str().unwrap(),
                    );
                    self.end();
                }
                self.end();
            }
            self.structures(&r.infrastructure);
            self.end();
        }
    }
}
