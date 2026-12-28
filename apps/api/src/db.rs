use crate::{config::Config, error::ApiError};
use argon2::{
    password_hash::{PasswordHasher, SaltString},
    Argon2,
};
use rand::rngs::OsRng;
use sqlx::{postgres::PgPoolOptions, PgPool};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub cookie_secure: bool,
    pub web_origin: String,
}

pub async fn connect(config: &Config) -> Result<AppState, ApiError> {
    let pool = PgPoolOptions::new()
        .max_connections(15)
        .connect(&config.database_url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;

    match (&config.bootstrap_username, &config.bootstrap_password) {
        (Some(username), Some(password)) => {
            if username.trim().is_empty() || password.len() < 12 {
                return Err(ApiError::Configuration(
                    "bootstrap administrator username must be non-empty and password at least 12 characters".into(),
                ));
            }
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username=$1)")
                    .bind(username)
                    .fetch_one(&pool)
                    .await?;
            if !exists {
                let salt = SaltString::generate(&mut OsRng);
                let hash = Argon2::default()
                    .hash_password(password.as_bytes(), &salt)
                    .map_err(|_| ApiError::Internal)?
                    .to_string();
                let mut tx = pool.begin().await?;
                let id: uuid::Uuid = sqlx::query_scalar(
                    "INSERT INTO users(username,password_hash) VALUES($1,$2) RETURNING id",
                )
                .bind(username)
                .bind(hash)
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO user_roles(user_id,role_id) SELECT $1,id FROM roles WHERE name='administrator'",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                tracing::info!("bootstrap administrator created");
            }
        }
        (None, None) => {}
        _ => {
            return Err(ApiError::Configuration(
                "set both bootstrap administrator variables or neither".into(),
            ));
        }
    }

    Ok(AppState {
        pool,
        cookie_secure: config.cookie_secure,
        web_origin: config.web_origin.clone(),
    })
}
