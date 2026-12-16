use super::*;
fn value(n: Node<'_, '_>, key: &str) -> Result<Option<f64>, CoreError> {
    n.attribute(key).map(|_| number(n, key)).transpose()
}
fn links(n: Node<'_, '_>) -> Result<BoardLinks, CoreError> {
    Ok(BoardLinks {
        validity: signal_validity(n)?,
        dependencies: context::targets(n, "dependency", "id")?,
        references: context::references(n)?,
        user_data: context::attributes(n),
    })
}
pub(super) fn panels(signal: Node<'_, '_>) -> Result<Vec<StaticBoard>, CoreError> {
    children(signal, "staticBoard")
        .map(|n| {
            let signs = children(n, "sign")
                .map(|s| {
                    Ok(BoardSign {
                        v: value(s, "v")?,
                        z: value(s, "z")?,
                        signal: parse_signal(s)?,
                    })
                })
                .collect::<Result<_, CoreError>>()?;
            Ok(StaticBoard {
                links: links(n)?,
                signs,
            })
        })
        .collect()
}
pub(super) fn messages(signal: Node<'_, '_>) -> Result<Vec<MessageBoard>, CoreError> {
    children(signal, "vmsBoard")
        .map(|n| {
            let areas = children(n, "displayArea")
                .map(|a| {
                    Ok(DisplayArea {
                        index: a
                            .attribute("index")
                            .map(|_| scalar(a, "index"))
                            .transpose()?,
                        width: a.attribute("width").map(str::to_owned),
                        height: a.attribute("height").map(str::to_owned),
                        v: value(a, "v")?,
                        z: value(a, "z")?,
                    })
                })
                .collect::<Result<_, CoreError>>()?;
            Ok(MessageBoard {
                links: links(n)?,
                display_type: n.attribute("displayType").map(str::to_owned),
                width: value(n, "displayWidth")?,
                height: value(n, "displayHeight")?,
                v: value(n, "v")?,
                z: value(n, "z")?,
                areas,
            })
        })
        .collect()
}
