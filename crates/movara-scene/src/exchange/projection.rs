//! Project IDs and bidirectional pavement onto the interchange representation.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Names = BTreeMap<String, String>;

#[test]
fn generated_approaches_share_one_controller_without_overwriting_imports() {
    let project = crate::ProjectLayout {
        name: "Crossroads".into(),
        roads: vec![
            crate::straight_road(1, [-92., 0.], [92., 0.], true).unwrap(),
            crate::straight_road(2, [0., -92.], [0., 92.], true).unwrap(),
        ],
        ..Default::default()
    };
    let settings = crate::model::JunctionSettings {
        control: Some(crate::JunctionControl::Signals),
        ..Default::default()
    };
    let controls = BTreeMap::from([("auto:1+2".to_owned(), settings)]);
    let mut layout = crate::compile::resolve(&project, &controls, &Default::default()).unwrap();
    let signals: BTreeSet<_> = layout
        .roads
        .iter()
        .flat_map(|r| &r.signals)
        .filter(|s| s.dynamic)
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(signals.len(), 4);
    let existing = signals.first().unwrap().clone();
    layout.context.controllers.push(SignalController {
        id: "1".into(),
        name: None,
        sequence: None,
        controls: vec![SignalTarget {
            signal_id: existing.clone(),
            kind: None,
        }],
    });
    group_signals(&mut layout);
    group_signals(&mut layout);
    assert_eq!(layout.context.controllers.len(), 2);
    let c = &layout.context.controllers[1];
    assert_eq!(c.id, "2");
    assert_eq!(layout.junctions[0].context.controllers[0].id, c.id);
    assert_eq!(c.controls.len(), 3);
    assert!(
        c.controls
            .iter()
            .all(|t| t.signal_id != existing && signals.contains(&t.signal_id))
    );
}

/// Approach keys belong to the editable project. Express their grouping in
/// the standard controller table so an independent reader can associate the
/// lights with the junction even without Movara's timing plans.
pub(super) fn group_signals(layout: &mut RoadLayout) {
    let mut groups = BTreeMap::<_, Vec<SignalTarget>>::new();
    let mut reserved = BTreeSet::new();
    let mut controlled = BTreeSet::new();
    for controller in &layout.context.controllers {
        reserved.insert(controller.id.clone());
        for target in &controller.controls {
            controlled.insert(target.signal_id.as_str());
        }
    }
    for binding in layout.junctions.iter().flat_map(|j| &j.context.controllers) {
        reserved.insert(binding.id.clone());
    }
    for signal in layout.roads.iter().flat_map(|road| &road.signals) {
        if signal.dynamic
            && !controlled.contains(signal.id.as_str())
            && let Some(key) = &signal.approach
        {
            groups
                .entry(key.junction.as_str())
                .or_default()
                .push(SignalTarget {
                    signal_id: signal.id.clone(),
                    kind: None,
                });
        }
    }
    let mut ids = (1u64..)
        .map(|i| i.to_string())
        .filter(|id| !reserved.contains(id));
    for junction in &mut layout.junctions {
        if let Some(controls) = groups.remove(junction.id.as_str()) {
            let id = ids.next().unwrap();
            layout.context.controllers.push(SignalController {
                id: id.clone(),
                name: None,
                sequence: None,
                controls,
            });
            junction.context.controllers.push(ControllerBinding {
                id,
                kind: Some("trafficLight".into()),
                sequence: None,
            });
        }
    }
}

fn numeric<'a>(ids: impl Iterator<Item = &'a str> + Clone) -> Names {
    let reserved: BTreeSet<_> = ids.clone().filter_map(|s| s.parse::<u32>().ok()).collect();
    let mut free = (0..=u32::MAX).filter(|i| !reserved.contains(i));
    ids.filter(|s| {
        s.parse::<u32>().is_err() || s.starts_with('+') || s.len() > 1 && s.starts_with('0')
    })
    .map(|s| (s.to_owned(), free.next().unwrap().to_string()))
    .collect()
}

