use super::*;

impl Xml {
    pub(super) fn lanes(
        &mut self,
        r: &RoadSpec,
        source_id: &str,
        tips: &projection::TransitionTips,
    ) -> Result<(), CoreError> {
        self.layer(&r.lane_sections, &r.lane_offsets, r, tips, source_id, false)?;
        if let Some(layer) = &r.temporary_lanes {
            self.layer(
                &layer.lane_sections,
                &layer.lane_offsets,
                r,
                tips,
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
        road: &RoadSpec,
        tips: &projection::TransitionTips,
        source_id: &str,
        temporary: bool,
    ) -> Result<(), CoreError> {
        self.start("lanes");
        self.attr("layer", if temporary { "temporary" } else { "permanent" });
        self.polys("laneOffset", "s", offsets);
        for (index, s) in sections.iter().enumerate() {
            let end = s.length.unwrap_or_else(|| {
                sections.get(index + 1).map_or(road.length, |next| next.s) - s.s
            });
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
                    if l.id != 0 && l.id.unsigned_abs() as usize > lanes.len() {
                        return Err(invalid(format!(
                            "Road {source_id} section {index} at s={}: nonconsecutive lane ID {} ({})",
                            s.s, l.id, l.lane_type
                        )));
                    }
                    if l.id != 0 && l.widths.is_empty() {
                        return Err(invalid(format!(
                            "Road {source_id} section {index} at s={}: missing widths for lane {} ({})",
                            s.s, l.id, l.lane_type
                        )));
                    }
                    for (station, link) in [(0., &l.predecessors), (end, &l.successors)] {
                        if !link.is_empty()
                            && !l.taper.is_some_and(|t| (t.tip - station).abs() < 1e-7)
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
                    let prev =
                        index == 0 && tips.touches(road.predecessor.as_ref(), &l.predecessors);
                    let next = index + 1 == sections.len()
                        && tips.touches(road.successor.as_ref(), &l.successors);
                    self.lane(l, prev, next);
                    if side == "center" {
                        self.attributes(&l.user_data);
                    }
                }
                self.end();
            }
            self.attributes(&s.user_data);
            self.end();
        }
        self.end();
        Ok(())
    }
    fn lane(&mut self, l: &LaneSpec, prev: bool, next: bool) {
        self.start("lane");
        self.attr("id", l.id);
        let reserved = l.lane_type == "taper";
        self.attr("type", if reserved { "restricted" } else { &l.lane_type });
        self.attr("level", if l.level { "true" } else { "false" });
        if let Some(direction) = l.direction {
            use movara_core::LaneDirection;
            self.attr(
                "direction",
                match direction {
                    LaneDirection::Standard => "standard",
                    LaneDirection::Reversed => "reversed",
                    LaneDirection::Both => "both",
                },
            );
        }
        if l.road_works {
            self.attr("roadWorks", "true")
        }
        let empty = LaneLinks::default();
        let prev = prev || l.taper.is_some_and(|t| t.tip == 0.);
        let next = next || l.taper.is_some_and(|t| t.tip != 0.);
        let before = if prev { &empty } else { &l.predecessors };
        let after = if next { &empty } else { &l.successors };
        if !before.is_empty() || !after.is_empty() {
            self.start("link");
            self.links(before, after);
            self.end();
        }
        self.polys("width", "sOffset", &l.widths);
        for m in &l.road_marks {
            self.mark(m)
        }
        for m in &l.properties.materials {
            self.start("material");
            self.attr("sOffset", m.s_offset);
            if let Some(name) = &m.surface {
                self.attr("surface", name);
            }
            self.attr("friction", m.friction);
            if let Some(r) = m.roughness {
                self.attr("roughness", r);
            }
            self.end();
        }
        for speed in &l.speeds {
            self.start("speed");
            self.attr("sOffset", speed.s_offset);
            self.attr("max", speed.mps);
            self.attr("unit", "m/s");
            self.end();
        }
        for a in &l.properties.access {
            self.start("access");
            self.attr("sOffset", a.s_offset);
            self.attr("rule", if a.allow { "allow" } else { "deny" });
            for participant in &a.participants {
                self.start("restriction");
                self.attr("type", participant);
                self.end();
            }
            self.end();
        }
        for h in &l.properties.heights {
            self.start("height");
            self.attr("sOffset", h.s_offset);
            self.attr("inner", h.inner);
            self.attr("outer", h.outer);
            self.end();
        }
        for rule in &l.properties.rules {
            self.start("rule");
            self.attr("sOffset", rule.s_offset);
            self.attr("value", &rule.value);
            self.end();
        }
        if l.id != 0 {
            self.attributes(&l.user_data);
            if reserved || prev || next {
                self.start("userData");
                self.attr("code", "movara.transition");
                if reserved {
                    self.start("reserved");
                    self.end();
                }
                if let Some(t) = l.taper {
                    self.start("taper");
                    self.attr("wide", t.wide);
                    self.attr("tip", t.tip);
                    self.attr(
                        "mode",
                        match t.mode {
                            TaperMode::Shared => "shared",
                            TaperMode::Inner => "inner",
                            TaperMode::Outer => "outer",
                        },
                    );
                    self.end();
                }
                self.links(
                    if prev { &l.predecessors } else { &empty },
                    if next { &l.successors } else { &empty },
                );
                self.end();
            }
        }
        self.end();
    }
    fn links(&mut self, predecessors: &LaneLinks, successors: &LaneLinks) {
        for (tag, links) in [("predecessor", predecessors), ("successor", successors)] {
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
