use crate::{auth::{ensure_origin,require_permission},db::AppState,error::ApiError};
use argon2::{password_hash::{PasswordHasher,SaltString},Argon2};
use axum::{extract::State,http::HeaderMap,Json};
use rand::rngs::OsRng;
use serde::{Deserialize,Serialize};
use uuid::Uuid;
#[derive(Deserialize)]pub struct CreateUserInput{username:String,password:String,role:String}
#[derive(Serialize)]pub struct UserSummary{id:Uuid,username:String,is_active:bool}
pub async fn create_user(State(s):State<AppState>,h:HeaderMap,Json(i):Json<CreateUserInput>)->Result<Json<UserSummary>,ApiError>{
 ensure_origin(&h,&s.web_origin)?;require_permission(&s,&h,Some("users:write")).await?;let username=i.username.trim().to_lowercase();
 if username.len()<3||username.len()>80||i.password.len()<12{return Err(ApiError::Validation("username must be 3-80 characters and password at least 12 characters".into()))}
 let salt=SaltString::generate(&mut OsRng);let hash=Argon2::default().hash_password(i.password.as_bytes(),&salt).map_err(|_|ApiError::Internal)?.to_string();
 let mut tx=s.pool.begin().await?;
 let id:Uuid=sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES($1,$2) RETURNING id").bind(&username).bind(hash).fetch_one(&mut *tx).await?;
 let assigned=sqlx::query("INSERT INTO user_roles(user_id,role_id) SELECT $1,id FROM roles WHERE name=$2").bind(id).bind(i.role.trim()).execute(&mut *tx).await?;
 if assigned.rows_affected()==0{return Err(ApiError::Validation("unknown role".into()))}
 tx.commit().await?;Ok(Json(UserSummary{id,username,is_active:true}))
}
pub async fn list_users(State(s):State<AppState>,h:HeaderMap)->Result<Json<Vec<UserSummary>>,ApiError>{
 require_permission(&s,&h,Some("users:read")).await?;
 let rows=sqlx::query_as::<_,(Uuid,String,bool)>("SELECT id,username,is_active FROM users ORDER BY username LIMIT 500").fetch_all(&s.pool).await?;
 Ok(Json(rows.into_iter().map(|r|UserSummary{id:r.0,username:r.1,is_active:r.2}).collect()))
}
