use super::*;

fn track(n: Node<'_, '_>) -> Result<TrackContact, CoreError> {
    Ok(TrackContact {
        road: identifier(n, "id")?,
        s: number(n, "s")?,
        forward: match attr(n, "dir")? {
            "+" => true,
            "-" => false,
            _ => return Err(xml_error(n, "track direction must be + or -")),
        },
    })
}

pub(super) fn railroad(road: Node<'_, '_>) -> Result<Option<Railroad>, CoreError> {
    let Some(n) = optional_child(road, "railroad")? else {
        return Ok(None);
    };
    let mut switches = vec![];
    for sw in children(n, "switch") {
        let position = match attr(sw, "position")? {
            "dynamic" => SwitchPosition::Dynamic,
            "straight" => SwitchPosition::Straight,
            "turn" => SwitchPosition::Turn,
            _ => return Err(xml_error(sw, "invalid switch position")),
        };
        let partner = if let Some(p) = optional_child(sw, "partner")? {
            Some(SwitchPartner {
                id: identifier(p, "id")?,
                name: p.attribute("name").map(str::to_owned),
            })
        } else {
            None
        };
        switches.push(TrackSwitch {
            id: identifier(sw, "id")?,
            name: attr(sw, "name")?.to_owned(),
            position,
            main: track(required_child(sw, "mainTrack")?)?,
            side: track(required_child(sw, "sideTrack")?)?,
            partner,
        });
    }
    Ok(Some(Railroad { switches }))
}

pub(super) fn stations(root: Node<'_, '_>) -> Result<Vec<RailStation>, CoreError> {
    let mut stations = vec![];
    for n in children(root, "station") {
        let size = match n.attribute("type") {
            None => None,
            Some("small") => Some(StationSize::Small),
            Some("medium") => Some(StationSize::Medium),
            Some("large") => Some(StationSize::Large),
            _ => return Err(xml_error(n, "invalid station size")),
        };
        let mut platforms = vec![];
        for p in children(n, "platform") {
            let mut segments = vec![];
            for seg in children(p, "segment") {
                let left = match attr(seg, "side")? {
                    "left" => true,
                    "right" => false,
                    _ => return Err(xml_error(seg, "platform side must be left or right")),
                };
                segments.push(PlatformSegment {
                    road: identifier(seg, "roadId")?,
                    start: number(seg, "sStart")?,
                    end: number(seg, "sEnd")?,
                    left,
                });
            }
            platforms.push(Platform {
                id: identifier(p, "id")?,
                name: p.attribute("name").map(str::to_owned),
                segments,
            });
        }
        stations.push(RailStation {
            id: identifier(n, "id")?,
            name: attr(n, "name")?.to_owned(),
            size,
            platforms,
        });
    }
    Ok(stations)
}
