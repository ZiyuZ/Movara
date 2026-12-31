//! Generated junction markings belong to the connecting lanes. The same
//! geometry therefore survives editing, grade changes and OpenDRIVE exchange.
use super::{AuthoredRoad, lane, section};
use movara_core::road_layout::{RoadMarkLine, RoadMarkSpec};

// GB 5768.3-2009 §4.7. Keep complete 2 m strokes with 2 m gaps and leave
// the ends clear of the crosswalks and the throat of the receiving street.
const DASH: f64 = 2.;
const WIDTH: f64 = 0.15;

fn broken(length: f64, color: &str) -> Vec<RoadMarkSpec> {
    let period = 2. * DASH;
    let count = ((length - 6. + DASH) / period).floor();
    let inset = (length - (count * period - DASH)) * 0.5;
    let blank = |s| {
        let mut mark = lane(-1, true).road_marks.remove(0);
        mark.s_offset = s;
        mark.kind = "none".into();
        mark
    };
    let mut guide = blank(inset);
    guide.kind = "broken".into();
    guide.color = color.into();
    guide.type_name = Some("junction guide".into());
    guide.type_width = Some(WIDTH);
    guide.width = WIDTH;
    guide.lines.push(RoadMarkLine {
        explicit: false,
        length: DASH,
        space: DASH,
        t_offset: 0.,
        s_offset: 0.,
        width: WIDTH,
        color: color.into(),
        rule: "none".into(),
    });
    vec![blank(0.), guide, blank(length - inset)]
}

pub(super) fn edge(road: &mut AuthoredRoad, inner: bool, color: &str) {
    let marks = broken(road.length, color);
    let section = &mut road.lane_sections[0];
    if inner {
        section
            .center
            .get_or_insert_with(|| lane(0, true))
            .road_marks = marks;
    } else {
        section.right[0].road_marks = marks;
    }
}

pub(super) fn waiting_area(
    road: &mut AuthoredRoad,
    end: f64,
    outer: bool,
) -> Result<(), movara_core::CoreError> {
    use movara_core::road_layout::{PavementKind, RoadObjectSpec};
    let width = road.eval_lane_center(0, -1, end)?.width;
    for (kind, name, s, hdg, length, w) in [
        (
            PavementKind::StopLine,
            movara_core::road_layout::LEFT_WAIT_LINE,
            end,
            std::f64::consts::FRAC_PI_2,
            width,
            0.4,
        ),
        (
            PavementKind::ArrowLeft,
            "Direction arrow",
            end - 4.,
            0.,
            4.,
            1.,
        ),
    ] {
        road.spec.objects.push(RoadObjectSpec {
            id: format!("{}:{name}", road.spec.id),
            name: name.into(),
            object_type: "roadMark".into(),
            pavement: Some(kind),
            s,
            t: 0.,
            hdg,
            length,
            width: w,
            height: 0.,
            z_offset: 0.,
            temporary: false,
            invalidated: false,
            radius: None,
            crossing_owner: None,
            outlines: vec![],
            details: Default::default(),
        });
    }
    let section = &mut road.lane_sections[0];
    // Every bay has a short left boundary. Only the far right edge
    // continues beyond the second stop bar into the receiving road.
    section
        .center
        .get_or_insert_with(|| lane(0, true))
        .road_marks = broken(end, "white");
    if outer {
        edge(road, false, "white");
    }
    Ok(())
}

fn signal(from: &AuthoredRoad, source: i32) -> bool {
    let facing = if source < 0 { "+" } else { "-" };
    from.signals
        .iter()
        .any(|s| s.dynamic && s.orientation == facing)
}

pub(super) fn cycle_divider(link: &mut AuthoredRoad, width: f64) {
    let mut marks = broken(link.length, "white");
    let line = &mut marks[1].lines[0];
    line.t_offset = width * 0.5;
    line.length = 1.;
    line.space = 1.;
    line.width = 0.1;
    link.lane_sections[0].right[0].road_marks = marks;
}

pub(super) fn bicycle(from: &AuthoredRoad, source: i32, link: &mut AuthoredRoad) {
    if signal(from, source) && link.length >= 21. {
        edge(link, true, "white");
        edge(link, false, "white");
    }
}

/// Each turning fan has a single guide at the median, and one white
/// divider per pair of adjacent lanes that turn into adjacent exits.
/// Do not draw across a fan where a single lane offers multiple choices.
#[derive(Default)]
pub(super) struct Turns {
    pairs: std::collections::BTreeSet<(usize, i32, i32)>,
}

