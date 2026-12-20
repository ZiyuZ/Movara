//! Movara standalone simulation server CLI (`127.0.0.1` default).

use std::env;
use std::process::ExitCode;

use movara_server::{RunningServer, ScenarioConfig, ServerConfig};

fn main() -> ExitCode {
    let mut config = ServerConfig::default();
    let mut scene = None;
    let mut scenario_path = None;
    let mut explicit_dt = None;
    let mut explicit_seed = None;
    let mut explicit_model = None;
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
                    Ok(dt) => explicit_dt = Some(dt),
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
                    Ok(seed) => explicit_seed = Some(seed),
                    Err(err) => {
                        eprintln!("error: invalid --seed `{raw}`: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--realtime" => config.realtime = true,
            "--lockstep" => config.realtime = false,
            "--scene" | "--opendrive" => {
                let Some(path) = args.next() else {
                    eprintln!("error: expected a scene or OpenDRIVE file path");
                    return ExitCode::FAILURE;
                };
                scene = Some(std::path::PathBuf::from(path));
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
                    Ok(preset) => explicit_model = Some(preset),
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

    let mut scenario = if let Some(path) = scenario_path {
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
    scenario.dt = explicit_dt.or(scenario.dt);
    scenario.seed = explicit_seed.or(scenario.seed);
    scenario.traffic_model = explicit_model.or(scenario.traffic_model);
    let Some(path) = scene else {
        eprintln!("error: supply a road network with --scene <path> or --opendrive <path>");
        return ExitCode::FAILURE;
    };
    let network = match movara_scene::load_network(&path) {
        Ok(network) => network,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    match RunningServer::start_with_scenario(config, scenario, network) {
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
