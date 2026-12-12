use super::*;

/// OpenDRIVE roadMark attributes and ordered stroke definitions. Offsets are in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMarkSpec {
    pub s_offset: f64,
    pub kind: String,
    pub color: String,
    pub weight: String,
    pub material: String,
    pub width: f64,
    pub height: f64,
    /// Relative to increasing/decreasing lane IDs, independent of travel direction.
    pub lane_change: String,
    pub type_name: Option<String>,
    pub type_width: Option<f64>,
    pub lines: Vec<RoadMarkLine>,
    pub sway: Vec<CubicPoly>,
}

/// A repeating type/line or a single explicit/line, relative to the parent roadMark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMarkLine {
    pub explicit: bool,
    pub length: f64,
    pub space: f64,
    pub t_offset: f64,
    pub s_offset: f64,
    pub width: f64,
    pub color: String,
    pub rule: String,
}

fn dimension(node: Node<'_, '_>, name: &str) -> Result<f64, CoreError> {
    let value = optional_number(node, name)?;
    if value < 0.0 {
        return Err(xml_error(node, format!("{name} must be nonnegative")));
    }
    Ok(value)
}

fn parse_mark(node: Node<'_, '_>) -> Result<RoadMarkSpec, CoreError> {
    let pattern = optional_child(node, "type")?;
    let explicit = optional_child(node, "explicit")?;
    let color = node.attribute("color").unwrap_or("standard");
    let mut lines = Vec::new();
    for group in pattern.into_iter().chain(explicit) {
        for line in children(group, "line") {
            let length = number(line, "length")?;
            if length < 0.0 {
                return Err(xml_error(line, "line length must be nonnegative"));
            }
            lines.push(RoadMarkLine {
                explicit: group.has_tag_name("explicit"),
                length,
                space: dimension(line, "space")?,
                t_offset: optional_number(line, "tOffset")?,
                s_offset: optional_number(line, "sOffset")?,
                width: dimension(line, "width")?,
                color: line.attribute("color").unwrap_or(color).into(),
                rule: line.attribute("rule").unwrap_or("none").into(),
            });
        }
    }
    Ok(RoadMarkSpec {
        s_offset: number(node, "sOffset")?,
        kind: identifier(node, "type")?,
        color: color.into(),
        weight: node.attribute("weight").unwrap_or("standard").into(),
        material: node.attribute("material").unwrap_or("standard").into(),
        width: dimension(node, "width")?,
        height: optional_number(node, "height")?,
        lane_change: node.attribute("laneChange").unwrap_or("both").into(),
        type_name: pattern.and_then(|p| p.attribute("name")).map(String::from),
        type_width: pattern
            .filter(|p| p.has_attribute("width"))
            .map(|p| dimension(p, "width"))
            .transpose()?,
        lines,
        sway: parse_polys(node, "sway", "ds")?,
    })
}

pub(super) fn parse_marks(lane: Node<'_, '_>) -> Result<Vec<RoadMarkSpec>, CoreError> {
    let mut marks = children(lane, "roadMark")
        .map(parse_mark)
        .collect::<Result<Vec<_>, _>>()?;
    marks.sort_by(|a, b| a.s_offset.total_cmp(&b.s_offset));
    if marks.first().is_some_and(|m| m.s_offset < 0.0)
        || marks.windows(2).any(|p| p[0].s_offset == p[1].s_offset)
    {
        return Err(xml_error(
            lane,
            "roadMark offsets must be nonnegative and unique",
        ));
    }
    Ok(marks)
}
