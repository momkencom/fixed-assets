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
    let actor = require_permission(&state, &headers, Some("users:read")).await?;
    let rows = sqlx::query_as::<_, (Uuid, String, bool)>(
        "SELECT u.id,u.username,u.is_active FROM users u WHERE EXISTS (SELECT 1 FROM user_legal_entities target JOIN user_legal_entities actor ON actor.legal_entity_id=target.legal_entity_id WHERE target.user_id=u.id AND actor.user_id=$1) ORDER BY u.username LIMIT 500",
    )
    .bind(actor.id)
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


#[cfg(test)]
mod database_tests {
    use super::*;
    use axum::extract::State;
    use chrono::{Duration, Utc};
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn user_list_is_limited_to_the_callers_legal_entities(pool: PgPool) {
        let actor_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('entity_a_admin','unused') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        let role_id: Uuid =
            sqlx::query_scalar("SELECT id FROM roles WHERE name='administrator'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
            .bind(actor_id)
            .bind(role_id)
            .execute(&pool)
            .await
            .unwrap();

        let entity_a: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('ENTITY_A','Entity A') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let entity_b: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('ENTITY_B','Entity B') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let visible_user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('visible_user','unused') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let hidden_user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('hidden_user','unused') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        for (user_id, entity_id) in [
            (actor_id, entity_a),
            (visible_user, entity_a),
            (hidden_user, entity_b),
        ] {
            sqlx::query(
                "INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)",
            )
            .bind(user_id)
            .bind(entity_id)
            .execute(&pool)
            .await
            .unwrap();
        }

        let token = Uuid::new_v4().to_string();
        let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(actor_id)
            .bind(token_hash)
            .bind(Utc::now() + Duration::hours(1))
            .execute(&pool)
            .await
            .unwrap();

        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );

        let result = list_users(State(state), headers).await.unwrap();
        let ids: Vec<Uuid> = result.0.into_iter().map(|user| user.id).collect();
        assert!(ids.contains(&actor_id));
        assert!(ids.contains(&visible_user));
        assert!(!ids.contains(&hidden_user));
    }
}
