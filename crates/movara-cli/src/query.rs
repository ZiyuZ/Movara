use super::*;

#[derive(clap::Subcommand)]
pub enum Query {
    Roads {
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "0")]
        min_lanes: usize,
        #[arg(long)]
        has_cycleway: bool,
        #[arg(long)]
        roundabout: bool,
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        near: Option<[f64; 2]>,
        #[arg(long, default_value = "50", allow_hyphen_values = true)]
        radius: f64,
    },
    Junctions {
        #[arg(long)]
        control: Option<String>,
        #[arg(long)]
        signalized: bool,
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        near: Option<[f64; 2]>,
        #[arg(long, default_value = "50", allow_hyphen_values = true)]
        radius: f64,
    },
    Geometry {
        #[arg(long, default_value = "surface")]
        kind: String,
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        near: Option<[f64; 2]>,
        #[arg(long, default_value = "50", allow_hyphen_values = true)]
        radius: f64,
    },
    Entities {
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        min_speed: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        max_speed: Option<f64>,
        #[arg(long)]
        stopped: bool,
        #[arg(long)]
        ego: bool,
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        near: Option<[f64; 2]>,
        #[arg(long, default_value = "50", allow_hyphen_values = true)]
        radius: f64,
    },
    Signals {
        #[arg(long)]
        junction: Option<u64>,
    },
    Contacts,
    Events,
    WaitChain {
        #[arg(long)]
        entity: u64,
    },
}

