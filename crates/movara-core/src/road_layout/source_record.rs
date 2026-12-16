//! Opaque source identifiers stay separate from editable road and lane IDs.
//! Names are restricted to known records before generating XML from a project.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Record")]
pub struct SourceRecord {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<SourceChild>,
    tag: String,
    attributes: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    #[serde(default)]
    children: Vec<SourceChild>,
    tag: String,
    attributes: BTreeMap<String, String>,
}
// These are vendor identifiers, including the links in the source file's
// namespace. Only lane/link defines the editable OpenDRIVE topology.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceChild {
    pub(crate) tag: String,
    pub(crate) attributes: BTreeMap<String, String>,
}
impl SourceChild {
    pub fn tag(&self) -> &str {
        &self.tag
    }
    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.attributes
    }
}
impl TryFrom<Record> for SourceRecord {
    type Error = String;
    fn try_from(value: Record) -> Result<Self, String> {
        let Record {
            tag,
            attributes,
            children,
        } = value;
        let keys: &[&str] = match tag.as_str() {
            "vectorScene" => &["program", "version"],
            "vectorRoad" => &["roadId", "corner"],
            "vectorJunction" => &["junctionId"],
            "vectorLaneSection" => &[],
            "vectorLane" => &["sOffset", "laneId", "travelDir"],
            "vectorSignal" => &["signalId", "gateId", "turnRelation"],
            "partRailML" => &["s", "id"],
            _ => return Err(format!("Unsupported source record {tag}")),
        };
        if attributes.keys().any(|k| !keys.contains(&k.as_str())) {
            return Err(format!("Unexpected attribute for {tag}"));
        }
        for child in &children {
            let keys = match (tag.as_str(), child.tag.as_str()) {
                ("vectorLane", "predecessor" | "successor") => ["id", "virtual"],
                ("vectorLaneSection", "carriageway") => ["leftBoundary", "rightBoundary"],
                _ => return Err(format!("Unexpected child of {tag}")),
            };
            if child.attributes.keys().any(|k| !keys.contains(&k.as_str())) {
                return Err(format!("Unexpected attribute for {}", child.tag));
            }
        }
        Ok(Self {
            tag,
            attributes,
            children,
        })
    }
}
impl SourceRecord {
    pub fn tag(&self) -> &str {
        &self.tag
    }
    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.attributes
    }
    pub fn children(&self) -> &[SourceChild] {
        &self.children
    }
    pub(crate) fn read(node: roxmltree::Node<'_, '_>) -> Option<Self> {
        fn record(n: roxmltree::Node<'_, '_>) -> Option<SourceChild> {
            if n.tag_name().namespace().is_some()
                || n.children()
                    .any(|c| c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty()))
                || n.attributes().any(|a| a.namespace().is_some())
            {
                return None;
            }
            Some(SourceChild {
                tag: n.tag_name().name().into(),
                attributes: n
                    .attributes()
                    .map(|a| (a.name().into(), a.value().into()))
                    .collect(),
            })
        }
        let SourceChild { tag, attributes } = record(node)?;
        let children = node
            .children()
            .filter(|n| n.is_element())
            .map(|n| {
                if n.children().any(|c| c.is_element()) {
                    return None;
                }
                record(n)
            })
            .collect::<Option<Vec<_>>>()?;
        Self::try_from(Record {
            tag,
            attributes,
            children,
        })
        .ok()
    }
}
