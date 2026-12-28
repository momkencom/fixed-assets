use crate::{auth::{ensure_origin,require_permission},db::AppState,error::ApiError};
use axum::{extract::{Path,State},http::HeaderMap,Json};
use chrono::NaiveDate;
use serde::{Deserialize,Serialize};
use uuid::Uuid;
#[derive(Deserialize)]pub struct EntityInput{code:String,name:String,functional_currency:String}
#[derive(Serialize)]pub struct Entity{id:Uuid,code:String,name:String,functional_currency:String}
pub async fn create_legal_entity(State(s):State<AppState>,h:HeaderMap,Json(i):Json<EntityInput>)->Result<Json<Entity>,ApiError>{
 ensure_origin(&h,&s.web_origin)?;require_permission(&s,&h,Some("organization:write")).await?;let code=i.code.trim().to_uppercase();let name=i.name.trim();let currency=i.functional_currency.trim().to_uppercase();
 if code.is_empty()||code.len()>20||name.is_empty()||name.len()>200||currency.len()!=3{return Err(ApiError::Validation("valid code, name and three-letter currency are required".into()))}
 let r=sqlx::query_as::<_,(Uuid,String,String,String)>("INSERT INTO legal_entities(code,name,functional_currency) VALUES($1,$2,$3) RETURNING id,code,name,functional_currency").bind(code).bind(name).bind(currency).fetch_one(&s.pool).await?;
 Ok(Json(Entity{id:r.0,code:r.1,name:r.2,functional_currency:r.3}))
}
pub async fn list_legal_entities(State(s):State<AppState>,h:HeaderMap)->Result<Json<Vec<Entity>>,ApiError>{
 require_permission(&s,&h,Some("organization:read")).await?;
 let rows=sqlx::query_as::<_,(Uuid,String,String,String)>("SELECT id,code,name,functional_currency FROM legal_entities ORDER BY code LIMIT 500").fetch_all(&s.pool).await?;
 Ok(Json(rows.into_iter().map(|r|Entity{id:r.0,code:r.1,name:r.2,functional_currency:r.3}).collect()))
}
#[derive(Deserialize)]pub struct BranchInput{legal_entity_id:Uuid,code:String,name:String}
#[derive(Serialize)]pub struct Branch{id:Uuid,legal_entity_id:Uuid,code:String,name:String}
pub async fn create_branch(State(s):State<AppState>,h:HeaderMap,Json(i):Json<BranchInput>)->Result<Json<Branch>,ApiError>{
 ensure_origin(&h,&s.web_origin)?;require_permission(&s,&h,Some("organization:write")).await?;let code=i.code.trim().to_uppercase();let name=i.name.trim();
 if code.is_empty()||name.is_empty(){return Err(ApiError::Validation("branch code and name are required".into()))}
 let r=sqlx::query_as::<_,(Uuid,Uuid,String,String)>("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,$2,$3) RETURNING id,legal_entity_id,code,name").bind(i.legal_entity_id).bind(code).bind(name).fetch_one(&s.pool).await?;
 Ok(Json(Branch{id:r.0,legal_entity_id:r.1,code:r.2,name:r.3}))
}
pub async fn list_branches(State(s):State<AppState>,h:HeaderMap)->Result<Json<Vec<Branch>>,ApiError>{
 require_permission(&s,&h,Some("organization:read")).await?;
 let rows=sqlx::query_as::<_,(Uuid,Uuid,String,String)>("SELECT id,legal_entity_id,code,name FROM branches ORDER BY code LIMIT 1000").fetch_all(&s.pool).await?;
 Ok(Json(rows.into_iter().map(|r|Branch{id:r.0,legal_entity_id:r.1,code:r.2,name:r.3}).collect()))
}
#[derive(Deserialize)]pub struct PeriodInput{legal_entity_id:Uuid,code:String,starts_on:NaiveDate,ends_on:NaiveDate}
#[derive(Serialize)]pub struct Period{id:Uuid,legal_entity_id:Uuid,code:String,starts_on:NaiveDate,ends_on:NaiveDate,status:String}
pub async fn create_period(State(s):State<AppState>,h:HeaderMap,Json(i):Json<PeriodInput>)->Result<Json<Period>,ApiError>{
 ensure_origin(&h,&s.web_origin)?;require_permission(&s,&h,Some("periods:write")).await?;
 if i.code.trim().is_empty()||i.starts_on>i.ends_on{return Err(ApiError::Validation("period code is required and start date must not be after end date".into()))}
 let r=sqlx::query_as::<_,(Uuid,Uuid,String,NaiveDate,NaiveDate,String)>("INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,$2,$3,$4) RETURNING id,legal_entity_id,code,starts_on,ends_on,status").bind(i.legal_entity_id).bind(i.code.trim()).bind(i.starts_on).bind(i.ends_on).fetch_one(&s.pool).await?;
 Ok(Json(Period{id:r.0,legal_entity_id:r.1,code:r.2,starts_on:r.3,ends_on:r.4,status:r.5}))
}
pub async fn close_period(State(s):State<AppState>,h:HeaderMap,Path(id):Path<Uuid>)->Result<Json<serde_json::Value>,ApiError>{
 ensure_origin(&h,&s.web_origin)?;require_permission(&s,&h,Some("periods:write")).await?;
 let result=sqlx::query("UPDATE accounting_periods SET status='closed' WHERE id=$1 AND status='open'").bind(id).execute(&s.pool).await?;
 if result.rows_affected()==0{return Err(ApiError::NotFound)}
 Ok(Json(serde_json::json!({"id":id,"status":"closed"})))
}
pub async fn list_periods(State(s):State<AppState>,h:HeaderMap)->Result<Json<Vec<Period>>,ApiError>{
 require_permission(&s,&h,Some("periods:read")).await?;
 let rows=sqlx::query_as::<_,(Uuid,Uuid,String,NaiveDate,NaiveDate,String)>("SELECT id,legal_entity_id,code,starts_on,ends_on,status FROM accounting_periods ORDER BY starts_on DESC LIMIT 500").fetch_all(&s.pool).await?;
 Ok(Json(rows.into_iter().map(|r|Period{id:r.0,legal_entity_id:r.1,code:r.2,starts_on:r.3,ends_on:r.4,status:r.5}).collect()))
}
