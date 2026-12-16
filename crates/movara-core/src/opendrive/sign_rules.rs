use super::*;

fn users(node: Node<'_, '_>) -> Result<Vec<SignUser>, CoreError> {
    let mut users = Vec::new();
    for n in node.children().filter(Node::is_element) {
        let class = || {
            required_child(n, "type")?
                .text()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| xml_error(n, "Missing participant type"))
        };
        users.push(match n.tag_name().name() {
            "animal" => SignUser::Animal,
            "person" => SignUser::Person(class()?),
            "vehicle" => SignUser::Vehicle(class()?),
            "userData" | "include" | "dataQuality" => continue,
            _ => return Err(xml_error(n, "Unknown signal participant")),
        });
    }
    Ok(users)
}

pub(super) fn parse(signal: Node<'_, '_>) -> Result<Vec<SignRule>, CoreError> {
    let Some(node) = optional_child(signal, "semantics")? else {
        return Ok(vec![]);
    };
    let mut rules = vec![];
    for n in node.children().filter(Node::is_element) {
        let class = n.attribute("type").map(str::to_owned);
        let value = n
            .attribute("value")
            .map(|_| number(n, "value"))
            .transpose()?;
        let unit = n.attribute("unit").map(str::to_owned);
        rules.push(match n.tag_name().name() {
            "speed" => SignRule::Speed { class, value, unit },
            "lane" => SignRule::Lane { class },
            "priority" => SignRule::Priority { class },
            "prohibited" => SignRule::Prohibited { users: users(n)? },
            "warning" => SignRule::Warning,
            "routing" => SignRule::Routing,
            "streetname" => SignRule::StreetName,
            "parking" => SignRule::Parking,
            "tourist" => SignRule::Tourist,
            "supplementaryTime" => SignRule::Time { class, value },
            "supplementaryAllows" => SignRule::Allows { users: users(n)? },
            "supplementaryProhibits" => SignRule::Prohibits { users: users(n)? },
            "supplementaryDistance" => SignRule::Distance { class, value, unit },
            "supplementaryEnvironment" => SignRule::Environment { class },
            "supplementaryExplanatory" => SignRule::Explanatory,
            "userData" | "include" | "dataQuality" => continue,
            _ => return Err(xml_error(n, "Unknown signal semantics")),
        });
    }
    Ok(rules)
}