impl Turns {
    pub(super) fn add(
        &mut self,
        from: &AuthoredRoad,
        to: &AuthoredRoad,
        exit: usize,
        src: i32,
        dst: i32,
        link: &mut AuthoredRoad,
    ) {
        if !signal(from, src) || link.length < 18. {
            return;
        }
        let (i, j) = (src.abs(), dst.abs());
        self.pairs.insert((exit, i, j));
        if i == 1
            && j == 1
            && !section::counts(from).contains(&0)
            && !section::counts(to).contains(&0)
        {
            edge(link, true, "yellow");
        } else if self.pairs.contains(&(exit, i - 1, j - 1))
            && !self.pairs.contains(&(exit, i - 1, j))
            && !self.pairs.contains(&(exit, i, j - 1))
        {
            edge(link, true, "white");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::roads::{JunctionIds, resolve};
    use crate::model::{JunctionControl, JunctionSettings, ProjectLayout};

    #[test]
    fn clipping_keeps_partial_strokes_and_never_creates_paint_inside_a_gap() {
        let marks = broken(28., "white");
        let start = marks[1].s_offset;
        let part = RoadMarkSpec::clip_profile(&marks, start + 1., start + 9.);
        let lines = &part[0].lines;
        assert_eq!(lines.len(), 2);
        assert!(!lines[0].explicit);
        assert_eq!(
            (lines[0].s_offset, lines[0].length, lines[0].space),
            (3., 2., 2.)
        );
        assert!(lines[1].explicit);
        assert_eq!((lines[1].s_offset, lines[1].length), (0., 1.));
        let gap = RoadMarkSpec::clip_profile(&part, 1., 2.);
        assert_eq!(gap[0].kind, "none");
        assert!(gap[0].lines.is_empty() && gap[0].type_name.is_none());
        let tail = RoadMarkSpec::clip_profile(&part, 0.5, 1.5);
        assert_eq!(tail[0].lines.len(), 1);
        assert_eq!(tail[0].lines[0].length, 0.5);
        assert!(tail[0].type_width.is_none());
    }

    #[test]
    fn signalized_turns_and_cycle_tracks_carry_clipped_guides_on_their_actual_edges() {
        let mut roads = vec![
            crate::straight_road(1, [-125., 0.], [125., 0.], true).unwrap(),
            crate::straight_road(2, [0., -125.], [0., 125.], true).unwrap(),
        ];
        for road in &mut roads {
            let section = &mut road.lane_sections[0];
            for (sign, side) in [(1, &mut section.left), (-1, &mut section.right)] {
                let mut cycle = lane(sign * 4, true);
                cycle.lane_type = "biking".into();
                cycle.widths[0].a = 2.6;
                side[1].id = sign * 5;
                side.insert(1, lane(sign * 2, false));
                side.insert(2, lane(sign * 3, true));
                side.insert(3, cycle);
            }
        }
        let layout = ProjectLayout {
            name: "Guides".into(),
            roads,
            ..Default::default()
        };
        let mut ids = JunctionIds::default();
        ids.refresh(&layout, false).unwrap();
        let junction = resolve(&layout, &Default::default(), &ids).unwrap();
        movara_core::RoadNetwork::from_layout(&junction, 0.5).unwrap();
        let mut colors = [0; 2];
        for r in &junction.roads {
            if r.junction_id.is_none() {
                continue;
            }
            let section = &r.lane_sections[0];
            for edge in section.center.iter().chain(&section.right) {
                let marks = &edge.road_marks;
                if !marks
                    .iter()
                    .any(|m| m.type_name.as_deref() == Some("junction guide"))
                {
                    continue;
                }
                assert_eq!(marks.len(), 3);
                assert_eq!(marks[0].kind, "none");
                assert_eq!(marks[2].kind, "none");
                assert!(
                    marks[1].s_offset >= 3. - 1e-6 && r.length - marks[2].s_offset >= 3. - 1e-6
                );
                assert_eq!(marks[1].lines[0].space, 2.);
                assert_eq!(marks[1].lines[0].length, 2.);
                assert_eq!(marks[1].width, 0.15);
                if section.right[0].lane_type == "biking" {
                    assert_eq!(marks[1].color, "white");
                    colors[0] += 1;
                } else if marks[1].color == "yellow" {
                    assert_eq!(edge.id, 0);
                    colors[1] += 1;
                }
            }
        }
        assert_eq!(colors, [8, 4]);
        let junction = resolve(
            &layout,
            &[(
                junction.junctions[0].id.clone(),
                JunctionSettings {
                    control: Some(JunctionControl::Uncontrolled),
                    ..Default::default()
                },
            )]
            .into(),
            &ids,
        )
        .unwrap();
        for r in junction.roads.iter().filter(|r| r.junction_id.is_some()) {
            let section = &r.lane_sections[0];
            for edge in section.center.iter().chain(&section.right) {
                assert!(
                    edge.road_marks
                        .iter()
                        .all(|m| m.type_name.as_deref() != Some("junction guide"))
                );
            }
        }
    }
}
