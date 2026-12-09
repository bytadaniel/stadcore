//! Согласование `gzip`-сжатия JSON-ответов по заголовку `Accept-Encoding`.

use super::errors::ApiError;
use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::Serialize;
use std::io::Write;

/// Проверяет, запросил ли клиент `gzip` в `Accept-Encoding`.
pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| {
            raw.split(',')
                .any(|part| part.split(';').next().unwrap_or("").trim() == "gzip")
        })
}

/// Сериализует значение в JSON и сжимает его в `gzip`, если клиент это запросил.
pub fn json_response<T: Serialize>(headers: &HeaderMap, payload: &T) -> Result<Response, ApiError> {
    let json_bytes = serde_json::to_vec(payload)
        .map_err(|err| ApiError::Internal(format!("ошибка сериализации JSON: {err}")))?;

    if !accepts_gzip(headers) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json_bytes))
            .map_err(|err| ApiError::Internal(err.to_string()));
    }

    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(&json_bytes)
        .map_err(|err| ApiError::Internal(format!("ошибка gzip-сжатия: {err}")))?;
    let compressed = encoder
        .finish()
        .map_err(|err| ApiError::Internal(format!("ошибка завершения gzip: {err}")))?;

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_ENCODING, "gzip")
        .body(Body::from(compressed))
        .map_err(|err| ApiError::Internal(err.to_string()))
}
