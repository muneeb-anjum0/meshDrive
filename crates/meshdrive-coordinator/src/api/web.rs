//! Opt-in HTTPS console. Cookie authority is confined to this small route set.
use super::*;
use crate::config::WebConfig;
use axum::http::Method;
use axum::routing::any;
use meshdrive_protocol::{ErrorCode, ErrorResponse};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const ABSOLUTE: u64 = 8 * 3600;
const LIMIT: usize = 16;
const COOKIE: &str = "__Host-meshdrive";

impl WebConfig {
    fn idle(&self) -> Duration {
        Duration::from_secs(self.idle_seconds.unwrap_or(900))
    }

    pub(crate) fn validate(&self, secure: bool) -> Result<(), CoordinatorError> {
        let canonical = reqwest::Url::parse(&self.origin).is_ok_and(|u| {
            u.scheme() == "https" && u.origin().ascii_serialization() == self.origin
        });
        if !secure
            || !canonical
            || !self.root.is_absolute()
            || !self.root.join("index.html").is_file()
            || !(1..=ABSOLUTE).contains(&self.idle().as_secs())
        {
            return Err(CoordinatorError::InvalidInput("web requires secure TLS, canonical HTTPS origin, absolute built root and valid idle timeout".into()));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Console {
    config: WebConfig,
    state: AppState,
    sessions: Arc<Mutex<Sessions>>,
}

#[derive(Default)]
struct Sessions(HashMap<Uuid, Lease>);
struct Lease {
    idle: Instant,
    end: Instant,
}

impl Sessions {
    fn clean(&mut self, now: Instant) {
        self.0.retain(|_, s| now < s.idle && now < s.end);
    }
    fn create(&mut self, old: Option<Uuid>, now: Instant, ttl: Duration) -> Option<Uuid> {
        self.clean(now);
        if let Some(id) = old {
            self.0.remove(&id);
        }
        if self.0.len() >= LIMIT {
            return None;
        }
        let id = Uuid::new_v4();
        self.0.insert(
            id,
            Lease {
                idle: now + ttl,
                end: now + Duration::from_secs(ABSOLUTE),
            },
        );
        Some(id)
    }
    fn remaining(
        &mut self,
        id: Uuid,
        now: Instant,
        ttl: Duration,
        renew: bool,
    ) -> Option<Duration> {
        self.clean(now);
        let session = self.0.get_mut(&id)?;
        if renew {
            session.idle = now + ttl;
        }
        Some(session.idle.min(session.end) - now)
    }
}

fn cookie(headers: &HeaderMap) -> Option<Uuid> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE);
    let (_, value) = values.next()?;
    if values.next().is_some() {
        return None;
    }
    Uuid::parse_str(value).ok()
}

fn failure(status: StatusCode, code: ErrorCode, message: &str) -> Response {
    (
        status,
        Json(ErrorResponse::new(
            code,
            message,
            Uuid::new_v4().to_string(),
        )),
    )
        .into_response()
}

fn unauthorized() -> Response {
    failure(
        StatusCode::UNAUTHORIZED,
        ErrorCode::Unauthorized,
        "Sign in required",
    )
}

fn session_response(id: Option<Uuid>, remaining: Duration) -> Response {
    let mut response =
        Json(serde_json::json!({"remaining_ms":remaining.as_millis()})).into_response();
    if let Some(id) = id {
        let value = format!("{COOKIE}={id}; Secure; HttpOnly; SameSite=Strict; Path=/");
        if let Ok(header) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(header::SET_COOKIE, header);
        }
    }
    response
}

async fn login(State(console): State<Console>, headers: HeaderMap) -> Response {
    let mut auth = headers.get_all(header::AUTHORIZATION).iter();
    let bearer = auth
        .next()
        .filter(|_| auth.next().is_none())
        .and_then(|v| v.to_str().ok());
    if console
        .state
        .auth
        .verify_authorization_header(bearer)
        .is_err()
    {
        return unauthorized();
    }
    let ttl = console.config.idle();
    let mut sessions = console.sessions.lock().unwrap_or_else(|p| p.into_inner());
    match sessions.create(cookie(&headers), Instant::now(), ttl) {
        Some(id) => session_response(Some(id), ttl),
        None => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::ServiceUnavailable,
            "Session limit reached",
        ),
    }
}

async fn logout(State(console): State<Console>, headers: HeaderMap) -> Response {
    if let Some(id) = cookie(&headers) {
        console
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .0
            .remove(&id);
    }
    (
        [(
            header::SET_COOKIE,
            "__Host-meshdrive=; Max-Age=0; Secure; HttpOnly; SameSite=Strict; Path=/",
        )],
        Json(serde_json::json!({"remaining_ms":0})),
    )
        .into_response()
}

impl Console {
    fn validate_session(&self, headers: &HeaderMap, renew: bool) -> Option<Duration> {
        let id = cookie(headers)?;
        self.sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remaining(id, Instant::now(), self.config.idle(), renew)
    }
}

async fn current(State(console): State<Console>, headers: HeaderMap) -> Response {
    console
        .validate_session(&headers, false)
        .map_or_else(unauthorized, |ttl| session_response(None, ttl))
}

async fn check_session(State(console): State<Console>, req: Request, next: Next) -> Response {
    if console.validate_session(req.headers(), true).is_none() {
        return unauthorized();
    }
    next.run(req).await
}

