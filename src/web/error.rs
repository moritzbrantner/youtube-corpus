use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::detectors::DetectorError;

/// A failed request, answered as `{"error": {"message": …}}` by every route.
#[derive(Debug)]
pub(super) struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub(super) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub(super) fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub(super) fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }

    pub(super) fn bad_gateway(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, message)
    }

    pub(super) fn service_unavailable(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, message)
    }

    pub(super) fn internal(error: impl std::fmt::Display) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }

    /// Corpus operations report a missing or foreign record only in their message.
    pub(super) fn corpus(error: anyhow::Error) -> Self {
        let message = error.to_string();
        if message.contains("not found") || message.contains("not part") {
            Self::not_found(message)
        } else {
            Self::internal(message)
        }
    }

    /// Rejected researcher input (`E`) is a bad request; everything else is a corpus error.
    pub(super) fn correction<E>(error: anyhow::Error) -> Self
    where
        E: std::fmt::Display + std::fmt::Debug + Send + Sync + 'static,
    {
        if error.is::<E>() {
            Self::bad_request(error.to_string())
        } else {
            Self::corpus(error)
        }
    }

    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl From<DetectorError> for ApiError {
    fn from(error: DetectorError) -> Self {
        match error {
            DetectorError::NotFound(message) => Self::not_found(message),
            DetectorError::Invalid(message) => Self::bad_request(message),
            DetectorError::Other(error) => Self::internal(format!("{error:#}")),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": { "message": self.message } })),
        )
            .into_response()
    }
}
