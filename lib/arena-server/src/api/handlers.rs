//! HTTP и WebSocket обработчики `arena-server`.

use super::compression::json_response;
use super::errors::ApiError;
use super::middleware::AuthToken;
use crate::engine::{ArenaPhase, CommandError, GameEngine};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Extension, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub game: String,
    pub phase: ArenaPhase,
    pub tick: u64,
    pub seed: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ResetRequest {
    pub seed: Option<String>,
    pub config: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct RestoreRequest {
    pub world_state: Value,
    pub tick: Option<u64>,
    pub seed: Option<String>,
    pub auto_start: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct RollbackRequest {
    pub tick: u64,
}

/// `GET /health` — состояние сервера, текущей игры и фазы раунда.
pub async fn get_health(State(engine): State<GameEngine>) -> Json<HealthResponse> {
    let snap = engine.snapshot();
    Json(HealthResponse {
        status: "ok",
        game: snap.game,
        phase: snap.phase,
        tick: snap.tick,
        seed: snap.seed,
    })
}

/// `GET /api/v1/state` — чтение текущего полного снимка арены (с поддержкой gzip).
pub async fn get_state(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `POST /api/v1/lobby/join` — регистрация игрока в текущей арене.
pub async fn post_lobby_join(
    State(engine): State<GameEngine>,
    Extension(AuthToken(player_id)): Extension<AuthToken>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    engine.join_player(&player_id)?;
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `POST /api/v1/move` — приём команды игрока и возврат полного снимка арены.
pub async fn post_move(
    State(engine): State<GameEngine>,
    Extension(AuthToken(player_id)): Extension<AuthToken>,
    headers: HeaderMap,
    Json(command): Json<Value>,
) -> Result<Response, ApiError> {
    engine.submit_command(player_id, command)?;
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `GET /api/arena` — состояние мира DatsEscape для игрока (авто-вход).
pub async fn get_datsescape_arena(
    State(engine): State<GameEngine>,
    Extension(AuthToken(player_id)): Extension<AuthToken>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if engine.phase() == ArenaPhase::Finished {
        return game_json(
            &headers,
            StatusCode::BAD_REQUEST,
            serde_json::json!({"error":"game service not found","errCode":2}),
        );
    }
    if engine.phase() == ArenaPhase::Lobby {
        let _ = engine.start_round();
    }
    engine.join_player(&player_id)?;

    let snap = engine.snapshot_for(Some(&player_id))?;
    json_response(&headers, &snap)
}

/// `POST /api/move` — совместимый с `Snake3D API` / `DatsEscape API` маршрут (авто-вход, команды, персонализированный ответ).
pub async fn post_snake3d_move(
    State(engine): State<GameEngine>,
    Extension(AuthToken(player_id)): Extension<AuthToken>,
    headers: HeaderMap,
    command: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let datsescape = engine.game_id() == "stadescape";
    let command = match command {
        Ok(Json(v)) => v,
        Err(e) if datsescape => {
            return game_json(
                &headers,
                StatusCode::BAD_REQUEST,
                serde_json::json!({"code":0,"errors":[e.body_text()]}),
            )
        }
        Err(e) => return Err(ApiError::BadRequest(e.body_text())),
    };
    if datsescape {
        if let Err(e) =
            serde_json::from_value::<crate::worlds::datsescape::DatsEscapeCommand>(command.clone())
        {
            return game_json(
                &headers,
                StatusCode::BAD_REQUEST,
                serde_json::json!({"code":0,"errors":[e.to_string()]}),
            );
        }
        let (status, errors) = match engine.submit_command(player_id, command) {
            Ok(()) => (StatusCode::OK, vec![]),
            Err(CommandError::AlreadySubmitted(_)) => (
                StatusCode::OK,
                vec!["command already submitted this turn".to_string()],
            ),
            Err(CommandError::InvalidCommand(s)) => (StatusCode::OK, vec![s]),
            Err(CommandError::RoundNotRunning) => (
                StatusCode::BAD_REQUEST,
                vec!["round is not running".to_string()],
            ),
        };
        return game_json(
            &headers,
            status,
            serde_json::json!({"code":0,"errors":errors}),
        );
    }
    if engine.phase() == ArenaPhase::Lobby {
        let _ = engine.start_round();
    }
    engine.join_player(&player_id)?;

    let has_commands = command
        .get("snakes")
        .or_else(|| command.get("mice"))
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    if has_commands {
        engine.submit_command(player_id.clone(), command)?;
    }

    let snap = engine.snapshot_for(Some(&player_id))?;
    json_response(&headers, &snap)
}

fn game_json(
    headers: &HeaderMap,
    status: StatusCode,
    payload: Value,
) -> Result<Response, ApiError> {
    let mut response = json_response(headers, &payload)?;
    *response.status_mut() = status;
    Ok(response)
}

/// `GET /api/rounds` — расписание локального раунда (`swagger.RoundListResponse`).
pub async fn get_snake3d_rounds(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let snap = engine.snapshot();
    let status = match snap.phase {
        ArenaPhase::Running => "active",
        ArenaPhase::Lobby => "pending",
        ArenaPhase::Finished => "finished",
    };
    let payload = serde_json::json!({
        "eventId": "local",
        "now": "2026-01-01T00:00:00Z",
        "rounds": [{
            "name": format!("Local {}", snap.game),
            "startAt": "2026-01-01T00:00:00Z",
            "endAt": "2026-01-01T01:00:00Z",
            "duration": engine.config().round_seconds.unwrap_or(3600),
            "repeat": 1,
            "status": status
        }]
    });
    let payload = if snap.game == "stadescape" {
        let start = engine.round_started_unix();
        serde_json::json!({"eventId":"local","now":crate::primitives::time::utc_now(),"rounds":[{
            "name":format!("stadescape-{}",snap.seed),"startAt":crate::primitives::time::format_utc(start),
            "endAt":crate::primitives::time::format_utc(start+engine.round_duration_ms().div_ceil(1000)),
            "duration":engine.round_duration_ms()as f64/1000.0,"repeat":1,"status":status
        }]})
    } else {
        payload
    };
    json_response(&headers, &payload)
}

/// `GET /api/logs` — логи игрока (`Snake3D API`).
pub async fn get_snake3d_logs(
    State(engine): State<GameEngine>,
    Extension(AuthToken(pid)): Extension<AuthToken>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let mut logs = engine.player_logs(&pid);
    if let Some(items) = logs.as_array_mut() {
        for item in items {
            if let Some(seconds) = item["time"].as_u64() {
                item["time"] = serde_json::json!(crate::primitives::time::format_utc(
                    engine.round_started_unix() + seconds
                ));
            }
        }
    }
    json_response(&headers, &logs)
}

/// `GET /stats` — статистика локального раунда (`Snake3D API`).
pub async fn get_snake3d_stats(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let snap = engine.snapshot();
    if snap.game == "stadescape" {
        let summary = engine.world_summary()?;
        let players = summary["players"].as_array().cloned().unwrap_or_default();
        return json_response(
            &headers,
            &serde_json::json!({"achieves":[],"realms":{"local":{"game":"stadescape","players":players}},"total":{"players":players}}),
        );
    }
    let payload = serde_json::json!({
        "achieves": [],
        "realms": {
            "local": {
                "game": snap.game,
                "realm": "local",
                "startedAt": "2026-01-01T00:00:00Z",
                "players": []
            }
        },
        "total": { "players": [] }
    });
    json_response(&headers, &payload)
}

/// `POST /api/v1/admin/start` — перевод арены из `Lobby` в `Running`.
pub async fn post_admin_start(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    engine.start_round()?;
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `POST /api/v1/admin/stop` — принудительное завершение раунда (`Running -> Finished`).
pub async fn post_admin_stop(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    engine.stop_round()?;
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `POST /api/v1/admin/reset` — сброс раунда с опциональной сменой `seed` и `config`.
pub async fn post_admin_reset(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
    body: Option<Json<ResetRequest>>,
) -> Result<Response, ApiError> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    engine.reset_round(req.seed, req.config)?;
    let snap = engine.snapshot();
    json_response(&headers, &snap)
}

/// `POST /api/v1/admin/restore` — инъекция внешнего снимка состояния в локальный мир.
pub async fn post_admin_restore(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
    Json(req): Json<RestoreRequest>,
) -> Result<Response, ApiError> {
    let snap = engine.restore_state(req.world_state, req.tick, req.seed, req.auto_start)?;
    json_response(&headers, &snap)
}

/// `POST /api/v1/admin/rollback` — откат локальной симуляции к сохранённому чекпоинту.
pub async fn post_admin_rollback(
    State(engine): State<GameEngine>,
    headers: HeaderMap,
    Json(req): Json<RollbackRequest>,
) -> Result<Response, ApiError> {
    let snap = engine.rollback_to_tick(req.tick)?;
    json_response(&headers, &snap)
}

/// `GET /stream/visualizer` — WebSocket-поток снимков арены для визуализатора.
pub async fn ws_visualizer(ws: WebSocketUpgrade, State(engine): State<GameEngine>) -> Response {
    ws.on_upgrade(move |socket| handle_visualizer_socket(socket, engine))
}

async fn handle_visualizer_socket(mut socket: WebSocket, engine: GameEngine) {
    let mut rx = engine.subscribe();

    if send_snapshot(&mut socket, &engine).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            changed = rx.changed() => {
                if changed.is_err() {
                    break;
                }
                if send_snapshot(&mut socket, &engine).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        debug!(error = %err, "WS клиент отключился с ошибкой");
                        break;
                    }
                }
            }
        }
    }
}

async fn send_snapshot(socket: &mut WebSocket, engine: &GameEngine) -> Result<(), ()> {
    let snap = engine.snapshot();
    let text = serde_json::to_string(&snap).map_err(|_| ())?;
    socket
        .send(Message::Text(text.into()))
        .await
        .map_err(|_| ())
}
