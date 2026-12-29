//! Coordinator startup sequence, reconciliation, HTTP server lifecycle, and graceful shutdown.

use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use meshdrive_core::ByteCount;
use meshdrive_storage::LocalPayloadStore;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::api::{AppState, build_router};
use crate::auth::AdminCredential;
use crate::config::CoordinatorConfig;
use crate::error::CoordinatorError;
use crate::lock::{CoordinatorLock, LifecycleController};
use crate::metadata::MetadataRepository;
use crate::services::CoordinatorServices;
use crate::storage::{LocalPayloadAdapter, PayloadTransport};

/// Running coordinator instance holding the exclusive singleton lock and state.
pub struct CoordinatorRuntime {
    tracker: Arc<LifecycleController>,
    recovery: Option<(
        Arc<crate::cluster::RemoteAdapter>,
        crate::config::RecoveryPolicy,
    )>,
    repo: MetadataRepository,
    services: CoordinatorServices,
    router: Router,
    ready: Arc<AtomicBool>,
    tls: meshdrive_protocol::tls::Server,
    allow_docker_network_bind: bool,
    storage_mode: crate::config::StorageMode,
    health_poll_interval_secs: u64,
    shutdown_grace_secs: u64,
}

impl Drop for CoordinatorRuntime {
    fn drop(&mut self) {
        self.tracker.close_admission();
        self.ready.store(false, Ordering::Release);
    }
}

impl CoordinatorRuntime {
    /// Initializes the coordinator following the ordered startup sequence:
    /// 1. Validate config
    /// 2. Prepare state directory
    /// 3. Acquire exclusive singleton lock
    /// 4. Open SQLite (WAL + FULL + FK) & run migrations
    /// 5. Initialize local payload store
    /// 6. Validate cluster settings
    /// 7. Reconcile interrupted uploads & creation claims
    /// 8. Initialize auth & services
    /// 9. Mark service ready
    pub async fn start(
        config: CoordinatorConfig,
        allow_small_test_chunks: bool,
    ) -> Result<Self, CoordinatorError> {
        let chunk_size = config.validate(allow_small_test_chunks)?;
        if let Some(web) = &config.web {
            web.validate(config.tls.is_some() && !config.development_mode)?;
        }
        let tls = meshdrive_protocol::tls::Server::load(config.tls.as_ref())
            .map_err(|_| CoordinatorError::InvalidInput("invalid TLS identity".into()))?;
        fs::create_dir_all(&config.state_dir).map_err(|e| {
            tracing::error!(error = %e, "failed to create coordinator state_dir");
            CoordinatorError::Internal("failed to create state directory".to_owned())
        })?;

        let lock = CoordinatorLock::acquire(&config.state_dir)?;
        let tracker = LifecycleController::new(lock);
        let cipher = config
            .master_key_file
            .as_deref()
            .map(|path| crate::crypto::Cipher::load(path, config.chunk_size_bytes).map(Arc::new))
            .transpose()?;
        let repo = MetadataRepository::open(
            &config.state_dir,
            config.db_max_connections,
            config.sqlite_busy_timeout_ms,
        )
        .await?;

        let max_payload_bytes = chunk_size
            .as_byte_count()
            .checked_add(ByteCount::new(4096))?;
        let mut recovery = None;
        let adapter: Arc<dyn PayloadTransport> = match config.storage_mode {
            crate::config::StorageMode::LocalDevelopment => {
                let store =
                    LocalPayloadStore::open_development(&config.payload_dir, max_payload_bytes)?;
                Arc::new(LocalPayloadAdapter::new(
                    store,
                    config.max_blocking_tasks,
                    Arc::clone(&tracker),
                ))
            }
            crate::config::StorageMode::RemoteCluster => {
                let remote = Arc::new(crate::cluster::RemoteAdapter {
                    cipher: cipher.clone(),
                    stripes: (0..64).map(|_| tokio::sync::Mutex::new(())).collect(),
                    permits: Arc::new(tokio::sync::Semaphore::new(16)),
                    tracker: Arc::clone(&tracker),
                    stale_secs: config.health_stale_after_secs,
                    repo: repo.clone(),
                    client: crate::cluster::RemoteNodeClient::configured(
                        config.node_ca_file.as_deref(),
                        &config.lan_node_endpoints,
                        Duration::from_secs(config.remote_request_timeout_secs),
                        max_payload_bytes.as_u64(),
                    )?,
                    allow_docker: config.allow_docker_node_endpoints,
                    credentials: config.state_dir.join("credentials"),
                });
                if cipher.is_some() {
                    recovery = Some((remote.clone(), config.recovery));
                }
                remote
            }
        };
        repo.bind_security(
            chunk_size,
            config.storage_mode,
            cipher.as_ref().map(|key| key.id.as_str()),
        )
        .await?;
        let (aborted, retired) = repo.reconcile_on_startup().await?;
        if aborted > 0 || retired > 0 {
            tracing::info!(
                aborted_uploads = aborted,
                retired_claims = retired,
                "startup reconciliation completed"
            );
        }

        sqlx::query("UPDATE recovery_policy SET stale=?,grace=?")
            .bind(i64::try_from(config.health_stale_after_secs).unwrap_or(30))
            .bind(i64::try_from(config.recovery.outage_grace).unwrap_or(300))
            .execute(repo.pool())
            .await?;
        let (auth, generated_token) =
            AdminCredential::init_or_load(&config.state_dir, config.admin_token.as_ref())?;
        if cipher.is_some()
            && let Some(token) = &generated_token
        {
            crate::auth::validate_secure_token(token)?;
        }
        drop(generated_token);
        let services = CoordinatorServices::new(
            cipher,
            repo.clone(),
            adapter,
            Arc::clone(&tracker),
            chunk_size,
            &config,
        )?;
        let ready = Arc::new(AtomicBool::new(true));
        let state = AppState {
            services: services.clone(),
            auth,
            ready: Arc::clone(&ready),
        };
        let mut router = build_router(state.clone());
        if let Some(web) = config.web {
            router = router.merge(crate::api::web::routes(state, web));
        }

        Ok(Self {
            recovery,
            tracker,
            repo,
            services,
            router,
            ready,
            tls,
            allow_docker_network_bind: config.allow_docker_network_bind,
            storage_mode: config.storage_mode,
            health_poll_interval_secs: config.health_poll_interval_secs,
            shutdown_grace_secs: config.shutdown_grace_secs,
        })
    }

