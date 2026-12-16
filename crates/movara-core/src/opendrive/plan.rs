//! Reconcile a stale approach length only when both in-road and junction data agree.
use super::*;
use crate::math::normalize_angle;
use std::f64::consts::PI;

pub(super) struct LengthCorrection {
    pub id: String,
    pub declared: f64,
}

impl LengthCorrection {
    pub fn verify(
        &self,
        roads: &[RoadSpec],
        junctions: &[JunctionSpec],
    ) -> Result<String, CoreError> {
        let invalid = || {
            map_error(format!(
                "Road {}: planView does not cover the declared road length ({} m), no consistent signal and junction evidence for correction",
                self.id, self.declared
            ))
        };
        let road = roads.iter().find(|r| r.id == self.id).ok_or_else(invalid)?;
        let signal = road
            .signals
            .iter()
            .find(|s| s.s > self.declared && s.s <= road.length)
            .ok_or_else(invalid)?;
        let link = road.successor.as_ref().ok_or_else(invalid)?;
        let junction = junctions
            .iter()
            .find(|j| j.id == link.element_id && !j.direct)
            .ok_or_else(invalid)?;
        let end = road.eval_reference_line(road.length)?;
        let mut matches = 0;
        for c in junction
            .connections
            .iter()
            .filter(|c| c.incoming_road == self.id)
        {
            let connector = roads
                .iter()
                .find(|r| r.id == c.connecting_road && r.junction_id.as_ref() == Some(&junction.id))
                .ok_or_else(invalid)?;
            let (target, s, turn) = match c.contact_point {
                ContactPoint::Start => (&connector.predecessor, 0., 0.),
                ContactPoint::End => (&connector.successor, connector.length, PI),
            };
            if !target.as_ref().is_some_and(|l| {
                l.element_type == LinkElementType::Road
                    && l.element_id == self.id
                    && l.contact_point == Some(ContactPoint::End)
            }) {
                return Err(invalid());
            }
            let contact = connector.eval_reference_line(s)?;
            let (p, q) = (end.position, contact.position);
            let gap = (p.x - q.x).hypot(p.y - q.y).hypot(p.z - q.z);
            let angle = normalize_angle(end.heading - contact.heading + turn).abs();
            if !(gap <= STATION_TOLERANCE && angle <= 1e-7) {
                return Err(invalid());
            }
            matches += 1;
        }
        if matches == 0 {
            return Err(invalid());
        }
        Ok(format!(
            "Road {}: corrected declared length from {} m to {} m using planView, signal {} at s={} m and {} matching connections in junction {}.",
            self.id, self.declared, road.length, signal.id, signal.s, matches, junction.id
        ))
    }
}
