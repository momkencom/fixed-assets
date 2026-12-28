use crate::{
    auth::{ensure_origin, require_permission},
    db::AppState,
    error::ApiError,
};
use argon2::{
    password_hash::{PasswordHasher, SaltString},
    Argon2,
};
use axum::{extract::State, http::HeaderMap, Json};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct CreateUserInput {
    username: String,
    password: String,
    role: String,
    #[serde(default)]
    legal_entity_ids: Vec<Uuid>,
}
#[derive(Serialize)]
pub struct UserSummary {
    id: Uuid,
    username: String,
    is_active: bool,
}

pub async fn create_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateUserInput>,
) -> Result<Json<UserSummary>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("users:write")).await?;
    let username = input.username.trim().to_lowercase();
    if !(3..=80).contains(&username.len()) || input.password.len() < 12 {
        return Err(ApiError::Validation(
            "username must be 3-80 characters and password at least 12 characters".into(),
        ));
    }

    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| ApiError::Internal)?
        .to_string();

    let mut tx = state.pool.begin().await?;
    let user_id: Uuid =
        sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES($1,$2) RETURNING id")
            .bind(&username)
            .bind(hash)
            .fetch_one(&mut *tx)
            .await?;

    let assigned = sqlx::query(
        "INSERT INTO user_roles(user_id,role_id) SELECT $1,id FROM roles WHERE name=$2",
    )
    .bind(user_id)
    .bind(input.role.trim())
    .execute(&mut *tx)
    .await?;
    if assigned.rows_affected() == 0 {
        return Err(ApiError::Validation("unknown role".into()));
    }

    for entity_id in input.legal_entity_ids {
        let allowed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
        )
        .bind(actor.id)
        .bind(entity_id)
        .fetch_one(&mut *tx)
        .await?;
        if !allowed {
            return Err(ApiError::Forbidden);
        }
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(user_id)
            .bind(entity_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(Json(UserSummary {
        id: user_id,
        username,
        is_active: true,
    }))
}

pub async fn list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<UserSummary>>, ApiError> {
    require_permission(&state, &headers, Some("users:read")).await?;
    let rows = sqlx::query_as::<_, (Uuid, String, bool)>(
        "SELECT id,username,is_active FROM users ORDER BY username LIMIT 500",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| UserSummary {
                id: row.0,
                username: row.1,
                is_active: row.2,
            })
            .collect(),
    ))
}
