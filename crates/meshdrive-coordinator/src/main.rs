//! MeshDrive Coordinator executable entrypoint.

use std::env;
use std::fs;
use std::process::ExitCode;

use meshdrive_coordinator::{CoordinatorConfig, CoordinatorRuntime};
use meshdrive_core::init_logging;
use tokio::sync::oneshot;

#[tokio::main]
async fn main() -> ExitCode {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("init-key")) {
        return match env::args_os().nth(2) {
            Some(path) if env::args_os().len() == 3 => {
                match meshdrive_coordinator::crypto::provision(std::path::Path::new(&path)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("{e}");
                        ExitCode::FAILURE
                    }
                }
            }
            _ => {
                eprintln!("usage: meshdrive-coordinator init-key PATH");
                ExitCode::from(2)
            }
        };
    }
    let config_path = env::args()
        .nth(1)
        .or_else(|| env::var("MESHDRIVE_COORDINATOR_CONFIG").ok());

    let config = match config_path {
        Some(path) => match fs::read_to_string(&path) {
            Ok(raw) => match CoordinatorConfig::from_toml_str(&raw) {
                Ok(cfg) => cfg,
                Err(err) => {
                    eprintln!("configuration error: {err}");
                    return ExitCode::from(2);
                }
            },
            Err(err) => {
                eprintln!("failed to read config file {path}: {err}");
                return ExitCode::from(2);
            }
        },
        None => {
            eprintln!(
                "usage: meshdrive-coordinator <config.toml> (or set MESHDRIVE_COORDINATOR_CONFIG)"
            );
            return ExitCode::from(2);
        }
    };

    init_logging(config.log_level);
    let bind_addr = config.bind_addr;

    let runtime = match CoordinatorRuntime::start(config, false).await {
        Ok(rt) => rt,
        Err(err) => {
            tracing::error!(error = %err, "coordinator startup failed");
            return ExitCode::from(1);
        }
    };

    let (tx, rx) = oneshot::channel();
    let (bound, mut handle) = match runtime.serve_until(bind_addr, rx).await {
        Ok(res) => res,
        Err(err) => {
            tracing::error!(error = %err, "failed to start HTTP listener");
            return ExitCode::from(1);
        }
    };

    tracing::info!(address = %bound, "MeshDrive coordinator listening");

    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = &mut handle => {
            tracing::error!("HTTP driver stopped before shutdown was requested");
            return ExitCode::from(1);
        }
        () = ctrl_c => {}
        () = terminate => {}
    }

    tracing::info!("shutdown signal received; draining requests");
    let _ = tx.send(());

    match handle.await {
        Ok(Ok(())) => ExitCode::SUCCESS,
        _ => ExitCode::from(1),
    }
}
