//! Movara standalone simulation server CLI (`127.0.0.1` default).

use std::env;
use std::process::ExitCode;

use movara_core::{Command, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, parse_xodr_file};
use movara_server::{RunningServer, ScenarioConfig, ServerConfig};

fn main() -> ExitCode {
    let mut config = ServerConfig::default();
    let mut opendrive = None;
    let mut scenario_path = None;
    let mut flow_config = TrafficFlowConfig::default();
    let mut explicit_dt = false;
    let mut explicit_seed = false;
    let mut explicit_model = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                let Some(addr) = args.next() else {
                    eprintln!("error: --bind requires an address argument");
                    return ExitCode::FAILURE;
                };
                config.bind_addr = addr;
            }
            "--dt" => {
                let Some(raw) = args.next() else {
                    eprintln!("error: --dt requires a numeric argument");
                    return ExitCode::FAILURE;
                };
                match raw.parse::<f64>() {
                    Ok(dt) => {
                        config.sim_config.dt = dt;
                        explicit_dt = true;
                    }
                    Err(err) => {
                        eprintln!("error: invalid --dt `{raw}`: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--seed" => {
                let Some(raw) = args.next() else {
                    eprintln!("error: --seed requires an integer argument");
                    return ExitCode::FAILURE;
                };
                match raw.parse::<u64>() {
                    Ok(seed) => {
                        config.sim_config.seed = seed;
                        explicit_seed = true;
                    }
                    Err(err) => {
                        eprintln!("error: invalid --seed `{raw}`: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--realtime" => config.realtime = true,
            "--lockstep" => config.realtime = false,
            "--opendrive" => {
                let Some(path) = args.next() else {
                    eprintln!("error: --opendrive requires a file path");
                    return ExitCode::FAILURE;
                };
                opendrive = Some(std::path::PathBuf::from(path));
            }
            "--scenario" => {
                let Some(path) = args.next() else {
                    eprintln!("error: --scenario requires a file path");
                    return ExitCode::FAILURE;
                };
                scenario_path = Some(path);
            }
            "--traffic-model" => {
                let Some(model) = args.next() else {
                    eprintln!("error: --traffic-model requires a preset name");
                    return ExitCode::FAILURE;
                };
                match model.parse() {
                    Ok(preset) => {
                        flow_config.traffic_model = preset;
                        explicit_model = true;
                    }
                    Err(err) => {
                        eprintln!("error: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            other => {
                eprintln!("error: unknown argument `{other}`");
                return ExitCode::FAILURE;
            }
        }
    }

    let scenario = if let Some(path) = scenario_path {
        match std::fs::File::open(path)
            .and_then(|file| serde_json::from_reader(file).map_err(std::io::Error::from))
        {
            Ok(scenario) => scenario,
            Err(err) => {
                eprintln!("error: failed to load scenario: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        ScenarioConfig::default()
    };
    if !explicit_dt && let Some(dt) = scenario.dt {
        config.sim_config.dt = dt;
    }
    if !explicit_seed && let Some(seed) = scenario.seed {
        config.sim_config.seed = seed;
    }
    if !explicit_model && let Some(model) = scenario.traffic_model {
        flow_config.traffic_model = model;
    }
    let server = if let Some(path) = opendrive {
        let traffic = parse_xodr_file(&path)
            .and_then(|map| RoadNetwork::from_opendrive(&map, 2.5))
            .and_then(|network| OpenWorldTraffic::new(network, flow_config, config.sim_config.seed))
            .and_then(|mut traffic| {
                traffic.submit_scenario_command(Command::RegisterScenarioEvents {
                    events: scenario.events,
                })?;
                Ok(traffic)
            });
        match traffic {
            Ok(traffic) => RunningServer::start_opendrive(config, traffic),
            Err(err) => {
                eprintln!("error: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        RunningServer::start_with_scenario(config, scenario)
    };
    match server {
        Ok(server) => {
            println!("MOVARA_SERVER_LISTENING {}", server.local_addr());
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
        Err(err) => {
            eprintln!("error: failed to start movara-server: {err}");
            ExitCode::FAILURE
        }
    }
}
