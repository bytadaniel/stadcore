//! Сетевой интерфейс HTTP REST API и WebSocket (FE-003).

pub mod compression;
pub mod errors;
pub mod handlers;
pub mod middleware;

pub use errors::ApiError;
pub use middleware::{
    auth_and_rate_limit_middleware, AuthToken, TokenRateLimiter, AUTH_HEADER_NAME,
};

use crate::engine::GameEngine;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, post};
use axum::Router;

/// Настройки маршрутизатора и ограничений API.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// Максимум HTTP-запросов в секунду на один `X-Auth-Token`.
    pub rate_limit_per_sec: usize,
    /// Опциональный дополнительный путь для маршрута команды (например, `/play/escape/move`).
    pub custom_move_path: Option<String>,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            rate_limit_per_sec: 5,
            custom_move_path: None,
        }
    }
}

/// Конструирует маршрутизатор Axum с auth/rate-limit middleware, gzip и WS.
pub fn create_api_router(engine: GameEngine, api_config: ApiConfig) -> Router {
    let datsescape = engine.snapshot().game == "stadescape";
    let limiter = TokenRateLimiter::new(if datsescape {
        3
    } else {
        api_config.rate_limit_per_sec
    });

    let mut protected_player_routes = Router::new()
        .route("/api/v1/lobby/join", post(handlers::post_lobby_join))
        .route("/api/v1/move", post(handlers::post_move))
        .route("/api/arena", get(handlers::get_datsescape_arena))
        .route("/api/move", post(handlers::post_snake3d_move))
        .route("/api/rounds", get(handlers::get_snake3d_rounds))
        .route("/api/logs", get(handlers::get_snake3d_logs))
        .route("/stats", get(handlers::get_snake3d_stats));

    if let Some(custom_path) = api_config.custom_move_path.as_deref() {
        let normalized = if custom_path.starts_with('/') {
            custom_path.to_string()
        } else {
            format!("/{custom_path}")
        };
        if normalized != "/api/v1/move" {
            protected_player_routes =
                protected_player_routes.route(&normalized, post(handlers::post_move));
        }
    }

    let protected_player_routes = if datsescape {
        protected_player_routes.route_layer(from_fn_with_state(
            limiter,
            middleware::datsescape_auth_and_rate_limit,
        ))
    } else {
        protected_player_routes
            .route_layer(from_fn_with_state(limiter, auth_and_rate_limit_middleware))
    };

    Router::new()
        .route("/health", get(handlers::get_health))
        .route("/api/v1/state", get(handlers::get_state))
        .route("/api/v1/admin/start", post(handlers::post_admin_start))
        .route("/api/v1/admin/stop", post(handlers::post_admin_stop))
        .route("/api/v1/admin/reset", post(handlers::post_admin_reset))
        .route("/api/v1/admin/restore", post(handlers::post_admin_restore))
        .route(
            "/api/v1/admin/rollback",
            post(handlers::post_admin_rollback),
        )
        .route("/stream/visualizer", get(handlers::ws_visualizer))
        .merge(protected_player_routes)
        .with_state(engine)
}
