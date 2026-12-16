use super::*;

impl Xml {
    pub(super) fn header_context(&mut self, context: &MapContext) {
        if context.geo_reference.is_some() {
            self.start("geoReference");
            self.0.set_preserve_whitespaces(true);
            // XmlWriter has no CDATA API. Insert the payload after serialization.
            self.0.write_text("projection");
            self.end();
            self.0.set_preserve_whitespaces(false);
        }
        if let Some(v) = context.offset {
            self.start("offset");
            self.attr("x", v.x);
            self.attr("y", v.y);
            self.attr("z", v.z);
            self.attr("hdg", v.heading);
            self.end();
        }
        self.attributes(&context.user_data);
    }
    pub(super) fn finish(self, context: &MapContext) -> String {
        let mut xml = self.0.end_document();
        if let Some(geo) = &context.geo_reference {
            let escaped = geo.replace("]]>", "]]]]><![CDATA[>");
            let index = xml
                .find("<geoReference>projection")
                .expect("header written above")
                + "<geoReference>".len();
            xml.replace_range(
                index..index + "projection".len(),
                &format!("<![CDATA[{escaped}]]>"),
            );
        }
        xml
    }
    pub(super) fn targets(&mut self, tag: &str, key: &str, targets: &[SignalTarget]) {
        for t in targets {
            self.start(tag);
            self.attr(key, &t.signal_id);
            if let Some(kind) = &t.kind {
                self.attr("type", kind)
            }
            self.end();
        }
    }
    pub(super) fn controllers(&mut self, context: &MapContext) {
        for controller in &context.controllers {
            self.start("controller");
            self.attr("id", &controller.id);
            if let Some(name) = &controller.name {
                self.attr("name", name)
            }
            if let Some(seq) = controller.sequence {
                self.attr("sequence", seq)
            }
            self.targets("control", "signalId", &controller.controls);
            self.end();
        }
    }
    pub(super) fn junction_context(&mut self, ctx: &JunctionContext) {
        for p in &ctx.paths {
            self.start("crossPath");
            self.attr("id", &p.id);
            self.attr("crossingRoad", &p.crossing_road);
            self.attr("roadAtStart", &p.start.road);
            self.attr("roadAtEnd", &p.end.road);
            for (tag, end) in [("startLaneLink", &p.start), ("endLaneLink", &p.end)] {
                for l in &end.links {
                    self.start(tag);
                    self.attr("s", l.station);
                    self.attr("from", l.from);
                    self.attr("to", l.to);
                    self.end();
                }
            }
            self.end();
        }
        for [high, low] in &ctx.priorities {
            self.start("priority");
            self.attr("high", high);
            self.attr("low", low);
            self.end();
        }
        for c in &ctx.controllers {
            self.start("controller");
            self.attr("id", &c.id);
            if let Some(v) = &c.kind {
                self.attr("type", v)
            }
            if let Some(v) = c.sequence {
                self.attr("sequence", v)
            }
            self.end();
        }
    }
}
impl Xml {
    pub(super) fn attributes(&mut self, values: &[UserAttribute]) {
        for v in values {
            self.start("userData");
            self.attr("code", &v.code);
            if let Some(value) = &v.value {
                self.attr("value", value);
            }
            for record in &v.records {
                self.start(record.tag());
                for (k, v) in record.attributes() {
                    self.attr(k, v);
                }
                for child in record.children() {
                    self.start(child.tag());
                    for (k, v) in child.attributes() {
                        self.attr(k, v);
                    }
                    self.end();
                }
                self.end();
            }
            self.end();
        }
    }
    pub(super) fn junction_groups(&mut self, context: &MapContext) {
        for group in &context.junction_groups {
            self.start("junctionGroup");
            self.attr("id", &group.id);
            self.attr("type", &group.kind);
            if let Some(name) = &group.name {
                self.attr("name", name);
            }
            for id in &group.members {
                self.start("junctionReference");
                self.attr("junction", id);
                self.end();
            }
            self.end();
        }
    }
    pub(super) fn signal_position(&mut self, p: &SignalPosition) {
        let (pitch, roll) = match p {
            SignalPosition::Inertial {
                x,
                y,
                z,
                hdg,
                pitch,
                roll,
            } => {
                self.start("positionInertial");
                self.attr("x", x);
                self.attr("y", y);
                self.attr("z", z);
                self.attr("hdg", hdg);
                (pitch, roll)
            }
            SignalPosition::Road {
                road,
                s,
                t,
                z_offset,
                h_offset,
                pitch,
                roll,
            } => {
                self.start("positionRoad");
                self.attr("roadId", road);
                self.attr("s", s);
                self.attr("t", t);
                self.attr("zOffset", z_offset);
                self.attr("hOffset", h_offset);
                (pitch, roll)
            }
        };
        if let Some(p) = pitch {
            self.attr("pitch", p);
        }
        if let Some(r) = roll {
            self.attr("roll", r);
        }
        self.end();
    }
}
