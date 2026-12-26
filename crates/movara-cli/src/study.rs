use super::*;
use std::fmt::Write as _;

#[derive(clap::Subcommand)]
pub enum Study {
    /// Run one or more isolated safety trials, plan comparisons, or single-factor sweeps
    Run {
        #[arg(long)]
        plan: Option<usize>,
        #[arg(long)]
        all_plans: bool,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long, default_value_t = 1)]
        repeat: u64,
        #[arg(long, default_value_t = 15.0)]
        duration: f64,
        #[arg(long, default_value_t = 0.05)]
        dt: f64,
        #[arg(long, default_value_t = 1.5)]
        threshold: f64,
        /// Sweep factor: reaction-delay, crossing-distance, or crossing-speed
        #[arg(long)]
        factor: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        from: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        to: Option<f64>,
        #[arg(long, default_value_t = 5)]
        levels: usize,
        #[arg(long)]
        csv: Option<PathBuf>,
    },
}

fn parse_factor(raw: &str) -> Result<&'static str> {
    match raw {
        "reaction-delay" | "ReactionDelay" => Ok("ReactionDelay"),
        "crossing-distance" | "CrossingDistance" => Ok("CrossingDistance"),
        "crossing-speed" | "CrossingSpeed" => Ok("CrossingSpeed"),
        _ => Err("Choose reaction-delay, crossing-distance, or crossing-speed".into()),
    }
}

fn csv_cell(v: &V) -> String {
    let raw = match v {
        V::Null => String::new(),
        V::String(s) => s.clone(),
        other => other.to_string(),
    };
    format!("\"{}\"", raw.replace('"', "\"\""))
}

fn write_csv(path: &PathBuf, rows: &[V]) -> Result<()> {
    let mut out = String::from(
        "plan_index,plan_name,factor,value,seed,observed_s,min_ttc_s,min_pet_s,max_drac_mps2,exposed_s,peak_braking_mps2,impact_s,impact_speed_mps,vehicle_pairs,cyclist_pairs,pedestrian_pairs,total_impacts\n",
    );
    for r in rows {
        let req = &r["request"];
        let setting = &req["setting"];
        let hit = &r["first_ego_impact"];
        let cols = [
            &req["plan_index"],
            &r["plan_name"],
            &setting["factor"],
            &setting["value"],
            &req["seed"],
            &r["observed_s"],
            &r["min_ttc_s"],
            &r["min_pet_s"],
            &r["max_drac_mps2"],
            &r["exposed_s"],
            &r["peak_braking_mps2"],
            &hit["time_s"],
            &hit["relative_speed_mps"],
            &r["vehicle_pairs"],
            &r["cyclist_pairs"],
            &r["pedestrian_pairs"],
            &r["total_impacts"],
        ];
        let line = cols.into_iter().map(csv_cell).collect::<Vec<_>>().join(",");
        writeln!(out, "{line}")?;
    }
    fs::write(path, out)?;
    Ok(())
}

impl Study {
    pub async fn run(self, api: &Api) -> Result<V> {
        let Self::Run {
            plan,
            all_plans,
            seed,
            repeat,
            duration,
            dt,
            threshold,
            factor,
            from,
            to,
            levels,
            csv,
        } = self;
        if repeat == 0 {
            return Err("Expected --repeat >= 1".into());
        }
        let steps = (duration / dt).round() as u32;
        let path = api.project().await?;
        let state = api.get(&format!("{path}/traffic-plans")).await?;
        let version = state["version"].clone();
        let plans = state["plans"]["plans"]
            .as_array()
            .ok_or("Missing traffic plans")?;
        let active = state["plans"]["active"].as_u64().unwrap_or(0) as usize;
        let base_seed = seed.unwrap_or_else(|| {
            plans
                .get(plan.unwrap_or(active))
                .and_then(|p| p["seed"].as_u64())
                .unwrap_or(1)
        });

        let cases: Vec<(usize, Option<V>)> = if let Some(raw_factor) = factor {
            let factor_name = parse_factor(&raw_factor)?;
            let (Some(a), Some(b)) = (from, to) else {
                return Err("Sweep requires --from and --to".into());
            };
            if levels < 2 {
                return Err("Sweep requires --levels >= 2".into());
            }
            let plan_index = plan.unwrap_or(active);
            (0..levels)
                .map(|i| {
                    let value = a + (b - a) * (i as f64) / ((levels - 1) as f64);
                    let rounded = (value * 1e6).round() / 1e6;
                    (
                        plan_index,
                        Some(json!({"factor": factor_name, "value": rounded})),
                    )
                })
                .collect()
        } else if all_plans {
            (0..plans.len()).map(|i| (i, None)).collect()
        } else {
            vec![(plan.unwrap_or(active), None)]
        };

        let mut results = Vec::with_capacity(cases.len() * repeat as usize);
        let endpoint = format!("{path}/safety-trial");
        for rep in 0..repeat {
            for (plan_index, setting) in &cases {
                let mut body = json!({
                    "version": version,
                    "plan_index": plan_index,
                    "seed": base_seed + rep,
                    "steps": steps,
                    "dt": dt,
                    "threshold_s": threshold,
                });
                if let Some(s) = setting {
                    body["setting"] = s.clone();
                }
                results.push(api.post(&endpoint, body).await?);
            }
        }
        if let Some(out) = csv {
            write_csv(&out, &results)?;
            return Ok(json!({"trials": results.len(), "csv": out, "results": results}));
        }
        Ok(if results.len() == 1 {
            results.pop().unwrap()
        } else {
            V::Array(results)
        })
    }
}
