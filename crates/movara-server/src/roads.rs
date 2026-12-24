//! Road transactions compile a candidate before publishing geometry and metadata together.
use crate::{
    ApiError, Host, ProjectInfo,
    project::{Project, empty_view},
};
use axum::{
    Json,
    extract::{Path, Query, State},
};
use movara_core::{
    RoadNetwork, Vec3,
    road_layout::{LaneSpec, RoadSpeed},
};
use movara_scene::{
    AuthoredRoad, JunctionControl, JunctionGeometry, LayoutEdit, ProfileGuide, ProjectAction,
    RoadProject, SceneBuild, TaperProfile, TaperReview, TurnAdjustment, XodrExport,
    model::RoadTangent,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
enum RoadAxis {
    Reference,
    Path,
    Line,
    Arc,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoadSummary {
    id: String,
    name: String,
    length: f64,
    path: Vec<Vec3>,
    axis: RoadAxis,
    controls: Vec<[f64; 2]>,
    offsets: Vec<[f64; 2]>,
    radii: Vec<Option<f64>>,
    tangents: Vec<Option<RoadTangent>>,
    left: usize,
    right: usize,
    lanes: Vec<i32>,
    lane_profiles: Vec<LaneProfile>,
    width_spans: Vec<[f64; 2]>,
    markings: Vec<BoundaryMark>,
    width: f64,
    sidewalks: [bool; 2],
    cycleways: [Option<f64>; 2],
    median_guardrail: bool,
    bike_guardrail: bool,
    crossing: bool,
    speed_boards: Vec<movara_scene::model::SpeedBoard>,
    stencils: Vec<movara_scene::model::LaneStencil>,
    ramp_available: bool,
    crossing_width: Option<f64>,
    crossings: Vec<[f64; 2]>,
    walk_widths: [f64; 2],
    profile: Option<ProfileGuide>,
    speed_mps: Option<f64>,
    imported: bool,
    read_only: bool,
    roundabout: bool,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct BoundaryMark {
    lane: i32,
    start: f64,
    end: f64,
    pattern: String,
    color: String,
    width: f64,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct LaneProfile {
    lane: i32,
    widths: Vec<[f64; 2]>,
    speeds: Vec<movara_core::road_layout::LaneSpeed>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct LaneContact {
    station: f64,
    road: String,
    visit: usize,
    lane: i32,
    incoming: bool,
    point: Vec3,
    heading: f64,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct TurnOption {
    source_key: movara_core::LaneKey,
    permitted: bool,
    target_visit: usize,
    manual: bool,
    #[serde(skip)]
    via: Option<usize>,
    /// Indices into this junction's ordered movements.
    conflicts: Vec<usize>,
    id: String,
    from: String,
    visit: usize,
    lane: i32,
    to: String,
    target: i32,
    allowed: bool,
    path: Vec<Vec3>,
    approach: Option<movara_core::ApproachDirection>,
    group: Option<movara_core::SignalGroup>,
    left_only: bool,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct JunctionSummary {
    id: String,
    index: u64,
    center: Vec3,
    control: Option<JunctionControl>,
    geometry: Option<JunctionGeometry>,
    layouts: Vec<movara_scene::ApproachLayout>,
    curves: Vec<movara_scene::MovementCurve>,
    signalized: bool,
    read_only: bool,
    approaches: Vec<String>,
    turns: usize,
    prohibited: usize,
    contacts: Vec<LaneContact>,
    movements: Vec<TurnOption>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoadIssue {
    road: Option<String>,
    junction: Option<String>,
    message: String,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoadState {
    next_road_id: Option<String>,
    pub editable: bool,
    pub revision: u64,
    can_undo: bool,
    can_redo: bool,
    roads: Vec<RoadSummary>,
    junctions: Vec<JunctionSummary>,
    warnings: Vec<RoadIssue>,
}
impl RoadSummary {
    fn new(r: &AuthoredRoad, b: &SceneBuild) -> Result<Self, ApiError> {
        let at = |s: f64| {
            r.eval_reference_line(s)
                .map(|p| p.position)
                .map_err(ApiError::invalid)
        };
        let n = (r.length / 2.).ceil().clamp(1., 8192.) as usize;
        let path = (0..=n)
            .map(|i| at(r.length * (i as f64 / n as f64)))
            .collect::<Result<Vec<_>, _>>()?;
        let imported = !r.auto_junctions;
        // Retain the initial line/arc and every tangent extension as distinct handles.
        // A three-point arc is not a filleted polyline.
        let (axis, controls) = if r.roundabout || r.junction_id.is_some() {
            (RoadAxis::Path, vec![])
        } else if imported {
            (
                RoadAxis::Reference,
                r.reference_controls
                    .iter()
                    .map(|c| at(c.s).map(|p| [p.x, p.y]))
                    .collect::<Result<_, _>>()?,
            )
        } else if r.control_points.is_empty() {
            let mut points = vec![[path[0].x, path[0].y]];
            let first = &r.geometries[0];
            let axis = if matches!(first.kind, movara_core::PlanGeometryKind::Arc { .. }) {
                let mid = at(first.length / 2.)?;
                points.push([mid.x, mid.y]);
                RoadAxis::Arc
            } else {
                RoadAxis::Line
            };
            for g in &r.geometries {
                let end = at(g.s + g.length)?;
                points.push([end.x, end.y]);
            }
            (axis, points)
        } else {
            (RoadAxis::Path, r.control_points.clone())
        };
        let section = r
            .lane_sections
            .first()
            .ok_or_else(|| ApiError::invalid("Missing lane section"))?;
        let motor: Vec<_> = section
            .left
            .iter()
            .chain(&section.right)
            .filter(|l| LaneSpec::is_motor_lane_type(&l.lane_type))
            .collect();
        let left = motor.iter().filter(|l| l.id > 0).count();
        // The road-level readout must not pick up a local lane override.
        let speed_mps = r.types.first().and_then(|t| match t.speed {
            Some(RoadSpeed::LimitMps(v)) => Some(v),
            _ => None,
        });
        Ok(Self {
            id: r.id.clone(),
            name: r.name.clone(),
            length: r.length,
            path,
            axis,
            controls,
            offsets: r.reference_controls.iter().map(|c| [c.dx, c.dy]).collect(),
            radii: r.corner_radii.clone(),
            tangents: r.tangents.clone(),
            left,
            right: motor.len() - left,
            markings: section
                .center
                .iter()
                .chain(section.left.iter())
                .chain(section.right.iter())
                .filter(|l| !imported && (l.id == 0 || l.lane_type == "driving"))
                .flat_map(|l| {
                    l.road_marks
                        .iter()
                        .enumerate()
                        .map(move |(i, m)| BoundaryMark {
                            lane: l.id,
                            start: m.s_offset,
                            end: l
                                .road_marks
                                .get(i + 1)
                                .map_or(r.length, |next| next.s_offset),
                            pattern: m.kind.clone(),
                            color: m.color.clone(),
                            width: m.width,
                        })
                })
                .collect(),
            width_spans: b
                .spans
                .values()
                .filter(|sp| !sp.bend && sp.road == r.id)
                .map(|sp| [sp.start, sp.end])
                .collect(),
            lane_profiles: motor
                .iter()
                .filter(|l| !imported && l.lane_type == "driving")
                .map(|l| LaneProfile {
                    lane: l.id,
                    widths: l.widths.iter().map(|p| [p.s0, p.a]).collect(),
                    speeds: l.speeds.clone(),
                })
                .collect(),
            lanes: motor
                .iter()
                .filter(|l| l.lane_type == "driving")
                .map(|l| l.id)
                .collect(),
            width: motor
                .iter()
                .find_map(|l| l.widths.first().map(|w| w.a))
                .unwrap_or_default(),
            sidewalks: [&section.left, &section.right]
                .map(|ls| ls.iter().any(|l| l.lane_type == "sidewalk")),
            cycleways: [&section.left, &section.right].map(|side| {
                side.iter()
                    .find(|l| l.lane_type == "biking")
                    .and_then(|l| l.widths.first())
                    .map(|w| w.a)
            }),
            median_guardrail: r.median_guardrail,
            bike_guardrail: r.bike_guardrail,
            crossing: r.junction_crosswalk_width.is_some(),
            speed_boards: r.speed_boards(),
            stencils: r.stencils.clone(),
            ramp_available: movara_scene::ramp_guide(r)
                .map_err(ApiError::invalid)?
                .is_some(),
            crossing_width: r.junction_crosswalk_width,
            crossings: if imported {
                vec![]
            } else {
                r.objects.iter().map(|w| [w.s, w.width]).collect()
            },
            walk_widths: [&section.left, &section.right].map(|ls| {
                ls.iter()
                    .find(|l| l.lane_type == "sidewalk")
                    .and_then(|l| l.widths.first())
                    .map_or(0., |w| w.a)
            }),
            profile: b.topology.profile_guide(r),
            speed_mps,
            imported,
            read_only: r.junction_id.is_some(),
            roundabout: r.roundabout,
        })
    }
}
impl RoadState {
    pub(crate) fn bind_conflicts(&mut self, map: &movara_core::CompiledMap) {
        for junction in &mut self.junctions {
            let indices: std::collections::HashMap<_, _> = junction
                .movements
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.via.map(|v| (v, i)))
                .collect();
            for m in &mut junction.movements {
                if let Some(via) = m.via {
                    m.conflicts = map
                        .conflict_graph()
                        .lane_conflicts(via)
                        .iter()
                        .filter_map(|c| indices.get(&c.other_lane).copied())
                        .collect();
                    m.conflicts.sort_unstable();
                    m.conflicts.dedup();
                }
            }
        }
    }

    pub fn package(net: &RoadNetwork) -> Self {
        Self {
            next_road_id: None,
            editable: false,
            revision: 0,
            can_undo: false,
            can_redo: false,
            roads: vec![],
            warnings: vec![],
            junctions: net
                .view
                .junction_centers
                .iter()
                .map(|(&index, &center)| JunctionSummary {
                    id: index.to_string(),
                    index,
                    center,
                    control: None,
                    geometry: None,
                    layouts: vec![],
                    curves: vec![],
                    signalized: net
                        .signalized_junctions
                        .iter()
                        .any(|s| s.junction_id == index),
                    read_only: true,
                    approaches: vec![],
                    turns: 0,
                    prohibited: 0,
                    contacts: vec![],
                    movements: vec![],
                })
                .collect(),
        }
    }
    pub fn from_build(p: &RoadProject, b: &SceneBuild) -> Result<Self, ApiError> {
        let roads: Vec<_> = p
            .layout()
            .roads
            .iter()
            .map(|r| RoadSummary::new(r, b))
            .collect::<Result<_, _>>()?;
        let mut warnings: Vec<_> = p
            .import_warnings()
            .iter()
            .map(|message| RoadIssue {
                road: None,
                junction: None,
                message: message.clone(),
            })
            .collect();
        let mut junctions = vec![];
        if let Some(net) = &b.network {
            let resolved = b.resolved(p).map_err(ApiError::internal)?;
            // The editor addresses an authored string ID; the view uses compiled numeric IDs.
            let by_road: BTreeMap<_, _> = resolved
                .roads
                .iter()
                .filter_map(|r| Some((&r.id, r.junction_id.as_ref()?)))
                .collect();
            let indices: BTreeMap<_, _> = net
                .view
                .road_surfaces
                .iter()
                .filter_map(|s| Some((*by_road.get(&s.key.road_id)?, s.junction_id?)))
                .collect();
            for j in &resolved.junctions {
                let id = &j.id;
                let Some(&index) = indices.get(id) else {
                    continue;
                };
                let Some(&center) = net.view.junction_centers.get(&index) else {
                    continue;
                };
                let links = b.topology.movements.get(id);
                let mut contacts = Vec::new();
                for arm in b.topology.arms.get(id).into_iter().flatten() {
                    for (incoming, indices) in [(true, &arm.incoming), (false, &arm.outgoing)] {
                        for &idx in indices {
                            let lane = &net.driving_lanes[idx];
                            let pos = if incoming {
                                lane.polyline.last()
                            } else {
                                lane.polyline.first()
                            };
                            if let Some(&point) = pos {
                                contacts.push(LaneContact {
                                    station: arm.station,
                                    heading: if incoming {
                                        lane.polyline.windows(2).next_back()
                                    } else {
                                        lane.polyline.windows(2).next()
                                    }
                                    .map_or(0., |pair| {
                                        (pair[1].y - pair[0].y).atan2(pair[1].x - pair[0].x)
                                    }),
                                    road: arm.key.road.clone(),
                                    visit: arm.key.visit,
                                    lane: lane.key.lane_id,
                                    incoming,
                                    point,
                                });
                            }
                        }
                    }
                }
                let mut approaches: Vec<_> = b
                    .topology
                    .arms
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(|a| a.key.road.clone())
                    .collect();
                approaches.sort();
                approaches.dedup();
                junctions.push(JunctionSummary {
                    id: id.clone(),
                    index,
                    center,
                    control: p.junction_control(id),
                    layouts: p.junction_approaches(id).to_vec(),
                    curves: p.junction_curves(id).to_vec(),
                    geometry: (!approaches.is_empty())
                        .then(|| p.junction_geometry(id).unwrap_or_default()),
                    signalized: net
                        .signalized_junctions
                        .iter()
                        .any(|s| s.junction_id == index),
                    read_only: approaches.is_empty(),
                    approaches,
                    turns: links.map_or(j.connections.len(), |ls| {
                        ls.iter().filter(|l| l.via.is_some()).count()
                    }),
                    contacts,
                    movements: links
                        .into_iter()
                        .flatten()
                        .map(|movement| {
                            let from = &net.driving_lanes[movement.from];
                            let to = &net.driving_lanes[movement.to];
                            let link = &movement.link;
                            let path = movement.via.map_or_else(
                                || {
                                    from.polyline
                                        .last()
                                        .into_iter()
                                        .chain(to.polyline.first())
                                        .copied()
                                        .collect()
                                },
                                |via| net.driving_lanes[via].polyline.clone(),
                            );
                            TurnOption {
                                source_key: from.key.clone(),
                                permitted: movement.via.is_some_and(|v| {
                                    from.permits("passengerCar", 0., from.length)
                                        .unwrap_or(false)
                                        && net.motor_successors(from).any(|i| i == v)
                                }),
                                id: movement.id.clone(),
                                target_visit: link.visits[1],
                                manual: movement.manual,
                                via: movement.via,
                                conflicts: vec![],
                                from: link.from.clone(),
                                visit: link.visits[0],
                                lane: link.lane,
                                to: link.to.clone(),
                                target: link.target,
                                allowed: movement.via.is_some(),
                                path,
                                approach: from.approach_direction,
                                group: from.signal_group,
                                left_only: from.left_turn_only,
                            }
                        })
                        .collect(),
                    prohibited: links.map_or(0, |ls| ls.iter().filter(|l| l.via.is_none()).count()),
                });
            }
            for change in &b.turn_adjustments {
                let junction = match change {
                    TurnAdjustment::RightTurnRestriction { junction, .. }
                    | TurnAdjustment::RestrictionRemapped { junction, .. }
                    | TurnAdjustment::AutomaticConnection { junction, .. } => junction,
                };
                if !warnings
                    .iter()
                    .any(|w| w.junction.as_ref() == Some(junction))
                {
                    warnings.push(RoadIssue {
                        junction: Some(junction.clone()),
                        road: None,
                        message: "Turn rules adjusted".into(),
                    });
                }
            }
            for lane in &net.driving_lanes {
                if roads.len() > 1
                    && lane.junction_id.is_none()
                    && lane.predecessors.is_empty()
                    && lane.successors.is_empty()
                {
                    let road = b.source_lane(&lane.key).road_id;
                    if !warnings.iter().any(|w| w.road.as_ref() == Some(&road)) {
                        warnings.push(RoadIssue {
                            road: Some(road),
                            junction: None,
                            message: "Isolated lane".into(),
                        });
                    }
                }
            }
        }
        Ok(Self {
            editable: true,
            revision: p.base().revision,
            next_road_id: p.next_road_id(),
            can_undo: p.can_undo(),
            can_redo: p.can_redo(),
            roads,
            junctions,
            warnings,
        })
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadEdits {
    edits: Vec<LayoutEdit>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    revision: Option<u64>,
    #[serde(default)]
    preview: bool,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadHistory {
    redo: bool,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    revision: Option<u64>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoadUpdate {
    info: ProjectInfo,
    state: Arc<RoadState>,
}

pub(crate) async fn state(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<Arc<RoadState>>, ApiError> {
    Ok(Json(host.project(id).await?.read().await.state.clone()))
}
#[derive(Deserialize)]
pub(crate) struct TaperQuery {
    design_kmh: u16,
    revision: Option<u64>,
}

pub(crate) async fn tapers(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Query(query): Query<TaperQuery>,
) -> Result<Json<Vec<TaperReview>>, ApiError> {
    let project = host.project(id).await?;
    let p = project.read().await;
    check_revision(&p, query.revision)?;
    let doc = p.source()?;
    let mut checks = vec![];
    for road in &doc.layout().roads {
        if road
            .lane_sections
            .iter()
            .any(|s| s.left.iter().chain(&s.right).any(|l| !l.tapers.is_empty()))
        {
            checks.extend(
                doc.review_tapers(&road.id, TaperProfile::Wuhan2024, query.design_kmh)
                    .map_err(ApiError::invalid)?,
            );
        }
    }
    Ok(Json(checks))
}
pub(crate) async fn lanes(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadEdits>,
) -> Result<Json<Vec<movara_scene::LaneReview>>, ApiError> {
    let project = host.project(id).await?;
    let doc = candidate(&*project.read().await, req.revision)?;
    tokio::task::spawn_blocking(move || {
        doc.review_lanes(doc.base(), req.edits)
            .map(Json)
            .map_err(ApiError::invalid)
    })
    .await
    .map_err(ApiError::internal)?
}
fn candidate(p: &Project, revision: Option<u64>) -> Result<Box<RoadProject>, ApiError> {
    check_revision(p, revision)?;
    Ok(Box::new(p.source()?.clone()))
}
fn check_revision(p: &Project, revision: Option<u64>) -> Result<(), ApiError> {
    if revision.is_some_and(|r| r != p.info.revision) {
        return Err(ApiError::conflict(
            "Road revision changed. Refresh before editing.",
        ));
    }
    Ok(())
}
async fn commit(
    host: Host,
    id: Uuid,
    revision: Option<u64>,
    action: ProjectAction,
) -> Result<Json<RoadUpdate>, ApiError> {
    let project = host.project(id).await?;
    let (mut doc, version, traffic_revision) = {
        let guard = project.read().await;
        (
            candidate(&guard, revision)?,
            guard.version(),
            guard.traffic_revision,
        )
    };
    let next = tokio::task::spawn_blocking(move || {
        let build = doc
            .transact_build(doc.base(), action)
            .map_err(ApiError::invalid)?;
        let mut next = Project::publish(id, doc, build)?;
        next.traffic_revision = traffic_revision;
        let map = next.map.clone();
        if crate::traffic::repair(map.as_ref(), next.traffic_mut())? {
            next.traffic_revision += 1;
            Arc::get_mut(&mut next.state)
                .ok_or_else(|| ApiError::internal("Road state was shared before publication"))?
                .warnings
                .push(RoadIssue {
                    road: None,
                    junction: None,
                    message: "Invalid traffic references removed".into(),
                });
        }
        Ok::<_, ApiError>(next)
    })
    .await
    .map_err(ApiError::internal)??;
    let mut guard = project.write().await;
    guard.check_version(version)?;
    let result = RoadUpdate {
        info: next.info.clone(),
        state: next.state.clone(),
    };
    let previous = std::mem::replace(&mut *guard, next);
    drop(guard);
    drop(previous);
    host.workspace
        .publish(crate::workspace::WorkspaceEvent::ProjectUpdated {
            project_id: id,
            revision: result.info.revision,
        });
    Ok(Json(result))
}
pub(crate) async fn edits(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadEdits>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let action = ProjectAction::Apply(req.edits);
    if !req.preview {
        return Ok(commit(host, id, req.revision, action)
            .await?
            .into_response());
    }
    let project = host.project(id).await?;
    let mut doc = candidate(&*project.read().await, req.revision)?;
    tokio::task::spawn_blocking(move || {
        let net = doc
            .transact(doc.base(), action)
            .map_err(ApiError::invalid)?;
        Ok(Json(
            net.as_ref()
                .map(|n| &n.view)
                .unwrap_or_else(|| empty_view()),
        )
        .into_response())
    })
    .await
    .map_err(ApiError::internal)?
}
pub(crate) async fn history(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadHistory>,
) -> Result<Json<RoadUpdate>, ApiError> {
    commit(
        host,
        id,
        req.revision,
        if req.redo {
            ProjectAction::Redo
        } else {
            ProjectAction::Undo
        },
    )
    .await
}
pub(crate) async fn document(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let p = host.project(id).await?;
    let doc = p.read().await.source()?.clone();
    tokio::task::spawn_blocking(move || Ok(Json(doc).into_response()))
        .await
        .map_err(ApiError::internal)?
}
pub(crate) async fn xodr(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<XodrExport>, ApiError> {
    let p = host.project(id).await?;
    let doc = p.read().await.source()?.clone();
    tokio::task::spawn_blocking(move || doc.export_xodr().map(Json).map_err(ApiError::invalid))
        .await
        .map_err(ApiError::internal)?
}
