//! Storage-node startup sequence, HTTP server lifecycle, and graceful shutdown.

use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use meshdrive_core::{ByteCount, NodeId};
use meshdrive_storage::LocalPayloadStore;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, oneshot};

use crate::api::{NodeAppState, build_node_router};
use crate::auth::NodeCredentialVerifier;
use crate::capacity::QuotaManager;
use crate::config::NodeConfig;
use crate::error::NodeError;
use crate::identity::{NodeLifecycleController, NodeLocks, init_or_load_node_identity};

/// Running storage-node instance owning its locks, identity, and HTTP router.
pub struct NodeRuntime {
    node_id: NodeId,
    lifecycle: Arc<NodeLifecycleController>,
    router: Router,
    ready: Arc<AtomicBool>,
    tls: meshdrive_protocol::tls::Server,
    allow_docker_network_bind: bool,
    lan_addr: Option<SocketAddr>,
    shutdown_grace_secs: u64,
}

impl Drop for NodeRuntime {
    fn drop(&mut self) {
        self.lifecycle.close_admission();
        self.ready.store(false, Ordering::Release);
    }
}

impl NodeRuntime {
    /// Initializes the storage node:
    /// 1. Validate config
    /// 2. Prepare `state_dir` and `storage_root`
    /// 3. Acquire exclusive locks on both directories
    /// 4. Initialize or load persistent `NodeId`
    /// 5. Load credential verifier
    /// 6. Open `LocalPayloadStore` and reconcile `QuotaManager`
    pub async fn start(config: NodeConfig) -> Result<Self, NodeError> {
        config.validate()?;
        let tls = meshdrive_protocol::tls::Server::load(config.tls.as_ref())
            .map_err(|_| NodeError::InvalidInput("invalid TLS identity".into()))?;
        fs::create_dir_all(&config.state_dir).map_err(|e| {
            tracing::error!(error = %e, "failed to create node state_dir");
            NodeError::Internal("failed to create state directory".to_owned())
        })?;
        fs::create_dir_all(&config.storage_root).map_err(|e| {
            tracing::error!(error = %e, "failed to create node storage_root");
            NodeError::Internal("failed to create storage_root".to_owned())
        })?;

        let locks = NodeLocks::acquire(&config.state_dir, &config.storage_root)?;
        let lifecycle = NodeLifecycleController::new(locks);

        let node_id = init_or_load_node_identity(
            &config.state_dir,
            &config.storage_root,
            config.expected_node_id,
        )?;

        let auth = if let Some(path) = &config.credential_verifier_file {
            NodeCredentialVerifier::load_verifier_file(path)?
        } else if let Some(tok) = &config.credential_token {
            NodeCredentialVerifier::from_raw_token(tok.expose_secret())
        } else {
            return Err(NodeError::InvalidInput(
                "no node credential verifier configured".to_owned(),
            ));
        };

        let opposite = if config.development_mode {
            "chunks"
        } else {
            "payloads"
        };
        if config
            .storage_root
            .join(opposite)
            .try_exists()
            .map_err(|_| NodeError::Internal("cannot inspect storage namespace".into()))?
        {
            return Err(NodeError::InvalidInput(
                "storage namespace belongs to a different security mode".into(),
            ));
        }
        let store = Arc::new(LocalPayloadStore::open_with_namespace(
            &config.storage_root,
            ByteCount::new(config.max_payload_bytes),
            if config.development_mode {
                meshdrive_storage::StorageNamespace::Development
            } else {
                meshdrive_storage::StorageNamespace::Production
            },
        )?);
        let quota = QuotaManager::open(
            node_id,
            config.storage_root.clone(),
            config.quota_bytes,
            config.filesystem_safety_reserve_bytes,
        )?;

        let ready = Arc::new(AtomicBool::new(true));
        let state = NodeAppState {
            secure: !config.development_mode,
            node_id,
            node_name: config.node_name.clone(),
            auth,
            ready: Arc::clone(&ready),
            lifecycle: Arc::clone(&lifecycle),
            store,
            quota,
            write_permits: Arc::new(Semaphore::new(config.max_concurrent_writes)),
            read_permits: Arc::new(Semaphore::new(config.max_concurrent_reads)),
            blocking_permits: Arc::new(Semaphore::new(config.max_blocking_tasks)),
            max_payload_bytes: config.max_payload_bytes,
            request_idle_timeout: Duration::from_secs(config.request_idle_timeout_secs),
            started_at: Instant::now(),
            active_writes: Arc::new(AtomicUsize::new(0)),
            active_reads: Arc::new(AtomicUsize::new(0)),
        };
        let router = build_node_router(state);

        Ok(Self {
            node_id,
            lifecycle,
            router,
            ready,
            tls,
            allow_docker_network_bind: config.allow_docker_network_bind,
            lan_addr: config.private_lan.then_some(config.bind_addr),
            shutdown_grace_secs: config.shutdown_grace_secs,
        })
    }

