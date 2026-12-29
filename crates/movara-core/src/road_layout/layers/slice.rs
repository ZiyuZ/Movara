//! A layer may change on just one side of a road. Split the other side at
//! the same station without restarting its width, speed or paint profiles.
use super::*;

fn polynomials(source: &[CubicPoly], start: f64, end: f64) -> Vec<CubicPoly> {
    let mut result = Vec::new();
    if active_poly(source, start).is_some() {
        let [a, b, c, d] = curve::coefficients(source, start);
        result.push(CubicPoly { s0: 0., a, b, c, d });
    }
    result.extend(
        source
            .iter()
            .filter(|p| p.s0 > start && p.s0 < end)
            .map(|p| CubicPoly {
                s0: p.s0 - start,
                ..*p
            }),
    );
    result
}

fn strokes(lines: &[RoadMarkLine], start: f64, end: f64) -> Vec<RoadMarkLine> {
    let mut result = Vec::new();
    for source in lines {
        let mut line = source.clone();
        let cycle = line.length + line.space;
        if !line.explicit && line.space == 0. {
            // A continuous stripe has no gap. It can resume at the cut.
            line.s_offset = line.s_offset.max(start);
        } else if !line.explicit && cycle > 0. && line.s_offset < start {
            line.s_offset += ((start - line.s_offset) / cycle).floor() * cycle;
            // Retain the tail of a dash interrupted by the cut, then restart
            // the repeating pattern at the next complete dash.
            if line.s_offset < start {
                let tail = (line.s_offset + line.length).min(end) - start;
                if tail > 0. {
                    result.push(RoadMarkLine {
                        explicit: true,
                        s_offset: 0.,
                        length: tail,
                        space: 0.,
                        ..line.clone()
                    });
                }
                line.s_offset += cycle;
            }
        }
        if line.explicit {
            let last = (line.s_offset + line.length).min(end);
            line.s_offset = line.s_offset.max(start);
            if last <= line.s_offset {
                continue;
            }
            line.length = last - line.s_offset;
        }
        if line.s_offset < end {
            line.s_offset = (line.s_offset - start).max(0.);
            result.push(line);
        }
    }
    // OpenDRIVE serializes repeating strokes before explicit fragments.
    result.sort_by_key(|line| line.explicit);
    result
}

impl RoadMarkSpec {
    /// Preserve the paint in [start, end), expressed in the original
    /// lane section's stations. A cut may lie inside a dash, inside a
    /// gap, or before the first stroke of a compound marking.
    pub fn clipped(&self, start: f64, end: f64) -> Self {
        let (lo, hi) = (start - self.s_offset, end - self.s_offset);
        let mut mark = Self {
            s_offset: start,
            sway: polynomials(&self.sway, lo, hi),
            lines: strokes(&self.lines, lo, hi),
            ..self.clone()
        };
        if !self.lines.is_empty() && !mark.lines.iter().any(|l| !l.explicit) {
            // A type without repeating lines cannot round-trip. A piece
            // entirely between strokes must not gain fallback paint.
            mark.type_name = None;
            mark.type_width = None;
            if mark.lines.is_empty() {
                mark.kind = "none".into();
            }
        }
        mark
    }

    /// Slice the ordered roadMark records and rebase them to a new lane section.
    pub fn clip_profile(marks: &[Self], start: f64, end: f64) -> Vec<Self> {
        let mut result = Vec::new();
        for (index, mark) in marks.iter().enumerate() {
            let from = start.max(mark.s_offset);
            let to = marks.get(index + 1).map_or(end, |m| end.min(m.s_offset));
            if to > from {
                let mut local = mark.clipped(from, to);
                local.s_offset -= start;
                result.push(local);
            }
        }
        result
    }
}

pub(super) fn lane(
    lane: &LaneSpec,
    section: &LaneSection,
    source_end: f64,
    start: f64,
    end: f64,
) -> Result<LaneSpec, CoreError> {
    let mut out = lane.clone();
    if start == section.s && end == source_end {
        return Ok(out);
    }
    if lane.taper.is_some() {
        return Err(map_error(format!(
            "Resolve editable width controls before splitting lane {} at a work zone",
            lane.id
        )));
    }
    let (lo, hi) = (start - section.s, end - section.s);
    out.properties.clip(lo, hi);
    out.widths = polynomials(&lane.widths, lo, hi);
    out.road_marks = RoadMarkSpec::clip_profile(&lane.road_marks, lo, hi);
    let index = lane
        .speeds
        .partition_point(|v| v.s_offset <= lo)
        .saturating_sub(1);
    out.speeds = lane.speeds[index..]
        .iter()
        .take_while(|v| v.s_offset < hi)
        .map(|v| LaneSpeed {
            s_offset: (v.s_offset - lo).max(0.),
            mps: v.mps,
        })
        .collect();
    // Interior cuts are connected below only when both sides of a seam
    // still refer to this exact source section. Never infer a layer change.
    if start > section.s {
        out.predecessors = LaneLinks::default();
    }
    if end < source_end {
        out.successors = LaneLinks::default();
    }
    Ok(out)
}