fn nearby(near: Option<[f64; 2]>, radius: f64, points: &V) -> bool {
    let Some([x, y]) = near else { return true };
    let mut last = None;
    for p in points
        .as_array()
        .map_or(std::slice::from_ref(points), Vec::as_slice)
    {
        let (Some(px), Some(py)) = (p["x"].as_f64(), p["y"].as_f64()) else {
            continue;
        };
        let (a, b) = last.unwrap_or((px, py));
        let (dx, dy) = (px - a, py - b);
        let t =
            (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy).max(f64::EPSILON)).clamp(0., 1.);
        if (x - a - t * dx).hypot(y - b - t * dy) <= radius {
            return true;
        }
        last = Some((px, py));
    }
    false
}
fn filter(mut arr: V, pred: impl Fn(&V) -> bool) -> Result<V> {
    arr.as_array_mut().ok_or("Expected array")?.retain(pred);
    Ok(arr)
}
fn project_fields(value: &mut V, fields: &[String]) {
    if let Some(map) = value.as_object_mut() {
        map.retain(|k, _| fields.contains(k))
    }
}
impl Query {
    pub async fn run(self, api: &Api) -> Result<V> {
        let mut result = self.fetch(api).await?;
        if !api.opt.fields.is_empty() {
            if let Some(items) = result.as_array_mut() {
                for v in items {
                    project_fields(v, &api.opt.fields)
                }
            } else {
                project_fields(&mut result, &api.opt.fields)
            }
        }
        Ok(result)
    }
    async fn fetch(self, api: &Api) -> Result<V> {
        let mut data = match &self {
            Self::Roads { .. } | Self::Junctions { .. } => {
                api.get(&format!("{}/road-state", api.project().await?))
                    .await?
            }
            Self::Geometry { .. } => {
                api.get(&format!("{}/network-view", api.project().await?))
                    .await?
            }
            Self::Events => {
                return api.get(&format!("{}/events", api.session().await?)).await;
            }
            Self::WaitChain { entity } => {
                return api
                    .get(&format!("{}/wait-trace/{entity}", api.session().await?))
                    .await;
            }
            _ => api.get(&api.session().await?).await?,
        };
        match self {
            Self::Roads {
                name,
                min_lanes,
                has_cycleway,
                roundabout,
                near,
                radius,
            } => filter(data["roads"].take(), |r| {
                name.as_ref().is_none_or(|s| {
                    r["name"]
                        .as_str()
                        .is_some_and(|n| n.to_lowercase().contains(&s.to_lowercase()))
                }) && r["left"].as_u64().unwrap_or(0) + r["right"].as_u64().unwrap_or(0)
                    >= min_lanes as u64
                    && (!has_cycleway
                        || r["cycleways"]
                            .as_array()
                            .is_some_and(|c| c.iter().any(V::is_number)))
                    && (!roundabout || r["roundabout"] == true)
                    && nearby(near, radius, &r["path"])
            }),
            Self::Junctions {
                control,
                signalized,
                near,
                radius,
            } => filter(data["junctions"].take(), |r| {
                let kind = match control.as_deref() {
                    Some("signal") => "signals",
                    Some("stop") => "all_stop",
                    Some("none") => "uncontrolled",
                    Some(s) => s,
                    None => "",
                };
                (!signalized || r["signalized"] == true)
                    && (kind.is_empty()
                        || r["control"] == kind
                        || r["control"].get(kind).is_some()
                        || (kind == "auto" && r["control"].is_null()))
                    && nearby(near, radius, &r["center"])
            }),
            Self::Geometry { kind, near, radius } => {
                let key = match kind.as_str() {
                    "bounds" => {
                        return Ok(
                            json!({"bounds_min":data["bounds_min"],"bounds_max":data["bounds_max"]}),
                        );
                    }
                    "surface" | "bridge" => "road_surfaces",
                    "signal" => "signals",
                    "sidewalk" => "sidewalks",
                    "crosswalk" => "crosswalks",
                    "guardrail" => "guardrails",
                    _ => return Err("Unknown geometry kind".into()),
                };
                let z = data["bounds_min"]["z"].as_f64().unwrap_or(0.);
                filter(data[key].take(), |r| match key {
                    "road_surfaces" => {
                        (kind != "bridge"
                            || r["kind"] == "driving"
                                && r["inner_boundary"].as_array().is_some_and(|a| {
                                    a.iter()
                                        .any(|p| p["z"].as_f64().is_some_and(|h| h > z + 2.8))
                                }))
                            && (nearby(near, radius, &r["inner_boundary"])
                                || nearby(near, radius, &r["outer_boundary"]))
                    }
                    "signals" => nearby(near, radius, &r["position"]),
                    "guardrails" => nearby(near, radius, &r["points"]),
                    "crosswalks" => {
                        nearby(near, radius, &r["center"]) || nearby(near, radius, &r["centerline"])
                    }
                    _ => nearby(near, radius, r),
                })
            }
            Self::Signals { junction } => {
                filter(data["snapshot"]["junction_signals"].take(), |s| {
                    junction.is_none_or(|j| s["junction_id"] == j)
                })
            }
            Self::Contacts => Ok(
                json!({"active_contacts":data["snapshot"]["active_contacts"],"impacts":data["snapshot"]["impacts"]}),
            ),
            Self::Entities {
                kind,
                min_speed,
                max_speed,
                stopped,
                ego,
                near,
                radius,
            } => {
                let id = data["ego_entity_id"].take();
                let kind = kind.as_deref().unwrap_or("all");
                if !matches!(kind, "vehicle" | "ego" | "pedestrian" | "cyclist" | "all") {
                    return Err("Unknown entity kind".into());
                }
                filter(data["snapshot"]["entities"].take(), |e| {
                    let speed = e["speed"].as_f64().unwrap_or(0.);
                    let category = match kind {
                        "vehicle" => e["kind"] == "EgoVehicle" || e["kind"] == "BackgroundVehicle",
                        "ego" => e["id"] == id,
                        "pedestrian" => e["kind"] == "Pedestrian",
                        "cyclist" => e["kind"] == "Cyclist",
                        _ => true,
                    };
                    category
                        && (!ego || e["id"] == id)
                        && (!stopped || speed.abs() < 0.2)
                        && min_speed.is_none_or(|m| speed >= m)
                        && max_speed.is_none_or(|m| speed <= m)
                        && nearby(near, radius, &e["pose"]["position"])
                })
            }
            Self::Events | Self::WaitChain { .. } => unreachable!(),
        }
    }
}
