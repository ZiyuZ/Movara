//! Named bodies use the same dimensions in motion, collision and rendering.
//! Models are optional. A plan without a fleet retains its original mix.
use crate::{VehicleBody, simulation::Vehicle};
use serde::{Deserialize, Serialize};

/// One line of UTF-8 route text. The wire representation is a string.
/// Inline storage keeps the per-frame entity snapshot Copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Headsign([u8; 48]);

impl Headsign {
    pub fn text(&self) -> &str {
        let end = self.0.iter().position(|b| *b == 0).unwrap_or(self.0.len());
        std::str::from_utf8(&self.0[..end]).expect("valid headsign")
    }
}

impl TryFrom<String> for Headsign {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut bytes = [0; 48];
        if value.trim().is_empty()
            || value.len() > bytes.len()
            || value.chars().any(char::is_control)
        {
            return Err("Use one line of up to 48 UTF-8 bytes for the vehicle headsign");
        }
        bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(Self(bytes))
    }
}

impl Serialize for Headsign {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.text())
    }
}

#[cfg(test)]
#[test]
fn signs_use_the_full_utf8_capacity_without_truncation() {
    let text = "站".repeat(16);
    let display = Headsign::try_from(text.clone()).unwrap();
    assert_eq!(display.text(), text);
    for invalid in ["站".repeat(17), String::from(" "), String::from("12\0站")] {
        assert!(Headsign::try_from(invalid).is_err());
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VehicleModel {
    CaoCao60,
    LavidaTaxi,
    HigerA10,
    QinPlusEV,
    Model3,
    ModelY,
    Su7,
    Passat,
    Gl8,
    D1,
    Xingyuan,
}

impl VehicleModel {
    /// Nominal length, width (without mirrors), height, wheelbase in metres.
    pub fn dimensions(self) -> (f64, f64, f64, f64) {
        match self {
            Self::CaoCao60 => (4.640, 1.870, 1.600, 2.760),
            Self::LavidaTaxi => (4.613, 1.765, 1.460, 2.610),
            Self::HigerA10 => (10.490, 2.550, 3.300, 5.700),
            Self::QinPlusEV => (4.795, 1.837, 1.515, 2718. / 1000.),
            Self::Model3 => (4.720, 1.848, 1.442, 2.875),
            Self::ModelY => (4.797, 1.920, 1.624, 2.890),
            Self::Su7 => (4.997, 1.963, 1.455, 3.000),
            Self::Passat => (4.948, 1.836, 1.469, 2.871),
            Self::Gl8 => (5.219, 1.878, 1.805, 3.088),
            Self::D1 => (4.390, 1.850, 1.650, 2.800),
            Self::Xingyuan => (4.135, 1.805, 1.570, 2.650),
        }
    }

    pub fn body(self) -> Option<VehicleBody> {
        match self {
            Self::CaoCao60 | Self::LavidaTaxi => Some(VehicleBody::Taxi),
            Self::HigerA10 => Some(VehicleBody::CityBus),
            _ => None,
        }
    }

    pub fn fits(self, lane: &crate::DirectedLane) -> bool {
        let (length, width, ..) = self.dimensions();
        lane.length >= 2. * length && lane.widths.iter().all(|w| *w >= width + 0.35)
    }

    pub fn has_door(self, door: VehicleDoor) -> bool {
        self != Self::HigerA10 || matches!(door, VehicleDoor::FrontRight | VehicleDoor::RearRight)
    }

    fn duration(self, door: VehicleDoor) -> f64 {
        match (self, door) {
            (Self::D1, VehicleDoor::RearRight)
            | (Self::Gl8, VehicleDoor::RearLeft | VehicleDoor::RearRight) => 1.65,
            (Self::HigerA10, _) => 1.2,
            _ => 0.85,
        }
    }
}

/// A fleet can interleave stock vehicle classes with named models.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FleetEntry {
    Model(VehicleModel),
    Body(VehicleBody),
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VehicleDoor {
    FrontLeft,
    FrontRight,
    RearLeft,
    RearRight,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DoorState {
    /// Front left, front right, rear left, rear right. Zero is closed.
    pub fraction: [f64; 4],
    pub requested: [bool; 4],
}

impl DoorState {
    const DOORS: [VehicleDoor; 4] = [
        VehicleDoor::FrontLeft,
        VehicleDoor::FrontRight,
        VehicleDoor::RearLeft,
        VehicleDoor::RearRight,
    ];

    pub(crate) fn request(&mut self, door: VehicleDoor, open: bool) {
        self.requested[door as usize] = open;
    }

    /// Return whether an opening or closing door still holds the vehicle.
    fn tick(&mut self, model: VehicleModel, dt: f64, curb_remaining: f64) -> bool {
        let mut active = false;
        for door in Self::DOORS {
            let i = door as usize;
            let duration = model.duration(door);
            // Start closing in time for departure, even for large step sizes.
            if curb_remaining > 0. && curb_remaining <= duration + dt + 0.4 {
                self.requested[i] = false;
            }
            let sign = if self.requested[i] { 1. } else { -1. };
            self.fraction[i] = (self.fraction[i] + sign * dt / duration).clamp(0., 1.);
            active |= self.fraction[i] > 0. || self.requested[i];
        }
        active
    }
}

impl Vehicle {
    pub(crate) fn loading_doors(&mut self) {
        let Some(model) = self.vehicle_model else {
            return;
        };
        let doors = self.doors.get_or_insert_default();
        doors.request(VehicleDoor::RearRight, true);
        if model == VehicleModel::HigerA10 {
            doors.request(VehicleDoor::FrontRight, true);
        }
    }

    pub(crate) fn drive_doors(&mut self, dt: f64, remaining: f64) -> bool {
        let (Some(doors), Some(model)) = (&mut self.doors, self.vehicle_model) else {
            return false;
        };
        if !doors.tick(model, dt, remaining) {
            self.doors = None;
        }
        true
    }
}
