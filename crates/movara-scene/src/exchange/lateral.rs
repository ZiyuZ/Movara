use super::*;
impl Xml {
    fn surface_profile(&mut self, tag: &str, profile: &[CubicPoly]) {
        if !profile.is_empty() {
            self.start(tag);
            self.polys("coefficients", "s", profile);
            self.end();
        }
    }

    pub(super) fn lateral(&mut self, r: &RoadSpec) {
        if r.bank_angles.is_empty() && r.lateral_surface.is_flat() {
            return;
        }
        self.start("lateralProfile");
        self.polys("superelevation", "s", &r.bank_angles);
        match &r.lateral_surface {
            LateralSurface::Flat => {}
            LateralSurface::Shapes(sections) => {
                for section in sections {
                    for p in &section.curves {
                        self.start("shape");
                        self.attr("s", section.s);
                        self.attr("t", p.s0);
                        for (name, value) in [("a", p.a), ("b", p.b), ("c", p.c), ("d", p.d)] {
                            self.attr(name, value)
                        }
                        self.end();
                    }
                }
            }
            LateralSurface::Strips { offset, strips } => {
                self.start("crossSectionSurface");
                self.surface_profile("tOffset", offset);
                self.start("surfaceStrips");
                for strip in strips {
                    self.start("strip");
                    self.attr("id", strip.id);
                    if let Some(relative) = strip.relative {
                        self.attr("mode", if relative { "relative" } else { "independent" });
                    }
                    self.surface_profile("width", &strip.width);
                    for (name, profile) in ["constant", "linear", "quadratic", "cubic"]
                        .into_iter()
                        .zip(&strip.terms)
                    {
                        self.surface_profile(name, profile);
                    }
                    self.end();
                }
                self.end();
                self.end();
            }
        }
        self.end();
    }
}
