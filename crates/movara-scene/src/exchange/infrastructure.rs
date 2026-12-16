use super::*;
impl Xml {
    pub(super) fn structures(&mut self, data: &Infrastructure) {
        for r in &data.references {
            self.start("objectReference");
            self.attr("id", &r.id);
            self.attr("s", r.s);
            self.attr("t", r.t);
            self.maybe("zOffset", r.z_offset);
            self.maybe("validLength", r.valid_length);
            self.attr("orientation", &r.orientation);
            self.validity(&r.validity);
            self.end();
        }
        for r in &data.structures {
            match &r.kind {
                StructureKind::Tunnel {
                    class,
                    lighting,
                    daylight,
                } => {
                    self.start("tunnel");
                    self.attr("type", class);
                    self.maybe("lighting", *lighting);
                    self.maybe("daylight", *daylight);
                }
                StructureKind::Bridge { material } => {
                    self.start("bridge");
                    self.attr("type", material);
                }
            }
            self.attr("id", &r.id);
            self.maybe("name", r.name.as_ref());
            self.attr("s", r.s);
            self.attr("length", r.length);
            self.validity(&r.validity);
            self.end();
        }
    }
    pub(super) fn surfaces(&mut self, values: &[SurfaceFile]) {
        if values.is_empty() {
            return;
        }
        self.start("surface");
        for s in values {
            self.start("CRG");
            self.attr("file", &s.file);
            self.attr("sStart", s.start);
            self.attr("sEnd", s.end);
            self.attr("orientation", &s.orientation);
            self.attr("mode", &s.mode);
            self.maybe("purpose", s.purpose.as_ref());
            self.maybe("sOffset", s.s_offset);
            self.maybe("tOffset", s.t_offset);
            self.maybe("xOffset", s.x_offset);
            self.maybe("yOffset", s.y_offset);
            self.maybe("zOffset", s.z_offset);
            self.maybe("zScale", s.z_scale);
            self.maybe("hOffset", s.h_offset);
            self.end();
        }
        self.end();
    }
}