pub(super) struct Ids {
    roads: Names,
    junctions: Names,
}
impl Ids {
    pub fn new(layout: &RoadLayout) -> Self {
        Self {
            roads: numeric(layout.roads.iter().map(|r| r.id.as_str())),
            junctions: numeric(layout.junctions.iter().map(|j| j.id.as_str())),
        }
    }
    pub fn changed(&self) -> bool {
        !self.roads.is_empty() || !self.junctions.is_empty()
    }
    pub fn inverse(self) -> Self {
        let invert = |names: Names| names.into_iter().map(|(a, b)| (b, a)).collect();
        Self {
            roads: invert(self.roads),
            junctions: invert(self.junctions),
        }
    }
    pub fn apply(&self, layout: &mut RoadLayout) {
        let rename = |s: &mut String, map: &Names| {
            if let Some(new) = map.get(s) {
                s.clone_from(new)
            }
        };
        for r in &mut layout.roads {
            rename(&mut r.id, &self.roads);
            // The approach references the resolved junction. Its sourceRoad
            // identifies the authored road before splitting and is not a link.
            for o in &mut r.objects {
                if let Some(CrossingOwner::Approach(key)) = &mut o.crossing_owner {
                    rename(&mut key.junction, &self.junctions);
                }
            }
            if let Some(rail) = &mut r.railroad {
                for sw in &mut rail.switches {
                    rename(&mut sw.main.road, &self.roads);
                    rename(&mut sw.side.road, &self.roads);
                }
            }
            for (_, anchor) in r
                .signals
                .iter_mut()
                .flat_map(SignalSpec::physical_anchors_mut)
            {
                if let SignalPosition::Road { road, .. } = anchor {
                    rename(road, &self.roads);
                }
            }
            if let Some(j) = &mut r.junction_id {
                rename(j, &self.junctions)
            }
            for link in r.predecessor.iter_mut().chain(&mut r.successor) {
                rename(
                    &mut link.element_id,
                    match link.element_type {
                        LinkElementType::Road => &self.roads,
                        LinkElementType::Junction => &self.junctions,
                    },
                );
            }
        }
        for station in &mut layout.context.stations {
            for seg in station.platforms.iter_mut().flat_map(|p| &mut p.segments) {
                rename(&mut seg.road, &self.roads);
            }
        }
        for group in &mut layout.context.junction_groups {
            for id in &mut group.members {
                rename(id, &self.junctions);
            }
        }
        for j in &mut layout.junctions {
            rename(&mut j.id, &self.junctions);
            if let Some(v) = &mut j.context.span {
                rename(&mut v.main_road, &self.roads)
            }
            for path in &mut j.context.paths {
                for road in [
                    &mut path.start.road,
                    &mut path.end.road,
                    &mut path.crossing_road,
                ] {
                    rename(road, &self.roads);
                }
            }
            for road in j.context.priorities.iter_mut().flatten() {
                rename(road, &self.roads);
            }
            let connections = numeric(j.connections.iter().map(|c| c.id.as_str()));
            for c in &mut j.connections {
                rename(&mut c.id, &connections);
                rename(&mut c.incoming_road, &self.roads);
                rename(&mut c.connecting_road, &self.roads);
            }
        }
    }
}

fn endpoint(r: &RoadSpec, at: ContactPoint, id: i32) -> Option<&LaneSpec> {
    let section = match at {
        ContactPoint::Start => r.lane_sections.first(),
        ContactPoint::End => r.lane_sections.last(),
    }?;
    section
        .left
        .iter()
        .chain(&section.right)
        .find(|l| l.id == id)
}

// Older maps also declare outgoing pavement as incoming junction movements.
// Keep the physical lane predecessor/successor. Never remove a unique link,
// a vehicle path or an edge used only by the junction connectivity record.
pub(super) fn normalize_pavement(layout: &mut RoadLayout) -> usize {
    let roads: BTreeMap<_, _> = layout.roads.iter().map(|r| (&r.id, r)).collect();
    let mut omitted = 0;
    for c in layout
        .junctions
        .iter_mut()
        .filter(|j| !j.direct)
        .flat_map(|j| &mut j.connections)
    {
        let incoming = roads[&c.incoming_road];
        let via = roads[&c.connecting_road];
        let start = c.contact_point == ContactPoint::Start;
        let Some(back) = (if start {
            &via.predecessor
        } else {
            &via.successor
        }) else {
            continue;
        };
        if back.element_type != LinkElementType::Road || back.element_id != incoming.id {
            continue;
        }
        let Some(at) = back.contact_point else {
            continue;
        };
        c.lane_links.retain(|link| {
            let (Some(from), Some(to)) = (
                endpoint(incoming, at, link.from),
                endpoint(via, c.contact_point, link.to),
            ) else {
                return true;
            };
            let physical = if start {
                &to.predecessors.permanent
            } else {
                &to.successors.permanent
            };
            let inbound = (from.bidirectional()
                || from.forward(incoming) == (at == ContactPoint::End))
                && (to.bidirectional() || to.forward(via) == start);
            let redundant = !inbound
                && physical.contains(&link.from)
                && from.lane_type == to.lane_type
                && matches!(to.lane_type.as_str(), "sidewalk" | "shoulder");
            omitted += usize::from(redundant);
            !redundant
        });
    }
    omitted
}

// Both directions of a contact at zero width belong to the extension,
// including the link on the adjacent, full-width road.
pub(super) struct TransitionTips<'a>(BTreeSet<(&'a str, bool, i32)>);
impl<'a> TransitionTips<'a> {
    pub fn new(layout: &'a RoadLayout) -> Self {
        let mut tips = BTreeSet::new();
        for road in &layout.roads {
            for section in &road.lane_sections {
                for lane in section.left.iter().chain(&section.right) {
                    if let Some(t) = lane.taper {
                        tips.insert((road.id.as_str(), t.tip == 0., lane.id));
                    }
                }
            }
        }
        Self(tips)
    }
    pub fn touches(&self, target: Option<&RoadLinkTarget>, links: &LaneLinks) -> bool {
        let Some(RoadLinkTarget {
            element_type: LinkElementType::Road,
            element_id,
            contact_point: Some(at),
        }) = target
        else {
            return false;
        };
        links.permanent.iter().any(|id| {
            self.0
                .contains(&(element_id.as_str(), *at == ContactPoint::Start, *id))
        })
    }
}
