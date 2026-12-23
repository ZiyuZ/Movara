use super::*;
use movara_core::{EnvironmentState, LaneKey, TrafficModelPreset, simulation::RoutePolicy};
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
        yellow: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        all_red: Option<f64>,
        #[arg(long)]
        phasing: Option<String>,
    },
    Preview {
        #[arg(long, allow_hyphen_values = true)]
        from: String,
        #[arg(long, allow_hyphen_values = true)]
        to: String,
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
            Self::Preview { from, to } => return api
                .post(
                    &format!("{path}/route-preview"),
                    json!({"entry":lane(&state,"entries",&from)?,"exit":lane(&state,"exits",&to)?}),
                )
                .await,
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
            } => {
                let policy = match policy.as_str() {
                    "fixed" => RoutePolicy::Fixed,
                    "dynamic" | "adaptive" => RoutePolicy::Adaptive,
                    _ => return Err("Choose fixed or dynamic".into()),
                };
                plans
                    .get_mut(plan)
                    .ok_or_else(|| plan_mut(plan))?
                    .flows
                    .push(PlannedFlow {
                        entry: lane(&state, "entries", &from)?,
                        exit: lane(&state, "exits", &to)?,
                        policy,
                        rate,
                        start_s: 0,
                        count: None,
                        generated: false,
                        keep: false,
                        name: String::new(),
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
                    "krauss" => TrafficModelPreset::Krauss,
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
                    _ => return Err("Unknown traffic model".into()),
                }
            }
            Self::Timing {
                plan,
                junction,
                green,
                yellow,
                all_red,
                phasing,
            } => {
                let p = plans.get_mut(plan).ok_or_else(|| plan_mut(plan))?;
                let default = state["timings"]
                    .get(&junction)
                    .unwrap_or(&state["default_timing"]);
                let t = p
                    .timings
                    .entry(junction)
                    .or_insert(serde_json::from_value(default.clone())?);
                if let Some(s) = green {
                    t.ns_green_s = s;
                    t.ew_green_s = s
                }
                if let Some(s) = yellow {
                    t.yellow_s = s
                }
                if let Some(s) = all_red {
                    t.all_red_s = s
                }
                if let Some(v) = phasing {
                    t.phasing_scheme = serde_json::from_value(json!(match v.as_str() {
                        "standard" => "TwoPhase",
                        "protected-left" => "ProtectedLeft",
                        "split" => "SplitApproach",
                        _ => return Err("Unknown phase scheme".into()),
                    }))?
                }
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
