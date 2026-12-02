//! Movara standalone simulation server CLI (`127.0.0.1` default).

use std::env;
use std::process::ExitCode;

use movara_core::SimulationConfig;
use movara_server::{RunningServer, ServerConfig};

fn main() -> ExitCode {
    let mut config = ServerConfig::default();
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
                    Ok(dt) => config.sim_config.dt = dt,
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
                    Ok(seed) => config.sim_config.seed = seed,
                    Err(err) => {
                        eprintln!("error: invalid --seed `{raw}`: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--realtime" => config.realtime = true,
            "--lockstep" => config.realtime = false,
            other => {
                eprintln!("error: unknown argument `{other}`");
                return ExitCode::FAILURE;
            }
        }
    }

    let _ = SimulationConfig::default();
    match RunningServer::start(config) {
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
