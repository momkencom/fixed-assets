use crate::{
    auth::{ensure_origin, require_permission},
    db::AppState,
    error::ApiError,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct EntityInput {
    code: String,
    name: String,
    functional_currency: String,
}
#[derive(Serialize)]
pub struct Entity {
    id: Uuid,
    code: String,
    name: String,
    functional_currency: String,
}

pub async fn create_legal_entity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<EntityInput>,
) -> Result<Json<Entity>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("organization:write")).await?;
    let code = input.code.trim().to_uppercase();
    let name = input.name.trim();
    let currency = input.functional_currency.trim().to_uppercase();
    if code.is_empty()
        || code.len() > 20
        || name.is_empty()
        || name.len() > 200
        || currency.len() != 3
        || !currency.chars().all(|c| c.is_ascii_uppercase())
    {
        return Err(ApiError::Validation(
            "valid code, name and three-letter currency are required".into(),
        ));
    }
    let mut tx = state.pool.begin().await?;
    let row = sqlx::query_as::<_, (Uuid, String, String, String)>(
        "INSERT INTO legal_entities(code,name,functional_currency) VALUES($1,$2,$3) RETURNING id,code,name,functional_currency",
    )
    .bind(code)
    .bind(name)
    .bind(currency)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
        .bind(actor.id)
        .bind(row.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Entity {
        id: row.0,
        code: row.1,
        name: row.2,
        functional_currency: row.3,
    }))
}

pub async fn list_legal_entities(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Entity>>, ApiError> {
    let actor = require_permission(&state, &headers, Some("organization:read")).await?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, String)>(
        "SELECT e.id,e.code,e.name,e.functional_currency FROM legal_entities e JOIN user_legal_entities a ON a.legal_entity_id=e.id WHERE a.user_id=$1 ORDER BY e.code LIMIT 500",
    )
    .bind(actor.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| Entity {
                id: r.0,
                code: r.1,
                name: r.2,
                functional_currency: r.3,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct BranchInput {
    legal_entity_id: Uuid,
    code: String,
    name: String,
}
#[derive(Serialize)]
pub struct Branch {
    id: Uuid,
    legal_entity_id: Uuid,
    code: String,
    name: String,
}

pub async fn create_branch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<BranchInput>,
) -> Result<Json<Branch>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("organization:write")).await?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(input.legal_entity_id)
    .fetch_one(&state.pool)
    .await?;
    if !allowed {
        return Err(ApiError::Forbidden);
    }
    let code = input.code.trim().to_uppercase();
    let name = input.name.trim();
    if code.is_empty() || name.is_empty() {
        return Err(ApiError::Validation(
            "branch code and name are required".into(),
        ));
    }
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String)>(
        "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,$2,$3) RETURNING id,legal_entity_id,code,name",
    )
    .bind(input.legal_entity_id)
    .bind(code)
    .bind(name)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(Branch {
        id: row.0,
        legal_entity_id: row.1,
        code: row.2,
        name: row.3,
    }))
}

pub async fn list_branches(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Branch>>, ApiError> {
    let actor = require_permission(&state, &headers, Some("organization:read")).await?;
    let rows = sqlx::query_as::<_, (Uuid, Uuid, String, String)>(
        "SELECT b.id,b.legal_entity_id,b.code,b.name FROM branches b JOIN user_legal_entities a ON a.legal_entity_id=b.legal_entity_id WHERE a.user_id=$1 ORDER BY b.code LIMIT 1000",
    )
    .bind(actor.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| Branch {
                id: r.0,
                legal_entity_id: r.1,
                code: r.2,
                name: r.3,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct PeriodInput {
    legal_entity_id: Uuid,
    code: String,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}
#[derive(Serialize)]
pub struct Period {
    id: Uuid,
    legal_entity_id: Uuid,
    code: String,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
    status: String,
}

pub async fn create_period(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PeriodInput>,
) -> Result<Json<Period>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("periods:write")).await?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(input.legal_entity_id)
    .fetch_one(&state.pool)
    .await?;
    if !allowed {
        return Err(ApiError::Forbidden);
    }
    if input.code.trim().is_empty() || input.starts_on > input.ends_on {
        return Err(ApiError::Validation(
            "period code is required and start date must not be after end date".into(),
        ));
    }
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, NaiveDate, NaiveDate, String)>(
        "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,$2,$3,$4) RETURNING id,legal_entity_id,code,starts_on,ends_on,status",
    )
    .bind(input.legal_entity_id)
    .bind(input.code.trim())
    .bind(input.starts_on)
    .bind(input.ends_on)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(Period {
        id: row.0,
        legal_entity_id: row.1,
        code: row.2,
        starts_on: row.3,
        ends_on: row.4,
        status: row.5,
    }))
}

pub async fn close_period(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("periods:write")).await?;
    let result = sqlx::query(
        "UPDATE accounting_periods p SET status='closed' WHERE p.id=$1 AND p.status='open' AND EXISTS(SELECT 1 FROM user_legal_entities a WHERE a.user_id=$2 AND a.legal_entity_id=p.legal_entity_id)",
    )
    .bind(id)
    .bind(actor.id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(Json(serde_json::json!({"id":id,"status":"closed"})))
}

pub async fn list_periods(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Period>>, ApiError> {
    let actor = require_permission(&state, &headers, Some("periods:read")).await?;
    let rows = sqlx::query_as::<_, (Uuid, Uuid, String, NaiveDate, NaiveDate, String)>(
        "SELECT p.id,p.legal_entity_id,p.code,p.starts_on,p.ends_on,p.status FROM accounting_periods p JOIN user_legal_entities a ON a.legal_entity_id=p.legal_entity_id WHERE a.user_id=$1 ORDER BY p.starts_on DESC LIMIT 500",
    )
    .bind(actor.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| Period {
                id: r.0,
                legal_entity_id: r.1,
                code: r.2,
                starts_on: r.3,
                ends_on: r.4,
                status: r.5,
            })
            .collect(),
    ))
}
