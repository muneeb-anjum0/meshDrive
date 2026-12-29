//! `meshdrive-node` storage-node daemon binary.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use meshdrive_core::init_logging;
use meshdrive_node::{NodeConfig, NodeRuntime};
use tokio::sync::oneshot;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let config_path = match args.get(1) {
        Some(p) => PathBuf::from(p),
        None => {
            eprintln!("usage: meshdrive-node <config.toml>");
            return ExitCode::from(2);
        }
    };

    let raw = match fs::read_to_string(&config_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to read node config {}: {e}", config_path.display());
            return ExitCode::from(2);
        }
    };

    let config = match NodeConfig::from_toml_str(&raw) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("invalid node configuration: {e}");
            return ExitCode::from(2);
        }
    };

    init_logging(config.log_level);

    let bind_addr = config.bind_addr;
    tracing::info!(name=?config.node_name,storage=?config.storage_root,quota_bytes=config.quota_bytes,private_lan=config.private_lan,tls=config.tls.is_some(),"node configuration");
    let runtime = match NodeRuntime::start(config).await {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!(error = %e, "storage-node startup failed");
            return ExitCode::from(1);
        }
    };

    let node_id = runtime.node_id();
    let (tx, rx) = oneshot::channel();
    let (bound, mut handle) = match runtime.serve_until(bind_addr, rx).await {
        Ok(res) => res,
        Err(e) => {
            tracing::error!(error = %e, "storage-node failed to bind HTTP listener");
            return ExitCode::from(1);
        }
    };

    tracing::info!(addr = %bound, %node_id, "meshdrive-node listening, check /ready for readiness");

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

    let _ = tx.send(());
    match handle.await {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            tracing::error!(error = %e, "storage-node exited with error");
            ExitCode::from(1)
        }
        Err(e) => {
            tracing::error!(error = %e, "storage-node task panicked");
            ExitCode::from(1)
        }
    }
}
