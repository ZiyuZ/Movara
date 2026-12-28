use super::*;
use movara_core::{
    CyclingPolicy, EnvironmentState, JunctionTiming, LaneKey, SignalStage, TrafficModelPreset,
    simulation::RoutePolicy,
};
use movara_scene::{PlannedFlow, TrafficPlan, TrafficPlanSet};

#[derive(clap::Subcommand)]
pub enum Traffic {
    Get,
    Put {
        #[arg(long)]
        file: PathBuf,
    },
    PlanAdd {
        name: String,
    },
    PlanCopy {
        index: usize,
        name: String,
    },
    PlanDelete {
        index: usize,
    },
    FlowAdd {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long, allow_hyphen_values = true)]
        from: String,
        #[arg(long, allow_hyphen_values = true)]
        to: String,
        #[arg(long)]
        rate: u32,
        #[arg(long, default_value = "fixed")]
        policy: String,
        #[arg(long, default_value_t = 0)]
        start_s: u32,
        #[arg(long)]
        count: Option<std::num::NonZeroU32>,
        #[arg(long)]
        keep: bool,
        #[arg(long, default_value = "")]
        name: String,
    },
    FlowClear {
        #[arg(long, default_value = "0")]
        plan: usize,
    },
    Model {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long)]
        preset: String,
        #[arg(long)]
        convert_fixed: bool,
    },
    Weather {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long)]
        preset: String,
        #[arg(long, allow_hyphen_values = true)]
        sun_elevation: Option<f64>,
    },
    Timing {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long)]
        junction: String,
        #[arg(long, allow_hyphen_values = true)]
        green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        south_green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        west_green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        ns_left_green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        ew_left_green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        min_green: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        yellow: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        all_red: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        offset: Option<f64>,
        #[arg(long)]
        right_on_red: Option<bool>,
        #[arg(long)]
        phasing: Option<String>,
        #[arg(long)]
        stages_file: Option<PathBuf>,
    },
    Cycling {
        #[arg(long, default_value = "0")]
        plan: usize,
        /// Preset: single-file, urban, or peak
        #[arg(long)]
        preset: Option<String>,
        #[arg(long)]
        count: Option<usize>,
        #[arg(long, allow_hyphen_values = true)]
        speed_scale: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        gap_scale: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        lateral_freedom: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        overtaking: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        filtering: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        companionship: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        borrowing: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        sidewalk: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        sidewalk_reverse: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        red_gap: Option<f64>,
    },
    SignalCycle {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long)]
        junction: String,
        #[arg(long)]
        timing_file: Option<PathBuf>,
    },
    ReviewSignals {
        #[arg(long, default_value = "0")]
        plan: usize,
        #[arg(long)]
        junction: String,
        #[arg(long)]
        timing_file: Option<PathBuf>,
    },
    Preview {
        #[arg(long, allow_hyphen_values = true)]
        from: String,
        #[arg(long, allow_hyphen_values = true)]
        to: String,
    },
    WalkPreview {
        #[arg(long)]
        json: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Undo,
    Redo,
}

pub fn weather(preset: &str, sun: Option<f64>) -> Result<EnvironmentState> {
    let mut env = match preset {
        "clear" => EnvironmentState::clear(),
        "rain" => EnvironmentState::rain(),
        "snow" => EnvironmentState::snow(),
        "fog" => EnvironmentState::fog(),
        "night" => EnvironmentState::night(),
        _ => return Err("Choose clear, rain, snow, fog or night".into()),
    };
    if let Some(angle) = sun {
        env.sun_elevation_deg = angle;
    }
    env.validate()?;
    Ok(env)
}

fn cycling_preset(name: &str) -> Result<CyclingPolicy> {
    match name {
        "single-file" => Ok(CyclingPolicy {
            lateral_freedom: 0.,
            overtaking: 0.,
            filtering: 0.,
            companionship: 0.,
            borrowing: 0.,
            sidewalk: 0.,
            sidewalk_reverse: 0.,
            red_gap_fraction: 0.,
            ..Default::default()
        }),
        "urban" => Ok(CyclingPolicy::default()),
        "peak" => Ok(CyclingPolicy {
            shared: 0.25,
            electric: 0.45,
            delivery: 0.18,
            speed_scale: 1.08,
            variation: 0.72,
            gap_scale: 0.85,
            lateral_freedom: 1.0,
            overtaking: 0.9,
            filtering: 0.92,
            companionship: 0.38,
            borrowing: 0.82,
            sidewalk: 0.18,
            sidewalk_reverse: 0.06,
            red_gap_fraction: 0.12,
        }),
        _ => Err("Choose single-file, urban, or peak".into()),
    }
}

