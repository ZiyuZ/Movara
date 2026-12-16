//! Panels share their host's station. Each static sign has its own local
//! placement and identity. A VMS display area stores no trial-time content.
use super::*;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoardLinks {
    pub validity: Vec<(i32, i32)>,
    pub dependencies: Vec<SignalTarget>,
    pub references: Vec<DeviceReference>,
    pub user_data: Vec<UserAttribute>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticBoard {
    pub links: BoardLinks,
    pub signs: Vec<BoardSign>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardSign {
    pub v: Option<f64>,
    pub z: Option<f64>,
    /// The road coordinates are unused for a board face and must be zero.
    pub signal: SignalSpec,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageBoard {
    pub links: BoardLinks,
    pub display_type: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub v: Option<f64>,
    pub z: Option<f64>,
    pub areas: Vec<DisplayArea>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayArea {
    pub index: Option<i32>,
    pub width: Option<String>,
    pub height: Option<String>,
    pub v: Option<f64>,
    pub z: Option<f64>,
}
impl SignalSpec {
    pub fn faces(&self) -> impl Iterator<Item = &SignalSpec> {
        std::iter::once(self).chain(
            self.details
                .boards
                .iter()
                .flat_map(|b| b.signs.iter().map(|f| &f.signal)),
        )
    }
    pub fn physical_anchors_mut(&mut self) -> impl Iterator<Item = (&str, &mut SignalPosition)> {
        self.details
            .physical
            .iter_mut()
            .map(|p| (self.id.as_str(), p))
            .chain(self.details.boards.iter_mut().flat_map(|b| {
                b.signs.iter_mut().filter_map(|f| {
                    Some((f.signal.id.as_str(), f.signal.details.physical.as_mut()?))
                })
            }))
    }
    pub(super) fn check_boards(&self) -> Result<(), CoreError> {
        for face in self.details.boards.iter().flat_map(|b| &b.signs) {
            let s = &face.signal;
            if !s.details.boards.is_empty()
                || !s.details.message_boards.is_empty()
                || [s.s, s.t, s.z_offset] != [0.; 3]
            {
                return Err(map_error(format!(
                    "Sign {} must use its board's local coordinates",
                    s.id
                )));
            }
        }
        for board in &self.details.message_boards {
            let mut indices = std::collections::BTreeSet::new();
            for index in board.areas.iter().filter_map(|a| a.index) {
                if !indices.insert(index) {
                    return Err(map_error(format!(
                        "Signal {} has duplicate display area {index}",
                        self.id
                    )));
                }
            }
        }
        Ok(())
    }
}