    /// Returns a clone of the Axum router (useful for router-level tests).
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// Returns a reference to the metadata repository (test-only).
    #[doc(hidden)]
    #[must_use]
    pub const fn repo(&self) -> &MetadataRepository {
        &self.repo
    }

    /// Returns a reference to coordinator application services.
    #[must_use]
    pub const fn services(&self) -> &CoordinatorServices {
        &self.services
    }

    /// Returns a reference to the authoritative lifecycle controller.
    #[must_use]
    pub const fn tracker(&self) -> &Arc<LifecycleController> {
        &self.tracker
    }

    /// Binds to `addr` and serves HTTP until `shutdown_rx` triggers, then drains cleanly.
    ///
    /// The shutdown grace timer starts only after `shutdown_rx` triggers. If the grace
    /// deadline expires while authoritative operations (including `spawn_blocking` storage
    /// tasks) are still running, singleton ownership (`coordinator.lock`) is retained until
    /// all tracked operations finish and the SQLite pool closes.
    pub async fn serve_until(
        self,
        addr: SocketAddr,
        shutdown_rx: oneshot::Receiver<()>,
    ) -> Result<
        (
            SocketAddr,
            tokio::task::JoinHandle<Result<(), CoordinatorError>>,
        ),
        CoordinatorError,
    > {
        if !self.allow_docker_network_bind && !addr.ip().is_loopback() {
            return Err(CoordinatorError::InvalidInput(
                "coordinator bind_addr must be loopback unless allow_docker_network_bind = true"
                    .to_owned(),
            ));
        }

        let listener = TcpListener::bind(addr).await.map_err(|e| {
            tracing::error!(error = %e, "failed to bind coordinator HTTP listener");
            CoordinatorError::Internal("failed to bind HTTP listener".to_owned())
        })?;
        let local_addr = listener.local_addr().map_err(|e| {
            tracing::error!(error = %e, "failed to read bound address");
            CoordinatorError::Internal("failed to inspect bound address".to_owned())
        })?;

        let listener = self.tls.listen(listener);
        let router = self.router.clone();
        let ready = Arc::clone(&self.ready);
        let repo = self.repo.clone();
        let tracker = Arc::clone(&self.tracker);
        let services = self.services.clone();
        let storage_mode = self.storage_mode;
        let poll_interval = Duration::from_secs(self.health_poll_interval_secs);
        let grace = Duration::from_secs(self.shutdown_grace_secs);

        let handle = tokio::spawn(async move {
            // Retain the runtime Drop guard even if this task is aborted before its first poll.
            let _runtime = self;
            let (grace_tx, grace_rx) = oneshot::channel::<()>();
            let shutdown_requested = Arc::new(AtomicBool::new(false));
            let shutdown_flag = Arc::clone(&shutdown_requested);
            let ready_for_signal = Arc::clone(&ready);
            let tracker_for_signal = Arc::clone(&tracker);
            let (poll_stop_tx, mut poll_stop_rx) = oneshot::channel::<()>();

            let poll_handle = if storage_mode == crate::config::StorageMode::RemoteCluster {
                let poll_services = services.clone();
                Some(tokio::spawn(async move {
                    let mut interval = tokio::time::interval(poll_interval);
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    loop {
                        tokio::select! {
                            _ = &mut poll_stop_rx => break,
                            _ = interval.tick() => {
                                let result = tokio::select! {
                                    _ = &mut poll_stop_rx => break,
                                    result = poll_services.poll_nodes_once() => result,
                                };
                                if let Err(e) = result {
                                    if matches!(e, CoordinatorError::ServiceUnavailable(_)) {
                                        break;
                                    }
                                    tracing::warn!(error = %e, "background node health poll failed");
                                }
                            }
                        }
                    }
                }))
            } else {
                None
            };
            let server = std::future::IntoFuture::into_future(
                axum::serve(listener, router).with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                    shutdown_flag.store(true, Ordering::Release);
                    ready_for_signal.store(false, Ordering::Release);
                    tracker_for_signal.close_admission();
                    let _ = grace_tx.send(());
                }),
            );
            tokio::pin!(server);
            tokio::pin!(grace_rx);

            // Nested futures are cancelled with the driver, before pool shutdown.
            let maintenance = async {
                if let Some((remote, policy)) = &_runtime.recovery {
                    remote.maintain(*policy, &tracker).await;
                }
                std::future::pending::<()>().await;
            };
            let outcome = tokio::select! {
                ()=maintenance=>Err(CoordinatorError::Internal("maintenance stopped".into())),
                res = &mut server => {
                    ready.store(false, Ordering::Release);
                    tracker.close_admission();
                    if shutdown_requested.load(Ordering::Acquire) {
                        match res {
                            Ok(()) => Ok(()),
                            Err(e) => {
                                tracing::error!(error = %e, "HTTP server exited with error during shutdown");
                                Err(CoordinatorError::Internal("HTTP server failed during shutdown".to_owned()))
                            }
                        }
                    } else {
                        match res {
                            Ok(()) => {
                                tracing::error!("HTTP server exited unexpectedly without shutdown signal");
                                Err(CoordinatorError::Internal(
                                    "HTTP server exited unexpectedly".to_owned(),
                                ))
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "HTTP server exited with error");
                                Err(CoordinatorError::Internal("HTTP server failed".to_owned()))
                            }
                        }
                    }
                }
                _ = &mut grace_rx => {
                    match tokio::time::timeout(grace, &mut server).await {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => {
                            tracing::error!(error = %e, "HTTP server exited with error during shutdown");
                            Err(CoordinatorError::Internal("HTTP server failed during shutdown".to_owned()))
                        }
                        Err(_) => {
                            tracing::warn!(
                                grace_secs = grace.as_secs(),
                                active_operations = tracker.active_count(),
                                "graceful shutdown timeout elapsed"
                            );
                            Ok(())
                        }
                    }
                }
            };

            let _ = poll_stop_tx.send(());
            let poll_result = if let Some(ph) = poll_handle {
                ph.await.map_err(|_| {
                    CoordinatorError::Internal("health poller exited abnormally".into())
                })
            } else {
                Ok(())
            };
            // Never release singleton ownership or close SQLite while authoritative
            // async or blocking operations are still running.
            tracker.close_admission();
            tracker.wait_until_idle().await;
            repo.close().await;
            tracker.shutdown_and_release().await;
            outcome.and(poll_result)
        });

        Ok((local_addr, handle))
    }
}
