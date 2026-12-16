use super::*;

impl Xml {
    pub(super) fn lanes(&mut self, r: &RoadSpec, source_id: &str) -> Result<(), CoreError> {
        self.start("lanes");
        self.polys("laneOffset", "s", &r.lane_offsets);
        for (index, s) in r.lane_sections.iter().enumerate() {
            let end = r
                .lane_sections
                .get(index + 1)
                .map_or(r.length, |next| next.s)
                - s.s;
            self.start("laneSection");
            self.attr("s", s.s);
            for (side, lanes) in [
                ("left", s.left.as_slice()),
                ("center", s.center.as_slice()),
                ("right", &s.right),
            ] {
                if lanes.is_empty() && side != "center" {
                    continue;
                }
                self.start(side);
                if lanes.is_empty() {
                    self.start("lane");
                    self.attr("id", 0);
                    self.attr("type", "none");
                    self.end();
                }
                for i in 0..lanes.len() {
                    let l = if side == "left" {
                        &lanes[lanes.len() - 1 - i]
                    } else {
                        &lanes[i]
                    };
                    if !l.tapers.is_empty() || l.lane_type == "taper" {
                        return Err(invalid(format!(
                            "Road {} lane {} uses a Movara taper path that cannot be encoded as a zero-width lane link",
                            source_id, l.id
                        )));
                    }
                    if l.id != 0
                        && (l.id.unsigned_abs() as usize > lanes.len() || l.widths.is_empty())
                    {
                        return Err(invalid(format!(
                            "Expected consecutive lanes with widths on road {}",
                            source_id
                        )));
                    }
                    for (station, link) in [(0., l.predecessor_id), (end, l.successor_id)] {
                        if link.is_some()
                            && l.widths
                                .iter()
                                .rev()
                                .find(|p| p.s0 <= station)
                                .is_some_and(|p| p.eval(station) <= 1e-8)
                        {
                            return Err(invalid(format!(
                                "Road {} lane {} has a link at a zero-width end",
                                source_id, l.id
                            )));
                        }
                    }
                    self.lane(l);
                }
                self.end();
            }
            self.end();
        }
        self.end();
        Ok(())
    }
    fn lane(&mut self, l: &LaneSpec) {
        self.start("lane");
        self.attr("id", l.id);
        self.attr("type", &l.lane_type);
        if l.predecessor_id.is_some() || l.successor_id.is_some() {
            self.start("link");
            for (tag, id) in [
                ("predecessor", l.predecessor_id),
                ("successor", l.successor_id),
            ] {
                if let Some(id) = id {
                    self.start(tag);
                    self.attr("id", id);
                    self.end();
                }
            }
            self.end();
        }
        self.polys("width", "sOffset", &l.widths);
        for m in &l.road_marks {
            self.mark(m)
        }
        for speed in &l.speeds {
            self.start("speed");
            self.attr("sOffset", speed.s_offset);
            self.attr("max", speed.mps);
            self.attr("unit", "m/s");
            self.end();
        }
        self.end();
    }
    fn mark(&mut self, m: &RoadMarkSpec) {
        self.start("roadMark");
        self.attr("sOffset", m.s_offset);
        self.attr("type", &m.kind);
        self.attr("weight", &m.weight);
        self.attr("color", &m.color);
        self.attr("material", &m.material);
        self.attr("width", m.width);
        if m.height != 0. {
            self.attr("height", m.height);
        }
        self.attr("laneChange", &m.lane_change);
        self.polys("sway", "ds", &m.sway);
        for explicit in [false, true] {
            let mut lines = m.lines.iter().filter(|l| l.explicit == explicit).peekable();
            if lines.peek().is_none() {
                continue;
            }
            if explicit {
                self.start("explicit");
            } else {
                self.start("type");
                self.attr("name", m.type_name.as_deref().unwrap_or(&m.kind));
                self.attr("width", m.type_width.unwrap_or(m.width));
            }
            for l in lines {
                self.start("line");
                self.attr("length", l.length);
                self.attr("tOffset", l.t_offset);
                self.attr("sOffset", l.s_offset);
                if !explicit {
                    self.attr("space", l.space);
                    self.attr("color", &l.color)
                }
                self.attr("width", l.width);
                self.attr("rule", &l.rule);
                self.end();
            }
            self.end();
        }
        self.end();
    }
}
