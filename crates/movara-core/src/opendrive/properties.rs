use super::*;
pub(super) fn parse(lane: Node<'_, '_>) -> Result<LaneProperties, CoreError> {
    let mut p = LaneProperties::default();
    for n in children(lane, "material") {
        p.materials.push(LaneMaterial {
            s_offset: number(n, "sOffset")?,
            surface: n.attribute("surface").map(str::to_owned),
            friction: number(n, "friction")?,
            roughness: n
                .attribute("roughness")
                .map(|_| number(n, "roughness"))
                .transpose()?,
        });
    }
    for n in children(lane, "height") {
        p.heights.push(LaneHeight {
            s_offset: number(n, "sOffset")?,
            inner: number(n, "inner")?,
            outer: number(n, "outer")?,
        });
    }
    for n in children(lane, "rule") {
        p.rules.push(LaneRule {
            s_offset: number(n, "sOffset")?,
            value: attr(n, "value")?.to_owned(),
        });
    }
    for n in children(lane, "access") {
        let s_offset = number(n, "sOffset")?;
        let allow = match n.attribute("rule") {
            Some("allow") => true,
            Some("deny") => false,
            _ => {
                return Err(xml_error(
                    n,
                    "lane access needs an explicit allow or deny rule",
                ));
            }
        };
        let mut participants = children(n, "restriction")
            .map(|r| identifier(r, "type"))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(legacy) = n.attribute("restriction") {
            participants.push(legacy.to_owned());
        }
        if participants.is_empty() {
            return Err(xml_error(n, "missing lane access participants"));
        }
        if let Some(last) = p.access.last_mut().filter(|a| a.s_offset == s_offset) {
            if last.allow != allow {
                return Err(xml_error(n, "mixed allow and deny at one lane station"));
            }
            last.participants.extend(participants);
        } else {
            p.access.push(LaneAccess {
                s_offset,
                allow,
                participants,
            });
        }
    }
    Ok(p)
}
