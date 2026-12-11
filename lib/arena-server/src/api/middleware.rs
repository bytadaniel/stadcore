//! Middleware авторизации (`X-Auth-Token`) и per-token rate limiter.

use super::errors::ApiError;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub const AUTH_HEADER_NAME: &str = "X-Auth-Token";

/// Извлечённый из заголовка токен игрока/команды.
#[derive(Debug, Clone)]
pub struct AuthToken(pub String);

/// Потокобезопасный ограничитель частоты запросов на токен (sliding window 1s).
#[derive(Clone)]
pub struct TokenRateLimiter {
    max_per_window: usize,
    window: Duration,
    buckets: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl TokenRateLimiter {
    pub fn new(max_per_second: usize) -> Self {
        Self {
            max_per_window: max_per_second.max(1),
            window: Duration::from_secs(1),
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn check_and_record(&self, token: &str) -> bool {
        let now = Instant::now();
        let mut guard = self.buckets.lock();
        let deque = guard.entry(token.to_string()).or_default();
        while let Some(&front) = deque.front() {
            if now.duration_since(front) >= self.window {
                deque.pop_front();
            } else {
                break;
            }
        }
        if deque.len() >= self.max_per_window {
            return false;
        }
        deque.push_back(now);
        true
    }
}

pub fn extract_auth_token(headers: &HeaderMap) -> Result<String, ApiError> {
    let raw = headers
        .get(AUTH_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            ApiError::Unauthorized(format!("отсутствует или пуст заголовок {AUTH_HEADER_NAME}"))
        })?;
    Ok(raw.to_string())
}

/// Проверяет `X-Auth-Token` и применяет per-token rate limit до вызова хендлера.
pub async fn auth_and_rate_limit_middleware(
    State(limiter): State<TokenRateLimiter>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = extract_auth_token(request.headers())?;
    if !limiter.check_and_record(&token) {
        return Err(ApiError::TooManyRequests(
            "превышен лимит запросов для токена".to_string(),
        ));
    }
    request.extensions_mut().insert(AuthToken(token));
    Ok(next.run(request).await)
}

/// Gateway envelopes used by the DatsEscape API, independent of engine errors.
pub async fn datsescape_auth_and_rate_limit(
    State(limiter): State<TokenRateLimiter>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = match extract_auth_token(request.headers()) {
        Ok(token) => token,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({"error":"token is required","errCode":1})),
            )
                .into_response()
        }
    };
    if !limiter.check_and_record(&token) {
        let mut response = (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({"error":"rate limit exceeded","errCode":3})),
        )
            .into_response();
        response
            .headers_mut()
            .insert("retry-after", "1".parse().unwrap());
        response.headers_mut().insert(
            "x-ratelimit-limit",
            limiter.max_per_window.to_string().parse().unwrap(),
        );
        return response;
    }
    // Runtime samples and observer snapshots must not contain the input token.
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut hash);
    request
        .extensions_mut()
        .insert(AuthToken(format!("local-team-{:016x}", hash.finish())));
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        "x-ratelimit-limit",
        limiter.max_per_window.to_string().parse().unwrap(),
    );
    response
}
