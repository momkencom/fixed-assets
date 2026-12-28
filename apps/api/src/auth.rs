use crate::{db::AppState,error::ApiError};
use argon2::{password_hash::PasswordHash,Argon2,PasswordVerifier};
use axum::{extract::State,http::{header,HeaderMap},response::IntoResponse,Json};
use chrono::{Duration,Utc};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use uuid::Uuid;
#[derive(Deserialize)] pub struct LoginInput{username:String,password:String}
#[derive(Serialize)] pub struct UserView{pub id:Uuid,pub username:String,pub permissions:Vec<String>}
#[derive(Clone)] pub struct AuthUser{pub id:Uuid,pub username:String,pub permissions:Vec<String>}
pub async fn login(State(state):State<AppState>,Json(input):Json<LoginInput>)->Result<impl IntoResponse,ApiError>{
 let row=sqlx::query_as::<_,(Uuid,String)>("SELECT id,password_hash FROM users WHERE username=$1 AND is_active=TRUE").bind(input.username.trim()).fetch_optional(&state.pool).await?;
 let Some((id,hash))=row else{return Err(ApiError::Unauthorized)};
 let parsed=PasswordHash::new(&hash).map_err(|_|ApiError::Internal)?;
 if Argon2::default().verify_password(input.password.as_bytes(),&parsed).is_err(){return Err(ApiError::Unauthorized)}
 let token=Uuid::new_v4().to_string(); let expires=Utc::now()+Duration::hours(12);
 sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)").bind(id).bind(digest(&token)).bind(expires).execute(&state.pool).await?;
 let cookie=format!("momken_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=43200{}",if state.cookie_secure{"; Secure"}else{""});
 let mut h=HeaderMap::new(); h.insert(header::SET_COOKIE,cookie.parse().map_err(|_|ApiError::Internal)?);
 Ok((h,Json(serde_json::json!({"id":id,"username":input.username.trim()}))))
}
pub async fn logout(State(state):State<AppState>,headers:HeaderMap)->Result<impl IntoResponse,ApiError>{
 if let Some(token)=session_token(&headers){sqlx::query("DELETE FROM sessions WHERE token_hash=$1").bind(digest(token)).execute(&state.pool).await?;}
 let mut h=HeaderMap::new();h.insert(header::SET_COOKIE,"momken_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0".parse().unwrap());
 Ok((h,Json(serde_json::json!({"ok":true}))))
}
pub async fn me(State(state):State<AppState>,headers:HeaderMap)->Result<Json<UserView>,ApiError>{
 let u=require_permission(&state,&headers,None).await?;Ok(Json(UserView{id:u.id,username:u.username,permissions:u.permissions}))
}
pub async fn require_permission(state:&AppState,headers:&HeaderMap,required:Option<&str>)->Result<AuthUser,ApiError>{
 let token=session_token(headers).ok_or(ApiError::Unauthorized)?;
 let row=sqlx::query_as::<_,(Uuid,String)>("SELECT u.id,u.username FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=$1 AND s.expires_at>NOW() AND u.is_active=TRUE").bind(digest(token)).fetch_optional(&state.pool).await?.ok_or(ApiError::Unauthorized)?;
 let permissions:Vec<String>=sqlx::query_scalar("SELECT DISTINCT p.name FROM permissions p JOIN role_permissions rp ON rp.permission_id=p.id JOIN user_roles ur ON ur.role_id=rp.role_id WHERE ur.user_id=$1").bind(row.0).fetch_all(&state.pool).await?;
 if let Some(p)=required{if !permissions.iter().any(|x|x==p){return Err(ApiError::Forbidden)}}
 Ok(AuthUser{id:row.0,username:row.1,permissions})
}
fn session_token(h:&HeaderMap)->Option<&str>{h.get(header::COOKIE)?.to_str().ok()?.split(';').filter_map(|p|p.trim().strip_prefix("momken_session=")).next()}
fn digest(token:&str)->String{Sha256::digest(token.as_bytes()).iter().map(|b|format!("{b:02x}")).collect()}
#[cfg(test)] mod tests{
 use super::*;
 #[test] fn session_hash_is_deterministic_and_not_plaintext(){let t="opaque-session";assert_eq!(digest(t),digest(t));assert_ne!(digest(t),t);}
 #[test] fn cookie_parser_selects_only_session_cookie(){let mut h=HeaderMap::new();h.insert(header::COOKIE,"theme=dark; momken_session=abc; lang=ar".parse().unwrap());assert_eq!(session_token(&h),Some("abc"));}
}