fn allowed(headers: &HeaderMap, method: &Method, origin: &str) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let valid = match origins.next() {
        Some(value) => value == origin && origins.next().is_none(),
        None => method == Method::GET || method == Method::HEAD,
    };
    valid
        && headers.get("x-meshdrive-browser").is_some_and(|v| v == "1")
        && headers
            .get("sec-fetch-site")
            .is_none_or(|v| v == "same-origin")
}

async fn browser(State(console): State<Console>, mut req: Request, next: Next) -> Response {
    if !allowed(req.headers(), req.method(), &console.config.origin) {
        return failure(
            StatusCode::FORBIDDEN,
            ErrorCode::InvalidInput,
            "Same-origin request required",
        );
    }
    if !console.state.ready.load(Ordering::Acquire) {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::ServiceUnavailable,
            "Coordinator unavailable",
        );
    }
    if req.uri().path().ends_with("/session")
        && axum::body::to_bytes(std::mem::take(req.body_mut()), 0)
            .await
            .is_err()
    {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::PayloadTooLarge,
            "Session requests have no body",
        );
    }
    next.run(req).await
}

async fn serve(State(console): State<Console>, req: Request) -> Response {
    let path = req.uri().path();
    let (file, mime) = if let Some(name) = path.strip_prefix("/console/assets/") {
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return StatusCode::NOT_FOUND.into_response();
        }
        let mime = if name.ends_with(".js") {
            "text/javascript"
        } else if name.ends_with(".css") {
            "text/css"
        } else {
            return StatusCode::NOT_FOUND.into_response();
        };
        (console.config.root.join("assets").join(name), mime)
    } else {
        (
            console.config.root.join("index.html"),
            "text/html; charset=utf-8",
        )
    };
    match tokio::fs::read(file).await {
        Ok(body) => ([(header::CONTENT_TYPE, mime)], body).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn protect(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"));
    response
}

pub(crate) fn routes(state: AppState, config: WebConfig) -> Router {
    let console = Console {
        state: state.clone(),
        config,
        sessions: Default::default(),
    };
    let data = Router::new()
        .route("/cluster", get(cluster_summary))
        .route("/files", get(list_files).post(upload_file))
        .route(
            "/files/{id}",
            get(inspect_file).patch(rename_file).delete(delete_file),
        )
        .route("/files/{id}/verify", post(verify_file))
        .route("/nodes", get(list_nodes).post(enroll_node))
        .route("/nodes/{id}", get(get_node))
        .route("/transfers", get(list_transfers))
        .route("/transfers/{id}", get(get_transfer))
        .merge(crate::recovery_api::routes())
        .route("/files/{id}/download", get(download_file))
        .route_layer(middleware::from_fn_with_state(
            console.clone(),
            check_session,
        ))
        .with_state(state);
    let api = Router::new()
        .route("/session", get(current).post(login).delete(logout))
        .with_state(console.clone())
        .merge(data)
        .fallback(any(|| async {
            failure(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                "Unknown browser operation",
            )
        }))
        .method_not_allowed_fallback(|| async {
            failure(
                StatusCode::METHOD_NOT_ALLOWED,
                ErrorCode::InvalidInput,
                "Unsupported method",
            )
        })
        .layer(middleware::from_fn_with_state(console.clone(), browser))
        .layer(middleware::from_fn(inject_request_id));
    Router::new()
        .route("/console", get(serve))
        .route("/console/", get(serve))
        .route("/console/{*path}", get(serve))
        .with_state(console)
        .nest("/browser", api)
        .layer(middleware::from_fn(protect))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_does_not_extend_idle_and_activity_cannot_extend_absolute_expiry() {
        let mut sessions = Sessions::default();
        let now = Instant::now();
        let ttl = Duration::from_secs(10);
        let Some(id) = sessions.create(None, now, ttl) else {
            unreachable!()
        };
        assert_eq!(
            sessions.remaining(id, now + ttl / 2, ttl, false),
            Some(ttl / 2)
        );
        assert!(sessions.remaining(id, now + ttl, ttl, true).is_none());
        let max = Duration::from_secs(ABSOLUTE);
        let Some(id) = sessions.create(None, now, max) else {
            unreachable!()
        };
        assert_eq!(
            sessions.remaining(id, now + max / 2, max, true),
            Some(max / 2)
        );
        assert!(sessions.remaining(id, now + max, max, false).is_none());
    }

    #[test]
    fn sessions_are_bounded_rotated_and_reclaimed() {
        let mut sessions = Sessions::default();
        let now = Instant::now();
        let ttl = Duration::from_secs(10);
        let first = sessions.create(None, now, ttl);
        for _ in 1..LIMIT {
            assert!(sessions.create(None, now, ttl).is_some());
        }
        assert!(sessions.create(None, now, ttl).is_none());
        assert_ne!(sessions.create(first, now, ttl), first);
        assert!(first.is_some_and(|id| !sessions.0.contains_key(&id)));
        assert!(sessions.create(None, now + ttl, ttl).is_some());
        assert_eq!(sessions.0.len(), 1);
    }

    #[test]
    fn mutations_require_origin_and_browser_header() {
        let mut headers = HeaderMap::new();
        let origin = "https://example.org";
        headers.insert(header::ORIGIN, HeaderValue::from_static(origin));
        assert!(!allowed(&headers, &Method::POST, origin));
        headers.insert("x-meshdrive-browser", HeaderValue::from_static("1"));
        assert!(allowed(&headers, &Method::POST, origin));
        assert!(!allowed(
            &headers,
            &Method::DELETE,
            "https://other.example.org"
        ));
        headers.remove(header::ORIGIN);
        assert!(!allowed(&headers, &Method::POST, origin));
        assert!(allowed(&headers, &Method::GET, origin));
    }
}