fn lane(state: &V, group: &str, s: &str) -> Result<LaneKey> {
    let keys: Vec<LaneKey> = serde_json::from_value(V::Array(
        state[group]
            .as_array()
            .ok_or("Missing endpoints")?
            .iter()
            .map(|v| v["key"].clone())
            .collect(),
    ))?;
    let mut found = keys.into_iter().filter(|k| {
        let suffix = if k.opposite { ":opposite" } else { "" };
        s == format!("{}:{}{}", k.road_id, k.lane_id, suffix)
            || s == format!("{}:{}:{}{}", k.road_id, k.section_index, k.lane_id, suffix)
    });
    let key = found
        .next()
        .ok_or_else(|| format!("No {s} in {group}. See traffic get"))?;
    if found.next().is_some() {
        return Err("Ambiguous lane, use road:section:lane".into());
    }
    Ok(key)
}

fn resolve_timing(
    state: &V,
    plans: &[TrafficPlan],
    plan: usize,
    junction: &str,
    timing_file: Option<PathBuf>,
) -> Result<V> {
    if let Some(file) = timing_file {
        return payload(None, Some(file));
    }
    let p = plans
        .get(plan)
        .ok_or_else(|| format!("Unknown plan index {plan}"))?;
    if let Some(t) = p.timings.get(junction) {
        return Ok(serde_json::to_value(t)?);
    }
    Ok(state["timings"]
        .get(junction)
        .unwrap_or(&state["default_timing"])
        .clone())
}

