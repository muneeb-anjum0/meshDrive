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
use crate::lock::CoordinatorLock;
use crate::metadata::MetadataRepository;
use crate::services::CoordinatorServices;
use crate::storage::LocalPayloadAdapter;

/// Running coordinator instance holding the exclusive singleton lock and state.
pub struct CoordinatorRuntime {
    _lock: CoordinatorLock,
    repo: MetadataRepository,
    services: CoordinatorServices,
    router: Router,
    ready: Arc<AtomicBool>,
    shutdown_grace_secs: u64,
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
        fs::create_dir_all(&config.state_dir).map_err(|e| {
            tracing::error!(error = %e, "failed to create coordinator state_dir");
            CoordinatorError::Internal("failed to create state directory".to_owned())
        })?;

        let lock = CoordinatorLock::acquire(&config.state_dir)?;
        let repo = MetadataRepository::open(
            &config.state_dir,
            config.db_max_connections,
            config.sqlite_busy_timeout_ms,
        )
        .await?;

        let max_payload_bytes = chunk_size
            .as_byte_count()
            .checked_add(ByteCount::new(4096))?;
        let store = LocalPayloadStore::open_development(&config.payload_dir, max_payload_bytes)?;
        let adapter = LocalPayloadAdapter::new(store, config.max_blocking_tasks);

        repo.ensure_cluster_settings(chunk_size).await?;
        let (aborted, retired) = repo.reconcile_on_startup().await?;
        if aborted > 0 || retired > 0 {
            tracing::info!(
                aborted_uploads = aborted,
                retired_claims = retired,
                "startup reconciliation completed"
            );
        }

        let (auth, _generated) =
            AdminCredential::init_or_load(&config.state_dir, config.admin_token.as_ref())?;
        let services = CoordinatorServices::new(repo.clone(), adapter, chunk_size, &config);
        let ready = Arc::new(AtomicBool::new(true));
        let state = AppState {
            services: services.clone(),
            auth,
            ready: Arc::clone(&ready),
        };
        let router = build_router(state);

        Ok(Self {
            _lock: lock,
            repo,
            services,
            router,
            ready,
            shutdown_grace_secs: config.shutdown_grace_secs,
        })
    }

    /// Returns a clone of the Axum router (useful for router-level tests).
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// Returns a reference to the metadata repository.
    #[must_use]
    pub const fn repo(&self) -> &MetadataRepository {
        &self.repo
    }

    /// Returns a reference to coordinator application services.
    #[must_use]
    pub const fn services(&self) -> &CoordinatorServices {
        &self.services
    }

    /// Binds to `addr` and serves HTTP until `shutdown_rx` triggers, then drains cleanly
    /// while keeping the singleton lock held until the pool closes.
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
        let listener = TcpListener::bind(addr).await.map_err(|e| {
            tracing::error!(error = %e, "failed to bind coordinator HTTP listener");
            CoordinatorError::Internal("failed to bind HTTP listener".to_owned())
        })?;
        let local_addr = listener.local_addr().map_err(|e| {
            tracing::error!(error = %e, "failed to read bound address");
            CoordinatorError::Internal("failed to inspect bound address".to_owned())
        })?;

        let router = self.router;
        let ready = self.ready;
        let repo = self.repo;
        let lock = self._lock;
        let grace = Duration::from_secs(self.shutdown_grace_secs);

        let handle = tokio::spawn(async move {
            let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
                ready.store(false, Ordering::Release);
            });

            let res = tokio::time::timeout(grace, server).await;
            repo.close().await;
            drop(lock);
            match res {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => {
                    tracing::error!(error = %e, "HTTP server exited with error");
                    Err(CoordinatorError::Internal("HTTP server failed".to_owned()))
                }
                Err(_) => {
                    tracing::warn!("graceful shutdown timeout elapsed");
                    Ok(())
                }
            }
        });

        Ok((local_addr, handle))
    }
}
