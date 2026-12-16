use super::*;

impl Xml {
    pub(super) fn lanes(&mut self, r: &RoadSpec, source_id: &str) -> Result<(), CoreError> {
        self.layer(
            &r.lane_sections,
            &r.lane_offsets,
            r.length,
            source_id,
            false,
        )?;
        if let Some(layer) = &r.temporary_lanes {
            self.layer(
                &layer.lane_sections,
                &layer.lane_offsets,
                r.length,
                source_id,
                true,
            )?;
        }
        Ok(())
    }
    fn layer(
        &mut self,
        sections: &[LaneSection],
        offsets: &[CubicPoly],
        length: f64,
        source_id: &str,
        temporary: bool,
    ) -> Result<(), CoreError> {
        self.start("lanes");
        self.attr("layer", if temporary { "temporary" } else { "permanent" });
        self.polys("laneOffset", "s", offsets);
        for (index, s) in sections.iter().enumerate() {
            let end = s
                .length
                .unwrap_or_else(|| sections.get(index + 1).map_or(length, |next| next.s) - s.s);
            self.start("laneSection");
            self.attr("s", s.s);
            if let Some(len) = s.length {
                self.attr("length", len)
            }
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
                    for (station, link) in [(0., &l.predecessors), (end, &l.successors)] {
                        if !link.is_empty()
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
        if l.road_works {
            self.attr("roadWorks", "true")
        }
        if !l.predecessors.is_empty() || !l.successors.is_empty() {
            self.start("link");
            for (tag, links) in [
                ("predecessor", &l.predecessors),
                ("successor", &l.successors),
            ] {
                for (layer, ids) in [
                    ("permanent", &links.permanent),
                    ("temporary", &links.temporary),
                ] {
                    for id in ids {
                        self.start(tag);
                        self.attr("id", id);
                        self.attr("layer", layer);
                        self.end();
                    }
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
