//! Dedicated headless authoritative server binary (`luxury-server`).
//! Zero GPU, windowing, or UI dependencies (`luxury-core`, `luxury-scene`, `luxury-runtime`, `luxury-net`).

use luxury_runtime::{Body3D, World3D};
use luxury_server::{DedicatedServer, ServerConfig};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use uuid::Uuid;

fn parse_args() -> Result<(ServerConfig, Option<u32>), String> {
    let mut cfg = ServerConfig::default();
    let mut smoke_ticks: Option<u32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--bind" => {
                cfg.bind_addr = args.next().ok_or("missing value for --bind")?;
            }
            "--tick-rate" => {
                let raw = args.next().ok_or("missing value for --tick-rate")?;
                cfg.tick_rate_hz = raw.parse().map_err(|_| "invalid --tick-rate")?;
            }
            "--max-clients" => {
                let raw = args.next().ok_or("missing value for --max-clients")?;
                cfg.max_clients = raw.parse().map_err(|_| "invalid --max-clients")?;
            }
            "--checkpoint" => {
                cfg.checkpoint_path = Some(PathBuf::from(
                    args.next().ok_or("missing value for --checkpoint")?,
                ));
            }
            "--smoke-ticks" => {
                let raw = args.next().ok_or("missing value for --smoke-ticks")?;
                smoke_ticks = Some(raw.parse().map_err(|_| "invalid --smoke-ticks")?);
                if cfg.bind_addr == "127.0.0.1:7777" {
                    cfg.bind_addr = "127.0.0.1:0".to_owned();
                }
            }
            other => return Err(format!("unknown flag: {other}")),
        }
    }
    Ok((cfg, smoke_ticks))
}

fn main() -> ExitCode {
    let (cfg, smoke_ticks) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("luxury-server argument error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut world = World3D::new();
    let _ = world.insert(
        Uuid::from_u128(1),
        Body3D::static_box([0.0, -0.5, 0.0], [512.0, 0.5, 512.0]),
    );
    let tick_hz = cfg.tick_rate_hz.clamp(10, 120);
    let mut srv = match DedicatedServer::bind(cfg, world) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("luxury-server bind error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let step = Duration::from_secs_f64(1.0 / f64::from(tick_hz));
    if let Some(count) = smoke_ticks {
        for _ in 0..count {
            if let Err(e) = srv.tick_once(step.as_secs_f32()) {
                eprintln!("luxury-server tick error: {e}");
                return ExitCode::FAILURE;
            }
        }
        println!(
            "luxury-server headless smoke complete: ticks={} clients={}",
            srv.tick(),
            srv.client_count()
        );
        return ExitCode::SUCCESS;
    }

    let mut last = Instant::now();
    loop {
        let now = Instant::now();
        let dt = now.saturating_duration_since(last);
        last = now;
        if let Err(e) = srv.advance(dt) {
            eprintln!("luxury-server runtime error: {e}");
            return ExitCode::FAILURE;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
