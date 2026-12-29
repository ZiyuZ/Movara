use super::*;
use movara_scene::LayoutEdit as Edit;
#[derive(clap::Subcommand)]
pub enum Road {
    State,
    Draw {
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        from: [f64; 2],
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        to: [f64; 2],
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        via: Option<[f64; 2]>,
        #[arg(long,default_value="1:1",value_parser=counts)]
        lanes: [usize; 2],
        #[arg(long)]
        crossing: bool,
        #[arg(long,value_parser=counts)]
        target: Option<[usize; 2]>,
        /// Edge width in metres (0.1 to 4, or 0 to omit). Local streets allow cycling from 1 m.
        #[arg(long, default_value_t = 1.8)]
        auto_shoulder: f64,
        #[arg(long)]
        preview: bool,
    },
    /// Add missing shoulders to editable roads. Existing edges are preserved.
    FillShoulders {
        /// Limit the edit to one road and its end-to-end continuations.
        #[arg(long)]
        road: Option<String>,
        /// Width in metres on the side of a driving lane (0.1–4).
        #[arg(long, default_value_t = 1.8)]
        width: f64,
        #[arg(long)]
        preview: bool,
    },
    Roundabout {
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        center: [f64; 2],
        #[arg(long, allow_hyphen_values = true)]
        radius: f64,
        #[arg(long)]
        arms: usize,
        #[arg(long, default_value = "1")]
        lanes: usize,
        #[arg(long, default_value = "3.5", allow_hyphen_values = true)]
        width: f64,
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        rotation: f64,
        #[arg(long, default_value = "50", allow_hyphen_values = true)]
        length: f64,
        #[arg(long)]
        crossing: bool,
    },
    Highway {
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        from: [f64; 2],
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        to: [f64; 2],
        #[arg(long)]
        lanes: usize,
        #[arg(long, default_value = "3.5", allow_hyphen_values = true)]
        width: f64,
        #[arg(long, default_value = "2", allow_hyphen_values = true)]
        median: f64,
        #[arg(long, default_value = "2", allow_hyphen_values = true)]
        shoulder: f64,
    },
    /// Two urban carriageways with cycle tracks, sidewalks and one shared junction.
    Boulevard {
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        from: [f64; 2],
        #[arg(long,allow_hyphen_values=true,value_parser=point)]
        to: [f64; 2],
        #[arg(long)]
        lanes: usize,
        #[arg(long, default_value = "3.5", allow_hyphen_values = true)]
        width: f64,
        #[arg(long, default_value = "6", allow_hyphen_values = true)]
        median: f64,
        #[arg(long, default_value = "3", allow_hyphen_values = true)]
        sidewalk: f64,
        /// Set zero for no cycleway.
        #[arg(long, default_value = "2.5", allow_hyphen_values = true)]
        cycleway: f64,
    },
    Ramp {
        #[arg(long)]
        road: String,
        #[arg(long, allow_hyphen_values = true)]
        station: f64,
        #[arg(long)]
        merge: bool,
        #[arg(long)]
        diverge: bool,
        #[arg(long, allow_hyphen_values = true)]
        radius: f64,
        #[arg(long, allow_hyphen_values = true)]
        angle: f64,
    },
    Split {
        #[arg(long)]
        road: String,
        #[arg(long, allow_hyphen_values = true)]
        station: f64,
    },
    Delete {
        #[arg(long)]
        road: Vec<String>,
    },
    Lanes {
        #[arg(long)]
        road: String,
        #[arg(long,value_parser=counts)]
        counts: [usize; 2],
        #[arg(long, allow_hyphen_values = true)]
        width: Option<f64>,
    },
    Cycleways {
        #[arg(long)]
        road: String,
        #[arg(long)]
        left: Option<String>,
        #[arg(long)]
        right: Option<String>,
        #[arg(long,action=clap::ArgAction::Set)]
        median_guardrail: Option<bool>,
        #[arg(long,action=clap::ArgAction::Set)]
        bike_guardrail: Option<bool>,
    },
    Sidewalks {
        #[arg(long)]
        road: String,
        #[arg(long, allow_hyphen_values = true)]
        left: f64,
        #[arg(long, allow_hyphen_values = true)]
        right: f64,
    },
    Elevation {
        #[arg(long)]
        road: String,
        #[arg(long, allow_hyphen_values = true)]
        points: String,
    },
    Junction {
        #[arg(long)]
        id: String,
        #[arg(long)]
        control: String,
        #[arg(long)]
        road: Option<String>,
    },
    Edit {
        raw: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        preview: bool,
    },
    Undo,
    Redo,
    ReviewTapers {
        #[arg(long, default_value = "wuhan2024")]
        standard: String,
        #[arg(long, default_value = "50")]
        speed: u16,
    },
    ReviewLanes {
        #[arg(long)]
        file: PathBuf,
    },
}

