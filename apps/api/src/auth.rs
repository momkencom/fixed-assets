use crate::{db::AppState, error::ApiError};
use argon2::{password_hash::PasswordHash, Argon2, PasswordVerifier};
use axum::{
    extract::State,
    http::{header, HeaderMap},
    response::IntoResponse,
    Json,
};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
#[derive(Deserialize)]
pub struct LoginInput {
    username: String,
    password: String,
}
#[derive(Serialize)]
pub struct UserView {
    pub id: Uuid,
    pub username: String,
    pub permissions: Vec<String>,
}
#[derive(Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub username: String,
    pub permissions: Vec<String>,
}
pub fn ensure_origin(headers: &HeaderMap, expected: &str) -> Result<(), ApiError> {
    let origin = headers.get(header::ORIGIN).ok_or(ApiError::Forbidden)?;
    if origin.to_str().map_err(|_| ApiError::Forbidden)? != expected {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}
pub async fn login(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<LoginInput>,
) -> Result<impl IntoResponse, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let row = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,password_hash FROM users WHERE username=$1 AND is_active=TRUE",
    )
    .bind(i.username.trim())
    .fetch_optional(&s.pool)
    .await?;
    let Some((id, hash)) = row else {
        return Err(ApiError::Unauthorized);
    };
    let parsed = PasswordHash::new(&hash).map_err(|_| ApiError::Internal)?;
    if Argon2::default()
        .verify_password(i.password.as_bytes(), &parsed)
        .is_err()
    {
        return Err(ApiError::Unauthorized);
    }
    let token = Uuid::new_v4().to_string();
    let expires = Utc::now() + Duration::hours(12);
    sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
        .bind(id)
        .bind(digest(&token))
        .bind(expires)
        .execute(&s.pool)
        .await?;
    let cookie = format!(
        "momken_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=43200{}",
        if s.cookie_secure { "; Secure" } else { "" }
    );
    let mut h = HeaderMap::new();
    h.insert(
        header::SET_COOKIE,
        cookie.parse().map_err(|_| ApiError::Internal)?,
    );
    Ok((
        h,
        Json(serde_json::json!({"id":id,"username":i.username.trim()})),
    ))
}
pub async fn logout(
    State(s): State<AppState>,
    h: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    if let Some(token) = session_token(&h) {
        sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
            .bind(digest(token))
            .execute(&s.pool)
            .await?;
    }
    let mut out = HeaderMap::new();
    out.insert(
        header::SET_COOKIE,
        "momken_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
            .parse()
            .unwrap(),
    );
    Ok((out, Json(serde_json::json!({"ok":true}))))
}
pub async fn me(State(s): State<AppState>, h: HeaderMap) -> Result<Json<UserView>, ApiError> {
    let u = require_permission(&s, &h, None).await?;
    Ok(Json(UserView {
        id: u.id,
        username: u.username,
        permissions: u.permissions,
    }))
}
pub async fn require_permission(
    s: &AppState,
    h: &HeaderMap,
    required: Option<&str>,
) -> Result<AuthUser, ApiError> {
    let token = session_token(h).ok_or(ApiError::Unauthorized)?;
    let row=sqlx::query_as::<_,(Uuid,String)>("SELECT u.id,u.username FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=$1 AND s.expires_at>NOW() AND u.is_active=TRUE").bind(digest(token)).fetch_optional(&s.pool).await?.ok_or(ApiError::Unauthorized)?;
    let permissions:Vec<String>=sqlx::query_scalar("SELECT DISTINCT p.name FROM permissions p JOIN role_permissions rp ON rp.permission_id=p.id JOIN user_roles ur ON ur.role_id=rp.role_id WHERE ur.user_id=$1").bind(row.0).fetch_all(&s.pool).await?;
    if let Some(p) = required {
        if !permissions.iter().any(|x| x == p) {
            return Err(ApiError::Forbidden);
        }
    }
    Ok(AuthUser {
        id: row.0,
        username: row.1,
        permissions,
    })
}
fn session_token(h: &HeaderMap) -> Option<&str> {
    h.get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("momken_session="))
        .next()
}
fn digest(t: &str) -> String {
    Sha256::digest(t.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_hash_is_deterministic_and_not_plaintext() {
        let t = "opaque-session";
        assert_eq!(digest(t), digest(t));
        assert_ne!(digest(t), t);
    }
    #[test]
    fn cookie_parser_selects_only_session_cookie() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "theme=dark; momken_session=abc; lang=ar".parse().unwrap(),
        );
        assert_eq!(session_token(&h), Some("abc"));
    }
    #[test]
    fn rejects_untrusted_origin() {
        let mut h = HeaderMap::new();
        h.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(ensure_origin(&h, "https://app.example").is_err());
    }
    #[test]
    fn accepts_configured_origin() {
        let mut h = HeaderMap::new();
        h.insert(header::ORIGIN, "https://app.example".parse().unwrap());
        assert!(ensure_origin(&h, "https://app.example").is_ok());
    }
    #[test]
    fn rejects_missing_origin() {
        let h = HeaderMap::new();
        assert!(ensure_origin(&h, "https://app.example").is_err());
    }
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use chrono::Duration;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn seeded_roles_enforce_server_side_permissions(pool: PgPool) {
        let user_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('auditor_test','not-used') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let role_id: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name='auditor'")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
            .bind(user_id)
            .bind(role_id)
            .execute(&pool)
            .await
            .unwrap();

        let token = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(user_id)
            .bind(digest(&token))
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
            header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );

        assert!(
            require_permission(&state, &headers, Some("organization:read"))
                .await
                .is_ok()
        );
        assert!(matches!(
            require_permission(&state, &headers, Some("organization:write")).await,
            Err(ApiError::Forbidden)
        ));
    }
}
