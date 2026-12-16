use super::*;
impl Xml {
    pub(super) fn railroad(&mut self, road: &RoadSpec) {
        let Some(r) = &road.railroad else {
            return;
        };
        self.start("railroad");
        for sw in &r.switches {
            self.start("switch");
            self.attr("id", &sw.id);
            self.attr("name", &sw.name);
            self.attr(
                "position",
                match sw.position {
                    SwitchPosition::Dynamic => "dynamic",
                    SwitchPosition::Straight => "straight",
                    SwitchPosition::Turn => "turn",
                },
            );
            for (tag, p) in [("mainTrack", &sw.main), ("sideTrack", &sw.side)] {
                self.start(tag);
                self.attr("id", &p.road);
                self.attr("s", p.s);
                self.attr("dir", if p.forward { "+" } else { "-" });
                self.end();
            }
            if let Some(p) = &sw.partner {
                self.start("partner");
                self.attr("id", &p.id);
                if let Some(name) = &p.name {
                    self.attr("name", name);
                }
                self.end();
            }
            self.end();
        }
        self.end();
    }
    pub(super) fn stations(&mut self, context: &MapContext) {
        for st in &context.stations {
            self.start("station");
            self.attr("id", &st.id);
            self.attr("name", &st.name);
            if let Some(size) = st.size {
                self.attr(
                    "type",
                    match size {
                        StationSize::Small => "small",
                        StationSize::Medium => "medium",
                        StationSize::Large => "large",
                    },
                );
            }
            for p in &st.platforms {
                self.start("platform");
                self.attr("id", &p.id);
                if let Some(name) = &p.name {
                    self.attr("name", name);
                }
                for seg in &p.segments {
                    self.start("segment");
                    self.attr("roadId", &seg.road);
                    self.attr("sStart", seg.start);
                    self.attr("sEnd", seg.end);
                    self.attr("side", if seg.left { "left" } else { "right" });
                    self.end();
                }
                self.end();
            }
            self.end();
        }
    }
}
