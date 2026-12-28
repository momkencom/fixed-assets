use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("configuration error: {0}")]
    Configuration(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("internal error")]
    Internal,
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "Authentication required".into()),
            Self::Forbidden => (StatusCode::FORBIDDEN, "Permission denied".into()),
            Self::NotFound => (StatusCode::NOT_FOUND, "Resource not found".into()),
            Self::Validation(m) => (StatusCode::BAD_REQUEST, m),
            Self::Configuration(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
            Self::Database(e) => {
                tracing::error!(%e,"database operation failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "A database operation failed".into(),
                )
            }
            Self::Migration(e) => {
                tracing::error!(%e,"database migration failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Database migration failed".into(),
                )
            }
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal server error".into(),
            ),
        };
        (status, Json(json!({"error":message}))).into_response()
    }
}