    /// Returns the persistent [`NodeId`] of this storage node.
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// Returns a clone of the Axum router.
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// Binds to `addr` and serves HTTP until `shutdown_rx` triggers, then drains cleanly
    /// while retaining [`NodeLocks`] until all active operations finish.
    pub async fn serve_until(
        self,
        addr: SocketAddr,
        shutdown_rx: oneshot::Receiver<()>,
    ) -> Result<(SocketAddr, tokio::task::JoinHandle<Result<(), NodeError>>), NodeError> {
        if !self.allow_docker_network_bind
            && !addr.ip().is_loopback()
            && self.lan_addr != Some(addr)
        {
            return Err(NodeError::InvalidInput(
                "node bind_addr must be loopback unless allow_docker_network_bind = true"
                    .to_owned(),
            ));
        }

        let listener = TcpListener::bind(addr).await.map_err(|e| {
            tracing::error!(error = %e, "failed to bind node HTTP listener");
            NodeError::Internal("failed to bind HTTP listener".to_owned())
        })?;
        let local_addr = listener.local_addr().map_err(|e| {
            tracing::error!(error = %e, "failed to read node bound address");
            NodeError::Internal("failed to inspect bound address".to_owned())
        })?;

        let listener = self.tls.listen(listener);
        let router = self.router.clone();
        let ready = Arc::clone(&self.ready);
        let lifecycle = Arc::clone(&self.lifecycle);
        let grace = Duration::from_secs(self.shutdown_grace_secs);

        let handle = tokio::spawn(async move {
            // Retain the runtime Drop guard even if this task is aborted before its first poll.
            let _runtime = self;
            let (grace_tx, grace_rx) = oneshot::channel::<()>();
            let shutdown_requested = Arc::new(AtomicBool::new(false));
            let shutdown_flag = Arc::clone(&shutdown_requested);
            let ready_for_signal = Arc::clone(&ready);
            let lifecycle_for_signal = Arc::clone(&lifecycle);

            let server = std::future::IntoFuture::into_future(
                axum::serve(listener, router).with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                    shutdown_flag.store(true, Ordering::Release);
                    ready_for_signal.store(false, Ordering::Release);
                    lifecycle_for_signal.close_admission();
                    let _ = grace_tx.send(());
                }),
            );
            tokio::pin!(server);
            tokio::pin!(grace_rx);

            let outcome = tokio::select! {
                res = &mut server => {
                    ready.store(false, Ordering::Release);
                    lifecycle.close_admission();
                    if shutdown_requested.load(Ordering::Acquire) {
                        res.map_err(|e| {
                            tracing::error!(error = %e, "node HTTP server exited with error during shutdown");
                            NodeError::Internal("node HTTP server failed during shutdown".to_owned())
                        })
                    } else {
                        match res {
                            Ok(()) => Err(NodeError::Internal("node HTTP server exited unexpectedly".to_owned())),
                            Err(e) => {
                                tracing::error!(error = %e, "node HTTP server exited with error");
                                Err(NodeError::Internal("node HTTP server failed".to_owned()))
                            }
                        }
                    }
                }
                _ = &mut grace_rx => {
                    match tokio::time::timeout(grace, &mut server).await {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => {
                            tracing::error!(error = %e, "node HTTP server exited with error during shutdown");
                            Err(NodeError::Internal("node HTTP server failed during shutdown".to_owned()))
                        }
                        Err(_) => {
                            tracing::warn!(
                                grace_secs = grace.as_secs(),
                                active_operations = lifecycle.active_count(),
                                "node graceful shutdown timeout elapsed"
                            );
                            Ok(())
                        }
                    }
                }
            };

            lifecycle.shutdown_and_release().await;
            outcome
        });

        Ok((local_addr, handle))
    }
}