impl Traffic {
    pub async fn run(self, api: &Api) -> Result<V> {
        let path = api.project().await?;
        let url = format!("{path}/traffic-plans");
        let state = api.get(&url).await?;
        let mut version = state["version"].clone();
        if let Some(v) = &api.opt.version {
            if let Ok(n) = v.parse::<u64>() {
                version["traffic_revision"] = n.into()
            } else {
                version = serde_json::from_str(v)?
            }
        }
        if let Some(r) = api.opt.revision {
            version["revision"] = r.into()
        }
        let mut set: TrafficPlanSet = serde_json::from_value(state["plans"].clone())?;
        let plans = &mut set.plans;
        let plan_mut = |i: usize| format!("Unknown plan index {i}");
        match self {
            Self::Get => return Ok(state),
            Self::Put { file } => {
                let raw = payload(None, Some(file))?;
                set = serde_json::from_value(if raw["plans"].is_object() {
                    raw["plans"].clone()
                } else {
                    raw
                })?;
            }
            Self::SignalCycle {
                plan,
                junction,
                timing_file,
            } => {
                let body = resolve_timing(&state, plans, plan, &junction, timing_file)?;
                return api
                    .post(&format!("{path}/signal-cycle/{junction}"), body)
                    .await;
            }
            Self::ReviewSignals {
                plan,
                junction,
                timing_file,
            } => {
                let body = resolve_timing(&state, plans, plan, &junction, timing_file)?;
                return api
                    .post(&format!("{path}/review/signals/{junction}"), body)
                    .await;
            }
            Self::Preview { from, to } => {
                return api
                    .post(
                        &format!("{path}/route-preview"),
                        json!({"entry":lane(&state,"entries",&from)?,"exit":lane(&state,"exits",&to)?}),
                    )
                    .await;
            }
            Self::WalkPreview { json, file } => {
                return api
                    .post(&format!("{path}/walk-preview"), payload(json, file)?)
                    .await;
            }
            Self::Undo | Self::Redo => {
                return api
                    .post(
                        &format!("{url}/history"),
                        json!({"version":version,"redo":matches!(self,Self::Redo)}),
                    )
                    .await;
            }
            Self::PlanAdd { name } => {
                set.active = plans.len();
                plans.push(TrafficPlan {
                    name,
                    ..Default::default()
                })
            }
            Self::PlanCopy { index, name } => {
                let mut copy = plans.get(index).ok_or_else(|| plan_mut(index))?.clone();
                copy.name = name;
                set.active = plans.len();
                plans.push(copy)
            }
            Self::PlanDelete { index } => {
                if index >= plans.len() {
                    return Err(plan_mut(index).into());
                }
                if plans.len() == 1 {
                    return Err("Keep one traffic plan".into());
                }
                plans.remove(index);
                if set.active > index || set.active == plans.len() {
                    set.active -= 1
                }
            }
            Self::FlowAdd {
                plan,
                from,
                to,
                rate,
                policy,
                start_s,
                count,
                keep,
                name,
            } => {
                let policy = match policy.as_str() {
                    "fixed" => RoutePolicy::Fixed,
                    "dynamic" | "adaptive" => RoutePolicy::Adaptive,
                    "adaptive_road" => RoutePolicy::AdaptiveRoad,
                    _ => return Err("Choose fixed, dynamic or adaptive_road".into()),
                };
                plans
                    .get_mut(plan)
                    .ok_or_else(|| plan_mut(plan))?
                    .flows
                    .push(PlannedFlow {
                        model: None,
                        headsign: None,
                        stops: None,
                        entry: lane(&state, "entries", &from)?,
                        exit: lane(&state, "exits", &to)?,
                        policy,
                        rate,
                        start_s,
                        count,
                        generated: false,
                        keep,
                        name,
                    })
            }
            Self::FlowClear { plan } => plans
                .get_mut(plan)
                .ok_or_else(|| plan_mut(plan))?
                .flows
                .clear(),
            Self::Weather {
                plan,
                preset,
                sun_elevation,
            } => {
                plans
                    .get_mut(plan)
                    .ok_or_else(|| plan_mut(plan))?
                    .environment = weather(&preset, sun_elevation)?
            }
            Self::Model {
                plan,
                preset,
                convert_fixed,
            } => {
                let p = plans.get_mut(plan).ok_or_else(|| plan_mut(plan))?;
                p.model = match preset.as_str() {
                    "native" => TrafficModelPreset::MovaraNative,
                    "idm" => TrafficModelPreset::IdmStandard,
                    "idm-cautious" => TrafficModelPreset::IdmCautious,
                    "idm-aggressive" => TrafficModelPreset::IdmAggressive,
                    "krauss" => TrafficModelPreset::Krauss,
                    "gipps" => TrafficModelPreset::Gipps,
                    "carla-tm" => {
                        for f in &mut p.flows {
                            if f.policy != RoutePolicy::Fixed && !convert_fixed {
                                return Err(
                                    "CARLA TM requires --convert-fixed for dynamic flows".into()
                                );
                            }
                            f.policy = RoutePolicy::Fixed;
                        }
                        TrafficModelPreset::CarlaTm
                    }
                    _ => {
                        return Err(
                            "Unknown traffic model (native, idm, idm-cautious, idm-aggressive, krauss, gipps, carla-tm)".into(),
                        );
                    }
                }
            }
            Self::Timing {
                plan,
                junction,
                green,
                south_green,
                west_green,
                ns_left_green,
                ew_left_green,
                min_green,
                yellow,
                all_red,
                offset,
                right_on_red,
                phasing,
                stages_file,
            } => {
                let p = plans.get_mut(plan).ok_or_else(|| plan_mut(plan))?;
                let default = state["timings"]
                    .get(&junction)
                    .unwrap_or(&state["default_timing"]);
                let t: &mut JunctionTiming = p
                    .timings
                    .entry(junction)
                    .or_insert(serde_json::from_value(default.clone())?);
                if let Some(s) = green {
                    t.ns_green_s = s;
                    t.ew_green_s = s
                }
                if let Some(s) = south_green {
                    t.south_green_s = Some(s);
                }
                if let Some(s) = west_green {
                    t.west_green_s = Some(s);
                }
                if let Some(s) = ns_left_green {
                    t.ns_left_green_s = s;
                }
                if let Some(s) = ew_left_green {
                    t.ew_left_green_s = s;
                }
                if let Some(s) = min_green {
                    t.min_green_s = s;
                }
                if let Some(s) = yellow {
                    t.yellow_s = s
                }
                if let Some(s) = all_red {
                    t.all_red_s = s
                }
                if let Some(s) = offset {
                    t.offset_s = s;
                }
                if let Some(v) = right_on_red {
                    t.right_turn_on_red = v;
                }
                if let Some(v) = phasing {
                    t.phasing_scheme = serde_json::from_value(json!(match v.as_str() {
                        "standard" => "TwoPhase",
                        "protected-left" => "ProtectedLeft",
                        "split" => "SplitApproach",
                        "custom" => "Custom",
                        _ =>
                            return Err(
                                "Unknown phase scheme (standard, protected-left, split, custom)"
                                    .into()
                            ),
                    }))?;
                    if v != "custom" {
                        t.stages = Default::default();
                    }
                }
                if let Some(file) = stages_file {
                    let stages: Vec<SignalStage> =
                        serde_json::from_value(payload(None, Some(file))?)?;
                    t.stages = stages.into();
                    t.phase_order = None;
                }
            }
            Self::Cycling {
                plan,
                preset,
                count,
                speed_scale,
                gap_scale,
                lateral_freedom,
                overtaking,
                filtering,
                companionship,
                borrowing,
                sidewalk,
                sidewalk_reverse,
                red_gap,
            } => {
                let p = plans.get_mut(plan).ok_or_else(|| plan_mut(plan))?;
                if let Some(c) = count {
                    p.cyclists = Some(c);
                }
                let mut policy = match preset {
                    Some(name) => cycling_preset(&name)?,
                    None => p.cycling_policy,
                };
                if let Some(v) = speed_scale {
                    policy.speed_scale = v;
                }
                if let Some(v) = gap_scale {
                    policy.gap_scale = v;
                }
                if let Some(v) = lateral_freedom {
                    policy.lateral_freedom = v;
                }
                if let Some(v) = overtaking {
                    policy.overtaking = v;
                }
                if let Some(v) = filtering {
                    policy.filtering = v;
                }
                if let Some(v) = companionship {
                    policy.companionship = v;
                }
                if let Some(v) = borrowing {
                    policy.borrowing = v;
                }
                if let Some(v) = sidewalk {
                    policy.sidewalk = v;
                }
                if let Some(v) = sidewalk_reverse {
                    policy.sidewalk_reverse = v;
                }
                if let Some(v) = red_gap {
                    policy.red_gap_fraction = v;
                }
                p.cycling_policy = policy;
            }
        }
        Ok(api
            .request(
                Method::PUT,
                &url,
                Some(json!({"plans":set,"version":version})),
            )
            .await?
            .json()
            .await?)
    }
}
