pub(super) mod contacts;

use super::*;

pub(super) fn flag(n: Node<'_, '_>, tag: &str) -> Result<bool, CoreError> {
    match n.attribute(tag) {
        None | Some("false" | "0") => Ok(false),
        Some("true" | "1") => Ok(true),
        _ => Err(xml_error(n, format!("invalid boolean {tag}"))),
    }
}

fn temporary(n: Node<'_, '_>) -> Result<bool, CoreError> {
    match n.attribute("layer") {
        None | Some("permanent") => Ok(false),
        Some("temporary") => Ok(true),
        _ => Err(xml_error(n, "unknown lane layer")),
    }
}

pub(super) fn links(link: Option<Node<'_, '_>>, tag: &'static str) -> Result<LaneLinks, CoreError> {
    let mut links = LaneLinks::default();
    if let Some(link) = link {
        for part in children(link, tag) {
            let group = if temporary(part)? {
                &mut links.temporary
            } else {
                &mut links.permanent
            };
            let id = scalar(part, "id")?;
            if group.contains(&id) {
                return Err(xml_error(
                    part,
                    format!("duplicate {tag} lane {id} in the same layer"),
                ));
            }
            group.push(id);
        }
    }
    Ok(links)
}

pub(super) fn parse(
    road: Node<'_, '_>,
    length: f64,
) -> Result<(LaneLayer, Option<LaneLayer>), CoreError> {
    let (mut base, mut overlay) = (None, None);
    for node in children(road, "lanes") {
        let temp = temporary(node)?;
        let dest = if temp { &mut overlay } else { &mut base };
        if dest.is_some() {
            return Err(xml_error(node, "duplicate lane layer"));
        }
        let lane_offsets = parse_polys(node, "laneOffset", "s")?;
        let mut sections = children(node, "laneSection")
            .map(|n| number(n, "s").map(|s| (s, n)))
            .collect::<Result<Vec<_>, _>>()?;
        sections.sort_by(|a, b| a.0.total_cmp(&b.0));
        if sections.is_empty() || (!temp && sections[0].0 != 0.) {
            return Err(xml_error(
                node,
                "permanent lane sections must start at 0 and increase within the road",
            ));
        }
        let mut lane_sections = Vec::new();
        for (i, &(s, part)) in sections.iter().enumerate() {
            let next = sections.get(i + 1).map_or(length, |next| next.0);
            let end = if part.has_attribute("length") {
                if !temp {
                    return Err(xml_error(
                        part,
                        "only temporary lane sections may set length",
                    ));
                }
                s + number(part, "length")?
            } else {
                next
            };
            if s < 0. || s >= length || end <= s || end > next + 1e-7 {
                return Err(xml_error(
                    part,
                    "lane sections must increase without overlap within the road",
                ));
            }
            if temp
                && part.descendants().any(|n| {
                    n.has_tag_name("lane")
                        && n.children()
                            .any(|p| p.has_tag_name("height") || p.has_tag_name("material"))
                })
            {
                return Err(xml_error(
                    part,
                    "temporary lanes inherit height and material from the permanent layer",
                ));
            }
            let section = parse_section(part, !lane_offsets.is_empty(), end - s)?;
            for (sign, side) in [(1, &section.left), (-1, &section.right)] {
                for (rank, lane) in side.iter().enumerate() {
                    let expected = sign * (rank as i32 + 1);
                    if lane.id != expected {
                        return Err(xml_error(
                            part,
                            format!(
                                "road {} section {i} at s={s}: expected consecutive lane ID {expected}, found {} ({})",
                                attr(road, "id")?,
                                lane.id,
                                lane.lane_type
                            ),
                        ));
                    }
                }
            }
            lane_sections.push(section);
        }
        *dest = Some(LaneLayer {
            lane_offsets,
            lane_sections,
        });
    }
    Ok((
        base.ok_or_else(|| xml_error(road, "missing permanent <lanes>"))?,
        overlay,
    ))
}

/// A record at the exact section end has no painted interval. Report it in
/// source_only, rather than letting it start a line in a different section.
pub(super) fn remove_empty_marks(sections: &mut [LaneSection], length: f64) -> usize {
    let mut count = 0;
    let mut next = length;
    for s in sections.iter_mut().rev() {
        let end = s.length.unwrap_or(next - s.s);
        for lane in s.left.iter_mut().chain(&mut s.right).chain(&mut s.center) {
            let n = lane.road_marks.len();
            lane.road_marks
                .retain(|m| (m.s_offset - end).abs() > 1e-9 || m.s_offset == 0.);
            count += n - lane.road_marks.len();
        }
        next = s.s;
    }
    count
}

// A taper tip shares a physical path with the neighbouring lane. Its
// traversal links cannot be ordinary lane links at the zero-width endpoint.
pub(super) fn read_transition(node: Node<'_, '_>, lane: &mut LaneSpec) -> Result<(), CoreError> {
    let mut records =
        children(node, "userData").filter(|n| n.attribute("code") == Some("movara.transition"));
    let Some(ext) = records.next() else {
        return Ok(());
    };
    if records.next().is_some() || lane.id == 0 {
        return Err(xml_error(ext, "expected one transition on a side lane"));
    }
    let reserved = optional_child(ext, "reserved")?.is_some();
    if reserved {
        if lane.lane_type != "restricted" {
            return Err(xml_error(ext, "reserved path requires a restricted lane"));
        }
        lane.lane_type = "taper".into();
    }
    if let Some(t) = optional_child(ext, "taper")? {
        let wide = number(t, "wide")?;
        let tip = number(t, "tip")?;
        let mode = match attr(t, "mode")? {
            "shared" => TaperMode::Shared,
            "inner" => TaperMode::Inner,
            "outer" => TaperMode::Outer,
            _ => return Err(xml_error(t, "invalid transition mode")),
        };
        if wide.min(tip) != 0.
            || wide == tip
            || (mode == TaperMode::Inner) != reserved
            || (!reserved && lane.lane_type != "driving")
        {
            return Err(xml_error(t, "invalid transition endpoints or lane role"));
        }
        lane.taper = Some(LaneTaper { wide, tip, mode });
    }
    let mut has_links = false;
    for (name, slot) in [
        ("predecessor", &mut lane.predecessors),
        ("successor", &mut lane.successors),
    ] {
        let extra = links(Some(ext), name)?;
        if !extra.is_empty() {
            if !slot.is_empty() {
                return Err(xml_error(ext, "conflicting transition links"));
            }
            *slot = extra;
            has_links = true;
        }
    }
    if !reserved && lane.taper.is_none() && !has_links {
        return Err(xml_error(ext, "empty transition record"));
    }
    Ok(())
}
