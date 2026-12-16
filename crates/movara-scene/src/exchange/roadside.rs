use super::*;
impl Xml {
    pub(super) fn status(&mut self, temporary: bool, invalidated: bool) {
        if temporary {
            self.attr("temporary", "true")
        }
        if invalidated {
            self.attr("invalidated", "true")
        }
    }
    pub(super) fn roadside(&mut self, r: &RoadSpec) {
        self.objects(r);
        if r.signals.is_empty() && r.signal_references.is_empty() {
            return;
        }
        self.start("signals");
        for s in &r.signals {
            self.start("signal");
            self.face(s, None);
            self.boards(&s.details);
            self.attributes(&s.details.user_data);
            self.end();
        }
        for s in &r.signal_references {
            self.start("signalReference");
            self.attr("id", &s.id);
            self.attr("s", s.s);
            self.attr("t", s.t);
            self.attr("orientation", &s.orientation);
            self.validity(&s.validity);
            self.attributes(&s.user_data);
            self.end();
        }
        self.end();
    }
    pub(super) fn validity(&mut self, ranges: &[(i32, i32)]) {
        for &(from, to) in ranges {
            self.start("validity");
            self.attr("fromLane", from);
            self.attr("toLane", to);
            self.end();
        }
    }

    fn device_references(&mut self, refs: &[DeviceReference]) {
        for link in refs {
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
    }
    fn face(&mut self, s: &SignalSpec, face: Option<&BoardSign>) {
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
        if let Some(f) = face {
            self.maybe("v", f.v);
            self.maybe("z", f.z);
        } else {
            self.attr("s", s.s);
            self.attr("t", s.t);
            self.attr("zOffset", s.z_offset);
        }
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
        self.device_references(&details.references);
        if let Some(anchor) = &details.physical {
            self.signal_position(anchor);
        }
        self.sign_rules(&details.rules);
    }
    fn board_links(&mut self, links: &BoardLinks) {
        self.validity(&links.validity);
        self.targets("dependency", "id", &links.dependencies);
        self.device_references(&links.references);
    }
    fn boards(&mut self, d: &SignalDetails) {
        for b in &d.boards {
            self.start("staticBoard");
            self.board_links(&b.links);
            for f in &b.signs {
                self.start("sign");
                self.face(&f.signal, Some(f));
                self.attributes(&f.signal.details.user_data);
                self.end();
            }
            self.attributes(&b.links.user_data);
            self.end();
        }
        for b in &d.message_boards {
            self.start("vmsBoard");
            self.maybe("displayType", b.display_type.as_ref());
            self.maybe("displayHeight", b.height);
            self.maybe("displayWidth", b.width);
            self.maybe("v", b.v);
            self.maybe("z", b.z);
            self.board_links(&b.links);
            for a in &b.areas {
                self.start("displayArea");
                self.maybe("index", a.index);
                self.maybe("width", a.width.as_ref());
                self.maybe("height", a.height.as_ref());
                self.maybe("v", a.v);
                self.maybe("z", a.z);
                self.end();
            }
            self.attributes(&b.links.user_data);
            self.end();
        }
    }
}
