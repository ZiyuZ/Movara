use super::*;

fn coefficients(node: Node<'_, '_>, tag: &'static str) -> Result<Vec<CubicPoly>, CoreError> {
    let Some(group) = optional_child(node, tag)? else {
        return Ok(vec![]);
    };
    let profiles = children(group, "coefficients")
        .map(|p| {
            Ok(CubicPoly {
                s0: optional_number(p, "s")?,
                a: optional_number(p, "a")?,
                b: optional_number(p, "b")?,
                c: optional_number(p, "c")?,
                d: optional_number(p, "d")?,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    if profiles.is_empty() {
        return Err(xml_error(group, "missing surface coefficients"));
    }
    Ok(profiles)
}

pub(super) fn parse(road: Node<'_, '_>) -> Result<LateralSurface, CoreError> {
    let Some(profile) = optional_child(road, "lateralProfile")? else {
        return Ok(LateralSurface::Flat);
    };
    if let Some(surface) = optional_child(profile, "crossSectionSurface")? {
        if children(profile, "shape").next().is_some()
            || children(profile, "superelevation").next().is_some()
        {
            return Err(xml_error(
                surface,
                "crossSectionSurface excludes shape and superelevation",
            ));
        }
        let group = required_child(surface, "surfaceStrips")?;
        let strips = children(group, "strip")
            .map(|n| {
                Ok(SurfaceStrip {
                    id: scalar(n, "id")?,
                    relative: match n.attribute("mode") {
                        None => None,
                        Some("relative") => Some(true),
                        Some("independent") => Some(false),
                        _ => return Err(xml_error(n, "invalid surface strip mode")),
                    },
                    width: coefficients(n, "width")?,
                    terms: [
                        coefficients(n, "constant")?,
                        coefficients(n, "linear")?,
                        coefficients(n, "quadratic")?,
                        coefficients(n, "cubic")?,
                    ],
                })
            })
            .collect::<Result<_, CoreError>>()?;
        return Ok(LateralSurface::Strips {
            offset: coefficients(surface, "tOffset")?,
            strips,
        });
    }
    let mut sections: Vec<ShapeSection> = vec![];
    for p in children(profile, "shape") {
        let s = number(p, "s")?;
        let curve = CubicPoly {
            s0: number(p, "t")?,
            a: number(p, "a")?,
            b: number(p, "b")?,
            c: number(p, "c")?,
            d: number(p, "d")?,
        };
        if let Some(section) = sections.last_mut().filter(|v| v.s == s) {
            section.curves.push(curve)
        } else {
            sections.push(ShapeSection {
                s,
                curves: vec![curve],
            })
        }
    }
    // A single zero polynomial at the origin is equivalent to the default
    // flat surface, including on roads that widen beyond its nominal t.
    if let [section] = sections.as_slice()
        && section.s == 0.
        && let [p] = section.curves.as_slice()
        && [p.a, p.b, p.c, p.d] == [0.; 4]
    {
        return Ok(LateralSurface::Flat);
    }
    Ok(if sections.is_empty() {
        LateralSurface::Flat
    } else {
        LateralSurface::Shapes(sections)
    })
}

// Some exporters negate the change in strip width. Only repair a negative
// transition when its reflected polynomial matches both the next knot and
// the independently authored widening of the adjacent median.
pub(super) fn reconcile(road: &mut RoadSpec, warnings: &mut Vec<String>) {
    let LateralSurface::Strips { strips, .. } = &mut road.lateral_surface else {
        return;
    };
    for strip in strips.iter_mut().filter(|p| p.id.unsigned_abs() == 1) {
        for i in 1..strip.width.len() {
            let next = strip.width[i];
            let p = &mut strip.width[i - 1];
            let target = CubicPoly {
                c: -p.c,
                d: -p.d,
                ..*p
            };
            if p.eval(next.s0) >= 0.
                || p.b != 0.
                || (target.eval(next.s0) - next.a).abs() > 1e-8
                || (target.deriv(next.s0) - next.b).abs() > 1e-8
            {
                continue;
            }
            let Some(section) = road.lane_sections.iter().rev().find(|v| v.s <= p.s0) else {
                continue;
            };
            let side = if strip.id > 0 {
                &section.left
            } else {
                &section.right
            };
            if !side.first().is_some_and(|lane| {
                lane.lane_type == "median"
                    && lane.widths.iter().any(|v| {
                        section.s + v.s0 == p.s0
                            && v.b == p.b
                            && (v.c - target.c).abs() < 1e-10
                            && (v.d - target.d).abs() < 1e-10
                    })
            }) {
                continue;
            }
            *p = target;
            warnings.push(format!("Road {} surface strip {} s={}: corrected negative width transition using the median profile and the next strip width and tangent",road.id,strip.id,p.s0));
        }
    }
}