fn cycle(s: Option<String>, old: &V) -> Result<Option<f64>> {
    Ok(match s.as_deref() {
        None => old.as_f64(),
        Some("off") => None,
        Some(v) => Some(v.parse()?),
    })
}
impl Road {
    pub async fn run(self, api: &Api) -> Result<V> {
        let path = api.project().await?;
        let state = api.get(&format!("{path}/road-state")).await?;
        let revision = api
            .opt
            .revision
            .or(state["revision"].as_u64())
            .ok_or("Missing revision")?;
        let roads = state["roads"].as_array().ok_or("Missing roads")?;
        let mut preview = false;
        let mut edits = Vec::new();
        match self {
            Self::State => return Ok(state),
            Self::Undo | Self::Redo => {
                return api
                    .post(
                        &format!("{path}/history"),
                        json!({"revision":revision,"redo":matches!(self,Self::Redo)}),
                    )
                    .await;
            }
            Self::ReviewTapers { standard, speed } => {
                if !matches!(
                    standard.to_lowercase().replace('-', "").as_str(),
                    "wuhan" | "wuhan2024"
                ) {
                    return Err("Supported standard: wuhan2024".into());
                }
                return api
                    .get(&format!(
                        "{path}/review/tapers?design_kmh={speed}&revision={revision}"
                    ))
                    .await;
            }
            Self::ReviewLanes { file } => {
                return api
                    .post(
                        &format!("{path}/review/lanes"),
                        json!({"revision":revision,"edits":payload(None,Some(file))?}),
                    )
                    .await;
            }
            Self::Edit {
                raw,
                file,
                preview: p,
            } => {
                preview = p;
                edits = serde_json::from_value(payload(raw, file)?)?
            }
            Self::Draw {
                from,
                to,
                via,
                lanes,
                crossing,
                target,
                auto_shoulder,
                preview: p,
            } => {
                preview = p;
                edits.push(Edit::DrawRoad {
                    start: from,
                    end: to,
                    through: via,
                    counts: [lanes[1], lanes[0]],
                    crossing,
                    target: target.map(|[l, r]| [r, l]),
                    auto_shoulder: Some(auto_shoulder),
                });
            }
            Self::FillShoulders {
                road,
                width,
                preview: dry_run,
            } => {
                preview = dry_run;
                edits.push(match road {
                    Some(id) => Edit::AutoShoulders { id, width },
                    None => Edit::FillShoulders { width },
                });
            }
            Self::Roundabout {
                center,
                radius,
                arms,
                lanes,
                width,
                rotation,
                length,
                crossing,
            } => edits.push(Edit::CreateRoundabout {
                center,
                radius,
                arms,
                lanes,
                width,
                rotation,
                length,
                crossing,
            }),
            Self::Highway {
                from,
                to,
                lanes,
                width,
                median,
                shoulder,
            } => edits.push(Edit::CreateHighway {
                start: from,
                end: to,
                lanes,
                width,
                median,
                shoulder,
            }),
            Self::Boulevard {
                from,
                to,
                lanes,
                width,
                median,
                sidewalk,
                cycleway,
            } => edits.push(Edit::CreateDividedStreet {
                start: from,
                end: to,
                lanes,
                width,
                median,
                sidewalk,
                cycleway,
            }),
            Self::Ramp {
                road,
                station,
                merge,
                diverge,
                radius,
                angle,
            } => {
                if merge == diverge {
                    return Err("Choose --merge or --diverge".into());
                }
                edits.push(Edit::PlaceRamp {
                    id: road,
                    station,
                    merge,
                    radius,
                    angle: angle.to_radians(),
                })
            }
            Self::Split { road, station } => {
                let new_id = (1..)
                    .map(|n| n.to_string())
                    .find(|s| !roads.iter().any(|r| r["id"] == *s))
                    .unwrap();
                edits.push(Edit::SplitRoad {
                    id: road,
                    station,
                    new_id,
                })
            }
            Self::Delete { road } => {
                if road.is_empty() {
                    return Err("Specify --road".into());
                }
                edits.push(Edit::DeleteSelection {
                    ids: road.into_iter().collect(),
                })
            }
            Self::Lanes {
                road,
                counts: [reverse, forward],
                width,
            } => {
                edits.push(Edit::RoadLanes {
                    id: road.clone(),
                    forward,
                    reverse,
                });
                if let Some(w) = width {
                    let last = i32::try_from(reverse.min(4))?;
                    for lane in -(forward.min(4) as i32)..=last {
                        if lane != 0 {
                            edits.push(Edit::LaneWidths {
                                road: road.clone(),
                                lane,
                                points: vec![[0., w]],
                            })
                        }
                    }
                }
            }
            Self::Cycleways {
                road,
                left,
                right,
                median_guardrail,
                bike_guardrail,
            } => {
                let old = roads
                    .iter()
                    .find(|r| r["id"] == road)
                    .ok_or("Unknown road")?;
                edits.push(Edit::RoadCycleways {
                    id: road,
                    automatic: None,
                    left: cycle(left, &old["cycleways"][0])?,
                    right: cycle(right, &old["cycleways"][1])?,
                    median_guardrail: median_guardrail.unwrap_or(old["median_guardrail"] == true),
                    bike_guardrail: bike_guardrail.unwrap_or(old["bike_guardrail"] == true),
                })
            }
            Self::Sidewalks { road, left, right } => edits.push(Edit::RoadSidewalks {
                id: road,
                left,
                right,
            }),
            Self::Elevation { road, points } => edits.push(Edit::RoadProfile {
                id: road,
                points: points
                    .split(',')
                    .map(|p| numbers(p, ':'))
                    .collect::<std::result::Result<_, _>>()?,
            }),
            Self::Junction { id, control, road } => {
                let control = match control.as_str() {
                    "auto" => V::Null,
                    "signal" => json!("signals"),
                    "stop" => json!("all_stop"),
                    "none" => json!("uncontrolled"),
                    "yield" => {
                        let approach = road
                            .or_else(|| {
                                state["junctions"]
                                    .as_array()?
                                    .iter()
                                    .find(|j| j["id"] == id)?["approaches"][0]
                                    .as_str()
                                    .map(str::to_string)
                            })
                            .ok_or("Choose a yielding --road")?;
                        json!({"yield":{"road":approach}})
                    }
                    _ => return Err("Unknown junction control".into()),
                };
                edits.push(Edit::JunctionControl {
                    id,
                    control: serde_json::from_value(control)?,
                })
            }
        }
        api.post(
            &format!("{path}/edits"),
            json!({"revision":revision,"preview":preview,"edits":edits}),
        )
        .await
    }
}
