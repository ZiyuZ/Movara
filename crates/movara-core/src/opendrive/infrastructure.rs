use super::*;

fn value(n: Node<'_, '_>, key: &str) -> Result<Option<f64>, CoreError> {
    n.attribute(key).map(|_| number(n, key)).transpose()
}
pub(super) fn surfaces(parent: Node<'_, '_>) -> Result<Vec<SurfaceFile>, CoreError> {
    let Some(surface) = optional_child(parent, "surface")? else {
        return Ok(vec![]);
    };
    children(surface, "CRG")
        .map(|n| {
            Ok(SurfaceFile {
                file: identifier(n, "file")?,
                start: number(n, "sStart")?,
                end: number(n, "sEnd")?,
                orientation: identifier(n, "orientation")?,
                mode: identifier(n, "mode")?,
                purpose: n.attribute("purpose").map(str::to_owned),
                s_offset: value(n, "sOffset")?,
                t_offset: value(n, "tOffset")?,
                x_offset: value(n, "xOffset")?,
                y_offset: value(n, "yOffset")?,
                z_offset: value(n, "zOffset")?,
                z_scale: value(n, "zScale")?,
                h_offset: value(n, "hOffset")?,
            })
        })
        .collect()
}
pub(super) fn parse(road: Node<'_, '_>) -> Result<Infrastructure, CoreError> {
    let mut data = Infrastructure {
        surfaces: surfaces(road)?,
        ..Default::default()
    };
    let Some(objects) = optional_child(road, "objects")? else {
        return Ok(data);
    };
    for n in children(objects, "objectReference") {
        data.references.push(ObjectReference {
            id: identifier(n, "id")?,
            s: number(n, "s")?,
            t: number(n, "t")?,
            z_offset: value(n, "zOffset")?,
            valid_length: value(n, "validLength")?,
            orientation: identifier(n, "orientation")?,
            validity: signal_validity(n)?,
        });
    }
    for n in children(objects, "tunnel").chain(children(objects, "bridge")) {
        let class = identifier(n, "type")?;
        let kind = if n.has_tag_name("bridge") {
            StructureKind::Bridge { material: class }
        } else {
            StructureKind::Tunnel {
                class,
                lighting: value(n, "lighting")?,
                daylight: value(n, "daylight")?,
            }
        };
        data.structures.push(RoadStructure {
            id: identifier(n, "id")?,
            name: n.attribute("name").map(str::to_owned),
            s: number(n, "s")?,
            length: number(n, "length")?,
            kind,
            validity: signal_validity(n)?,
        });
    }
    Ok(data)
}
