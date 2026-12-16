//! Signal placements belong to their source road. References keep their own
//! station, orientation and validity when the physical device moves.
use super::*;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignalSettings {
    pub s: Option<f64>,
    pub t: Option<f64>,
    pub z_offset: Option<f64>,
    pub h_offset: Option<f64>,
    pub orientation: Option<String>,
    /// In the existing sign's unit, so undo restores the original value exactly.
    pub value: Option<f64>,
    pub priority: Option<ApproachControl>,
}

impl SignalSettings {
    pub(super) fn apply(self, road: &mut RoadSpec, id: &str) -> Result<Self, CoreError> {
        let signal = road
            .signals
            .iter_mut()
            .find(|s| s.id == id && !s.invalidated)
            .ok_or_else(|| invalid(format!("Unknown active signal {id} on road {}", road.id)))?;
        if signal.approach.is_some() {
            return Err(invalid("Edit the junction approach that owns this signal"));
        }
        if self == Self::default()
            || [self.s, self.t, self.z_offset, self.h_offset, self.value]
                .into_iter()
                .flatten()
                .any(|x| !x.is_finite())
        {
            return Err(invalid(format!(
                "Signal {id} needs finite placement or sign settings"
            )));
        }
        if self.s.is_some_and(|s| !(0.0..=road.length).contains(&s)) {
            return Err(invalid(format!(
                "Signal {id} must be within road {} (0 to {} m)",
                road.id, road.length
            )));
        }
        if let Some(s) = self.s
            && !signal.validity.is_empty()
        {
            let sections = &road.lane_sections;
            let index = sections.partition_point(|section| section.s <= s);
            let section = index
                .checked_sub(1)
                .and_then(|i| sections.get(i))
                .ok_or_else(|| invalid("Missing signal lane section"))?;
            for &(from, to) in &signal.validity {
                for lane in [from, to] {
                    if lane != 0
                        && !section
                            .left
                            .iter()
                            .chain(&section.right)
                            .any(|l| l.id == lane)
                    {
                        return Err(invalid(format!(
                            "Signal {id} needs lane {lane} at {s} m on road {}",
                            road.id
                        )));
                    }
                }
            }
        }
        if self
            .orientation
            .as_deref()
            .is_some_and(|v| !matches!(v, "+" | "-" | "none"))
        {
            return Err(invalid("Signal orientation must be +, - or none"));
        }
        let mut undo = Self::default();
        if self.value.is_some() || self.priority.is_some() {
            if signal.dynamic
                || !matches!(
                    signal.country.to_ascii_uppercase().as_str(),
                    "" | "DE" | "DEU" | "OPENDRIVE"
                )
            {
                return Err(invalid(format!("Unsupported sign catalog for signal {id}")));
            }
            if let Some(value) = self.value {
                if signal.signal_type != "274" || value <= 0. || signal.value.is_none() {
                    return Err(invalid("Choose a speed limit sign and a positive limit"));
                }
                undo.value = signal.value.replace(value);
            }
            if let Some(control) = self.priority {
                undo.priority = Some(match signal.signal_type.as_str() {
                    "205" => ApproachControl::Yield,
                    "206" => ApproachControl::Stop,
                    _ => return Err(invalid("Choose a stop or yield sign")),
                });
                signal.signal_type = match control {
                    ApproachControl::Stop => "206",
                    ApproachControl::Yield => "205",
                }
                .into();
            }
        }
        undo.s = self.s.map(|v| std::mem::replace(&mut signal.s, v));
        undo.t = self.t.map(|v| std::mem::replace(&mut signal.t, v));
        undo.z_offset = self
            .z_offset
            .map(|v| std::mem::replace(&mut signal.z_offset, v));
        undo.h_offset = self
            .h_offset
            .map(|v| std::mem::replace(&mut signal.h_offset, v));
        undo.orientation = self
            .orientation
            .map(|v| std::mem::replace(&mut signal.orientation, v));
        Ok(undo)
    }
}

/// Source-owned, rectangular road objects. Objects with a world-space
/// outline require an outline edit, not just a change of their anchor.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoadObjectSettings {
    pub s: Option<f64>,
    pub t: Option<f64>,
    pub z_offset: Option<f64>,
    pub hdg: Option<f64>,
    pub length: Option<f64>,
    pub width: Option<f64>,
}

impl RoadObjectSettings {
    pub(super) fn apply(self, road: &mut RoadSpec, id: &str) -> Result<Self, CoreError> {
        let mut objects = road.objects.iter_mut().filter(|o| o.id == id);
        let Some(o) = objects.next() else {
            return Err(invalid(format!("Unknown object {id} on road {}", road.id)));
        };
        if objects.next().is_some()
            || road.auto_junctions
            || o.invalidated
            || o.crossing_owner.is_some()
            || o.radius.is_some()
            || !o.outlines.is_empty()
            || (o.object_type != "crosswalk" && o.pavement.is_none())
        {
            return Err(invalid(format!(
                "Choose one rectangular crossing or pavement marking on road {}",
                road.id
            )));
        }
        if self == Self::default()
            || self.s.is_some_and(|v| !(0.0..=road.length).contains(&v))
            || [self.t, self.z_offset, self.hdg]
                .into_iter()
                .flatten()
                .any(|v| !v.is_finite())
            || [self.length, self.width]
                .into_iter()
                .flatten()
                .any(|v| !v.is_finite() || v < 0.)
            || (o.object_type == "crosswalk" && (self.length == Some(0.) || self.width == Some(0.)))
        {
            return Err(invalid(format!(
                "Invalid placement or dimensions for object {id} on road {}",
                road.id
            )));
        }
        Ok(Self {
            s: self.s.map(|v| std::mem::replace(&mut o.s, v)),
            t: self.t.map(|v| std::mem::replace(&mut o.t, v)),
            z_offset: self.z_offset.map(|v| std::mem::replace(&mut o.z_offset, v)),
            hdg: self.hdg.map(|v| std::mem::replace(&mut o.hdg, v)),
            length: self.length.map(|v| std::mem::replace(&mut o.length, v)),
            width: self.width.map(|v| std::mem::replace(&mut o.width, v)),
        })
    }
}
