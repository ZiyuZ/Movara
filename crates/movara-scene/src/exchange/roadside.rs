use super::*;
impl Xml {
    fn status(&mut self, temporary: bool, invalidated: bool) {
        if temporary {
            self.attr("temporary", "true")
        }
        if invalidated {
            self.attr("invalidated", "true")
        }
    }
    pub(super) fn roadside(&mut self, r: &RoadSpec) {
        if !r.objects.is_empty() {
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
                if !o.outlines.is_empty() {
                    self.start("outlines");
                    for (index, outline) in o.outlines.iter().enumerate() {
                        self.start("outline");
                        self.attr("id", index);
                        for point in outline {
                            match *point {
                                OutlinePoint::CurveLocal {
                                    u,
                                    v,
                                    z,
                                    height,
                                    hdg,
                                    length,
                                    kind,
                                } => {
                                    self.start("curveLocal");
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
                                OutlinePoint::Local { u, v, z, height } => {
                                    self.start("cornerLocal");
                                    self.attr("u", u);
                                    self.attr("v", v);
                                    self.attr("z", z);
                                    self.attr("height", height)
                                }
                                OutlinePoint::Road { s, t, dz, height } => {
                                    self.start("cornerRoad");
                                    self.attr("s", s);
                                    self.attr("t", t);
                                    self.attr("dz", dz);
                                    self.attr("height", height)
                                }
                            }
                            self.end();
                        }
                        self.end();
                    }
                    self.end();
                }
                self.end();
            }
            self.end();
        }
        if r.signals.is_empty() && r.signal_references.is_empty() {
            return;
        }
        self.start("signals");
        for s in &r.signals {
            self.start("signal");
            self.status(s.temporary, s.invalidated);
            self.attr("id", &s.id);
            self.attr("name", &s.name);
            self.attr("type", &s.signal_type);
            self.attr("subtype", &s.subtype);
            if !s.country.is_empty() {
                self.attr("country", &s.country);
            }
            let details = &s.details;
            if let Some(revision) = &details.country_revision {
                self.attr("countryRevision", revision);
            }
            if let Some(text) = &details.text {
                self.attr("text", text);
            }
            for (key, value) in [
                ("width", details.width),
                ("height", details.height),
                ("length", details.length),
                ("roll", details.roll),
                ("pitch", details.pitch),
            ] {
                if let Some(value) = value {
                    self.attr(key, value);
                }
            }
            self.attr("s", s.s);
            self.attr("t", s.t);
            self.attr("zOffset", s.z_offset);
            self.attr("hOffset", s.h_offset);
            self.attr("dynamic", if s.dynamic { "yes" } else { "no" });
            self.attr("orientation", &s.orientation);
            if let Some(value) = s.value {
                self.attr("value", value)
            }
            if let Some(unit) = &s.unit {
                self.attr("unit", unit)
            }
            self.validity(&s.validity);
            self.targets("dependency", "id", &s.dependencies);
            for link in &details.references {
                self.start("reference");
                self.attr("elementId", &link.id);
                self.attr(
                    "elementType",
                    match link.element {
                        DeviceKind::Signal => "signal",
                        DeviceKind::Object => "object",
                    },
                );
                if let Some(role) = &link.role {
                    self.attr("type", role);
                }
                self.end();
            }
            self.end();
        }
        for s in &r.signal_references {
            self.start("signalReference");
            self.attr("id", &s.id);
            self.attr("s", s.s);
            self.attr("t", s.t);
            self.attr("orientation", &s.orientation);
            self.validity(&s.validity);
            self.end();
        }
        self.end();
    }
    fn validity(&mut self, ranges: &[(i32, i32)]) {
        for &(from, to) in ranges {
            self.start("validity");
            self.attr("fromLane", from);
            self.attr("toLane", to);
            self.end();
        }
    }
}
