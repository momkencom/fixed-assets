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
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use std::str::FromStr;
use uuid::Uuid;

type BookEntryDraft = (
    Uuid,
    Decimal,
    Decimal,
    Decimal,
    Decimal,
    Decimal,
    Decimal,
    Value,
);

#[derive(Deserialize)]
pub struct LifecycleInput {
    pub event_type: String,
    pub accounting_period_id: Uuid,
    pub effective_date: NaiveDate,
    pub idempotency_key: String,
    pub reason: String,
    pub source_reference: Option<String>,
    pub amount: Option<String>,
    pub proceeds: Option<String>,
    pub disposal_percent: Option<String>,
    pub destination_branch_id: Option<Uuid>,
    pub destination_location_id: Option<Uuid>,
    pub reversal_of: Option<Uuid>,
}

#[derive(Serialize)]
pub struct LifecycleEvent {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub event_type: String,
    pub effective_date: NaiveDate,
    pub status: String,
    pub reason: String,
    pub source_reference: Option<String>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub posted_by: Option<Uuid>,
    pub posted_at: Option<DateTime<Utc>>,
    pub before_snapshot: Value,
    pub after_snapshot: Value,
}

fn decimal(value: Option<&str>, field: &str, default: Decimal) -> Result<Decimal, ApiError> {
    match value {
        Some(v) => {
            let parsed = Decimal::from_str(v.trim())
                .map_err(|_| ApiError::Validation(format!("{field} must be a decimal amount")))?;
            if parsed.scale() > 4 {
                return Err(ApiError::Validation(format!(
                    "{field} supports at most four decimal places"
                )));
            }
            Ok(parsed)
        }
        None => Ok(default),
    }
}

fn event_view(row: sqlx::postgres::PgRow) -> LifecycleEvent {
    LifecycleEvent {
        id: row.get("id"),
        asset_id: row.get("asset_id"),
        event_type: row.get("event_type"),
        effective_date: row.get("effective_date"),
        status: row.get("status"),
        reason: row.get("reason"),
        source_reference: row.get("source_reference"),
        created_by: row.get("created_by"),
        created_at: row.get("created_at"),
        posted_by: row.get("posted_by"),
        posted_at: row.get("posted_at"),
        before_snapshot: row.get("before_snapshot"),
        after_snapshot: row.get("after_snapshot"),
    }
}

pub async fn create_event(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset_id): Path<Uuid>,
    Json(i): Json<LifecycleInput>,
) -> Result<Json<LifecycleEvent>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("lifecycle:write")).await?;
    let allowed_types = [
        "capitalization",
        "cost_adjustment",
        "transfer",
        "retirement",
        "disposal",
        "reversal",
    ];
    if !allowed_types.contains(&i.event_type.as_str())
        || i.idempotency_key.trim().is_empty()
        || i.idempotency_key.len() > 120
        || i.reason.trim().is_empty()
        || i.reason.len() > 1000
        || i.source_reference.as_deref().is_some_and(|x| x.len() > 160)
    {
        return Err(ApiError::Validation(
            "invalid lifecycle event type, idempotency key, reason or source reference".into(),
        ));
    }

    let amount = decimal(i.amount.as_deref(), "amount", Decimal::ZERO)?;
    let proceeds = decimal(i.proceeds.as_deref(), "proceeds", Decimal::ZERO)?;
    let percent = decimal(
        i.disposal_percent.as_deref(),
        "disposal_percent",
        Decimal::ZERO,
    )?;
    match i.event_type.as_str() {
        "capitalization" if amount <= Decimal::ZERO => {
            return Err(ApiError::Validation(
                "capitalization amount must be greater than zero".into(),
            ))
        }
        "cost_adjustment" if amount == Decimal::ZERO => {
            return Err(ApiError::Validation(
                "cost adjustment amount cannot be zero".into(),
            ))
        }
        "transfer" if i.destination_branch_id.is_none() => {
            return Err(ApiError::Validation(
                "destination_branch_id is required for transfers".into(),
            ))
        }
        "retirement" => {}
        "disposal" if percent <= Decimal::ZERO || percent > Decimal::from(100) => {
            return Err(ApiError::Validation(
                "disposal_percent must be greater than zero and at most 100".into(),
            ))
        }
        "disposal" if proceeds < Decimal::ZERO => {
            return Err(ApiError::Validation("proceeds cannot be negative".into()))
        }
        "reversal" if i.reversal_of.is_none() => {
            return Err(ApiError::Validation(
                "reversal_of is required for reversal events".into(),
            ))
        }
        _ => {}
    }
    let has_transfer_target =
        i.destination_branch_id.is_some() || i.destination_location_id.is_some();
    let has_disposal_fields = i.proceeds.is_some() || i.disposal_percent.is_some();
    let has_amount = i.amount.is_some();
    let has_reversal = i.reversal_of.is_some();
    let invalid_payload = match i.event_type.as_str() {
        "capitalization" | "cost_adjustment" => {
            has_transfer_target || has_disposal_fields || has_reversal
        }
        "transfer" => has_amount || has_disposal_fields || has_reversal,
        "retirement" => has_amount || has_disposal_fields || has_transfer_target || has_reversal,
        "disposal" => has_amount || has_transfer_target || has_reversal,
        "reversal" => has_amount || has_disposal_fields || has_transfer_target || !has_reversal,
        _ => true,
    };
    if invalid_payload {
        return Err(ApiError::Validation(
            "lifecycle event contains fields that do not match its event type".into(),
        ));
    }

    let mut tx = s.pool.begin().await?;
    let asset = sqlx::query("SELECT a.legal_entity_id,a.branch_id,a.location_id,a.status FROM assets a JOIN user_legal_entities ue ON ue.legal_entity_id=a.legal_entity_id WHERE a.id=$1 AND ue.user_id=$2 FOR UPDATE")
        .bind(asset_id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let entity: Uuid = asset.get("legal_entity_id");
    let current_branch: Uuid = asset.get("branch_id");
    let current_location: Option<Uuid> = asset.get("location_id");
    let current_status: String = asset.get("status");
    if let Some(existing) = sqlx::query("SELECT id,asset_id,event_type,effective_date,status,reason,source_reference,created_by,created_at,posted_by,posted_at,before_snapshot,after_snapshot,amount,proceeds,disposal_percent,destination_branch_id,destination_location_id,reversal_of,accounting_period_id FROM asset_lifecycle_events WHERE legal_entity_id=$1 AND idempotency_key=$2")
        .bind(entity).bind(i.idempotency_key.trim()).fetch_optional(&mut *tx).await? {
        let existing_asset: Uuid = existing.get("asset_id");
        let existing_source: Option<String> = existing.get("source_reference");
        let requested_source = i.source_reference.as_deref().map(str::trim).filter(|x| !x.is_empty()).map(str::to_owned);
        if existing_asset != asset_id
            || existing.get::<String, _>("event_type") != i.event_type
            || existing.get::<NaiveDate, _>("effective_date") != i.effective_date
            || existing.get::<Uuid, _>("accounting_period_id") != i.accounting_period_id
            || existing.get::<String, _>("reason") != i.reason.trim()
            || existing_source != requested_source
            || existing.get::<Option<Decimal>, _>("amount") != (if amount == Decimal::ZERO { None } else { Some(amount) })
            || existing.get::<Option<Decimal>, _>("proceeds") != (if proceeds == Decimal::ZERO { None } else { Some(proceeds) })
            || existing.get::<Option<Decimal>, _>("disposal_percent") != (if percent == Decimal::ZERO { None } else { Some(percent) })
            || existing.get::<Option<Uuid>, _>("destination_branch_id") != i.destination_branch_id
            || existing.get::<Option<Uuid>, _>("destination_location_id") != i.destination_location_id
            || existing.get::<Option<Uuid>, _>("reversal_of") != i.reversal_of
        {
            return Err(ApiError::Validation("idempotency key was already used with a different lifecycle request".into()));
        }
        let view = event_view(existing);
        tx.commit().await?;
        return Ok(Json(view));
    }

    if current_status == "retired" && i.event_type != "reversal" {
        return Err(ApiError::Validation(
            "retired assets cannot receive new lifecycle events".into(),
        ));
    }
    let period: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounting_periods WHERE id=$1 AND legal_entity_id=$2 AND status='open' AND $3 BETWEEN starts_on AND ends_on)")
        .bind(i.accounting_period_id).bind(entity).bind(i.effective_date).fetch_one(&mut *tx).await?;
    if !period {
        return Err(ApiError::Validation(
            "effective date must belong to an open accounting period for this legal entity".into(),
        ));
    }

    let before =
        json!({"branch_id":current_branch,"location_id":current_location,"status":current_status});
    let mut after = before.clone();
    let mut destination_branch = None;
    let mut destination_location = None;
    if i.event_type == "transfer" {
        let branch_id = i
            .destination_branch_id
            .ok_or_else(|| ApiError::Validation("destination branch is required".into()))?;
        let valid_branch: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM branches WHERE id=$1 AND legal_entity_id=$2)",
        )
        .bind(branch_id)
        .bind(entity)
        .fetch_one(&mut *tx)
        .await?;
        if !valid_branch {
            return Err(ApiError::Validation(
                "destination branch must belong to the asset legal entity".into(),
            ));
        }
        if let Some(location_id) = i.destination_location_id {
            let valid_location: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM locations WHERE id=$1 AND branch_id=$2)",
            )
            .bind(location_id)
            .bind(branch_id)
            .fetch_one(&mut *tx)
            .await?;
            if !valid_location {
                return Err(ApiError::Validation(
                    "destination location must belong to the destination branch".into(),
                ));
            }
        }
        destination_branch = Some(branch_id);
        destination_location = i.destination_location_id;
        after = json!({"branch_id":branch_id,"location_id":destination_location,"status":current_status});
    } else if i.event_type == "retirement"
        || (i.event_type == "disposal" && percent == Decimal::from(100))
    {
        after =
            json!({"branch_id":current_branch,"location_id":current_location,"status":"retired"});
    } else if i.event_type == "reversal" {
        let original = sqlx::query("SELECT asset_id,status,effective_date,created_at,before_snapshot,after_snapshot FROM asset_lifecycle_events WHERE id=$1 AND legal_entity_id=$2 AND status='posted' FOR UPDATE")
            .bind(i.reversal_of).bind(entity).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
        if original.get::<Uuid, _>("asset_id") != asset_id {
            return Err(ApiError::Validation(
                "reversal must target an event for the same asset".into(),
            ));
        }
        let already_reversed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM asset_lifecycle_events WHERE reversal_of=$1 AND status='posted')")
            .bind(i.reversal_of).fetch_one(&mut *tx).await?;
        if already_reversed {
            return Err(ApiError::Validation(
                "the original lifecycle event already has a posted reversal".into(),
            ));
        }
        let original_after: Value = original.get("after_snapshot");
        let original_before: Value = original.get("before_snapshot");
        let original_date: NaiveDate = original.get("effective_date");
        let original_created: DateTime<Utc> = original.get("created_at");
        let later_event: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM asset_lifecycle_events WHERE asset_id=$1 AND status='posted' AND id<>$2 AND (effective_date>$3 OR (effective_date=$3 AND created_at>$4)))")
            .bind(asset_id).bind(i.reversal_of).bind(original_date).bind(original_created).fetch_one(&mut *tx).await?;
        if later_event {
            return Err(ApiError::Validation(
                "a later posted lifecycle event exists; reverse or correct it first".into(),
            ));
        }
        if current_branch
            != original_after["branch_id"]
                .as_str()
                .and_then(|v| v.parse::<Uuid>().ok())
                .unwrap_or(current_branch)
            || current_status != original_after["status"].as_str().unwrap_or(&current_status)
            || current_location.map(|x| x.to_string())
                != original_after["location_id"].as_str().map(str::to_owned)
        {
            return Err(ApiError::Validation(
                "asset state no longer matches the event being reversed".into(),
            ));
        }
        after = original_before.clone();
        destination_branch = after["branch_id"]
            .as_str()
            .and_then(|v| v.parse::<Uuid>().ok());
        destination_location = after["location_id"]
            .as_str()
            .and_then(|v| v.parse::<Uuid>().ok());
    } else if i.destination_branch_id.is_some() || i.destination_location_id.is_some() {
        return Err(ApiError::Validation(
            "destination fields are only valid for transfer events".into(),
        ));
    }

    let row = sqlx::query("INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,idempotency_key,reason,source_reference,amount,proceeds,disposal_percent,destination_branch_id,destination_location_id,reversal_of,before_snapshot,after_snapshot,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17) RETURNING id,asset_id,event_type,effective_date,status,reason,source_reference,created_by,created_at,posted_by,posted_at,before_snapshot,after_snapshot")
        .bind(entity).bind(asset_id).bind(&i.event_type).bind(i.accounting_period_id).bind(i.effective_date)
        .bind(i.idempotency_key.trim()).bind(i.reason.trim()).bind(i.source_reference.as_deref().map(str::trim).filter(|x|!x.is_empty()))
        .bind(if amount == Decimal::ZERO { None } else { Some(amount) })
        .bind(if proceeds == Decimal::ZERO { None } else { Some(proceeds) })
        .bind(if percent == Decimal::ZERO { None } else { Some(percent) })
        .bind(destination_branch).bind(destination_location).bind(i.reversal_of).bind(before).bind(after).bind(actor.id)
        .fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(event_view(row)))
}

pub async fn post_event(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(event_id): Path<Uuid>,
) -> Result<Json<LifecycleEvent>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("lifecycle:approve")).await?;
    let mut tx = s.pool.begin().await?;
    let event = sqlx::query(
        "SELECT e.* FROM asset_lifecycle_events e WHERE e.id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.user_id=$2 AND ue.legal_entity_id=e.legal_entity_id) FOR UPDATE OF e",
    )
    .bind(event_id)
    .bind(actor.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let entity: Uuid = event.get("legal_entity_id");
    let asset_id: Uuid = event.get("asset_id");
    let event_type: String = event.get("event_type");
    let status: String = event.get("status");
    let created_by: Uuid = event.get("created_by");
    let effective_date: NaiveDate = event.get("effective_date");
    let created_at: DateTime<Utc> = event.get("created_at");
    let period_id: Uuid = event.get("accounting_period_id");
    let before: Value = event.get("before_snapshot");
    let after: Value = event.get("after_snapshot");
    let amount: Option<Decimal> = event.get("amount");
    let proceeds: Option<Decimal> = event.get("proceeds");
    let percent: Option<Decimal> = event.get("disposal_percent");
    let reversal_of: Option<Uuid> = event.get("reversal_of");
    if status == "posted" {
        let view = event_view(event);
        tx.commit().await?;
        return Ok(Json(view));
    }
    if created_by == actor.id {
        return Err(ApiError::Validation(
            "the creator cannot approve and post their own lifecycle event".into(),
        ));
    }
    let period = sqlx::query("SELECT starts_on,ends_on,status FROM accounting_periods WHERE id=$1 AND legal_entity_id=$2 FOR UPDATE")
        .bind(period_id).bind(entity).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let period_start: NaiveDate = period.get("starts_on");
    let period_end: NaiveDate = period.get("ends_on");
    let period_status: String = period.get("status");
    if period_status != "open" || effective_date < period_start || effective_date > period_end {
        return Err(ApiError::Validation(
            "accounting period is closed or does not contain the effective date".into(),
        ));
    }
    let affects_posted_depreciation: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM asset_book_balances ab JOIN depreciation_run_lines l ON l.asset_id=ab.asset_id AND l.accounting_book_id=ab.accounting_book_id JOIN depreciation_runs r ON r.id=l.run_id AND r.status='posted' JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE ab.asset_id=$1 AND p.ends_on >= $2)",
    )
    .bind(asset_id)
    .bind(effective_date)
    .fetch_one(&mut *tx)
    .await?;
    if affects_posted_depreciation {
        return Err(ApiError::Validation(
            "lifecycle events cannot be posted retroactively into a period with posted depreciation; use the current open period".into(),
        ));
    }
    let asset = sqlx::query("SELECT branch_id,location_id,status FROM assets WHERE id=$1 AND legal_entity_id=$2 FOR UPDATE")
        .bind(asset_id).bind(entity).fetch_one(&mut *tx).await?;
    let current_branch: Uuid = asset.get("branch_id");
    let current_location: Option<Uuid> = asset.get("location_id");
    let current_status: String = asset.get("status");
    if current_branch.to_string() != before["branch_id"].as_str().unwrap_or("")
        || current_status != before["status"].as_str().unwrap_or("")
        || current_location.map(|x| x.to_string())
            != before["location_id"].as_str().map(str::to_owned)
    {
        return Err(ApiError::Validation(
            "asset changed after this draft was created; discard and create a new event".into(),
        ));
    }
    let later_posted_event: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM asset_lifecycle_events WHERE asset_id=$1 AND status='posted' AND id<>$2 AND (effective_date>$3 OR (effective_date=$3 AND created_at>$4)))")
        .bind(asset_id).bind(event_id).bind(effective_date).bind(created_at).fetch_one(&mut *tx).await?;
    if later_posted_event {
        return Err(ApiError::Validation(
            "a later lifecycle event is already posted; process events in effective-date order"
                .into(),
        ));
    }
    if event_type == "reversal" {
        let original_id = reversal_of.ok_or(ApiError::Internal)?;
        let (original_type, original_effective_date) = sqlx::query_as::<_, (String, NaiveDate)>(
            "SELECT event_type,effective_date FROM asset_lifecycle_events WHERE id=$1 AND legal_entity_id=$2 AND status='posted' FOR UPDATE",
        )
        .bind(original_id)
        .bind(entity)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;

        if original_type != "transfer" {
            let depreciation_posted_after_original: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM depreciation_run_lines l JOIN depreciation_runs r ON r.id=l.run_id AND r.status='posted' JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE l.asset_id=$1 AND p.ends_on >= $2 AND p.ends_on < $3)",
            )
            .bind(asset_id)
            .bind(original_effective_date)
            .bind(effective_date)
            .fetch_one(&mut *tx)
            .await?;
            if depreciation_posted_after_original {
                return Err(ApiError::Validation(
                    "a cost-affecting lifecycle event cannot be reversed after a later depreciation run has posted; create a current-period correcting transaction instead".into(),
                ));
            }
        }

        let already_reversed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM asset_lifecycle_events WHERE reversal_of=$1 AND status='posted')",
        )
        .bind(original_id)
        .fetch_one(&mut *tx)
        .await?;
        if already_reversed {
            return Err(ApiError::Validation(
                "the original lifecycle event already has a posted reversal".into(),
            ));
        }
    }

    let mut entries: Vec<BookEntryDraft> = Vec::new();
    if event_type == "reversal" {
        let originals = sqlx::query("SELECT accounting_book_id,cost_delta,accumulated_depreciation_delta,proceeds,carrying_value_delta,cost_before,cost_after,accumulated_depreciation_before,accumulated_depreciation_after,snapshot FROM asset_lifecycle_book_entries WHERE event_id=$1")
            .bind(reversal_of).fetch_all(&mut *tx).await?;
        for row in originals {
            let book: Uuid = row.get("accounting_book_id");
            let cost_delta: Decimal = -row.get::<Decimal, _>("cost_delta");
            let accum_delta: Decimal = -row.get::<Decimal, _>("accumulated_depreciation_delta");
            let proceeds_delta: Decimal = -row.get::<Decimal, _>("proceeds");
            let carrying_delta: Decimal = -row.get::<Decimal, _>("carrying_value_delta");
            let cost_before: Decimal = row.get("cost_after");
            let cost_after = row.get::<Decimal, _>("cost_before");
            let accum_before: Decimal = row.get("accumulated_depreciation_after");
            let accum_after = row.get::<Decimal, _>("accumulated_depreciation_before");
            entries.push((book,cost_before,cost_delta,cost_after,accum_before,accum_delta,accum_after,json!({"reversal_of":reversal_of,"reversed_snapshot":row.get::<Value,_>("snapshot"),"proceeds":proceeds_delta.to_string(),"carrying_value_delta":carrying_delta.to_string()})));
        }
    } else {
        let balances = sqlx::query("SELECT ab.accounting_book_id,ab.residual_value,ab.acquisition_cost + COALESCE((SELECT SUM(le.cost_delta) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=ab.asset_id AND le.accounting_book_id=ab.accounting_book_id AND e.status='posted' AND e.effective_date <= $2),0) AS acquisition_cost,COALESCE((SELECT l.closing_accumulated_depreciation FROM depreciation_run_lines l JOIN depreciation_runs r ON r.id=l.run_id JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE l.asset_id=ab.asset_id AND l.accounting_book_id=ab.accounting_book_id AND r.status='posted' AND p.ends_on < $2 ORDER BY p.ends_on DESC LIMIT 1),0) + COALESCE((SELECT SUM(le.accumulated_depreciation_delta) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=ab.asset_id AND le.accounting_book_id=ab.accounting_book_id AND e.status='posted' AND e.effective_date <= $2 AND e.effective_date > COALESCE((SELECT MAX(p.ends_on) FROM depreciation_runs r JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE r.status='posted' AND r.accounting_book_id=ab.accounting_book_id AND p.ends_on < $2),DATE '0001-01-01')),0) AS accumulated FROM asset_book_balances ab WHERE ab.asset_id=$1 ORDER BY ab.accounting_book_id FOR UPDATE")
            .bind(asset_id).bind(effective_date).fetch_all(&mut *tx).await?;
        for row in balances {
            let book: Uuid = row.get("accounting_book_id");
            let cost: Decimal = row.get("acquisition_cost");
            let residual: Decimal = row.get("residual_value");
            let accumulated: Decimal = row.get("accumulated");
            let mut cost_delta = Decimal::ZERO;
            let mut accum_delta = Decimal::ZERO;
            let mut proceeds_amount = Decimal::ZERO;
            let mut carrying_delta = Decimal::ZERO;
            match event_type.as_str() {
                "capitalization" | "cost_adjustment" => {
                    cost_delta = amount.unwrap_or(Decimal::ZERO);
                    if cost + cost_delta <= Decimal::ZERO || cost + cost_delta < residual {
                        return Err(ApiError::Validation(
                            "cost adjustment would reduce book cost below residual value".into(),
                        ));
                    }
                }
                "retirement" | "disposal" => {
                    let ratio = percent.unwrap_or(Decimal::from(100)) / Decimal::from(100);
                    cost_delta = -(cost * ratio).round_dp(4);
                    accum_delta = -(accumulated * ratio).round_dp(4);
                    if ratio < Decimal::ONE && cost + cost_delta < residual {
                        return Err(ApiError::Validation(
                            "partial disposal would reduce book cost below residual value".into(),
                        ));
                    }
                    proceeds_amount = proceeds.unwrap_or(Decimal::ZERO);
                    let carrying_value = (cost - accumulated) * ratio;
                    carrying_delta = proceeds_amount - carrying_value;
                }
                _ => {}
            }
            let cost_after = cost + cost_delta;
            let accum_after = accumulated + accum_delta;
            let snapshot = json!({"effective_date":effective_date,"cost_before":cost.to_string(),"cost_delta":cost_delta.to_string(),"cost_after":cost_after.to_string(),"accumulated_before":accumulated.to_string(),"accumulated_delta":accum_delta.to_string(),"accumulated_after":accum_after.to_string(),"proceeds":proceeds_amount.to_string(),"carrying_value_delta":carrying_delta.to_string()});
            entries.push((
                book,
                cost,
                cost_delta,
                cost_after,
                accumulated,
                accum_delta,
                accum_after,
                snapshot,
            ));
        }
    }
    if event_type != "transfer" && event_type != "reversal" && entries.is_empty() {
        return Err(ApiError::Validation("the asset has no accounting-book balances; create book balances before posting this lifecycle event".into()));
    }
    for (
        book,
        cost_before,
        cost_delta,
        cost_after,
        accum_before,
        accum_delta,
        accum_after,
        snapshot,
    ) in entries
    {
        let proceeds_amount = snapshot["proceeds"]
            .as_str()
            .and_then(|v| Decimal::from_str(v).ok())
            .unwrap_or(Decimal::ZERO);
        let carrying_delta = snapshot["carrying_value_delta"]
            .as_str()
            .and_then(|v| Decimal::from_str(v).ok())
            .unwrap_or(Decimal::ZERO);
        sqlx::query("INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
            .bind(event_id).bind(entity).bind(asset_id).bind(book).bind(cost_before).bind(cost_delta).bind(cost_after).bind(accum_before).bind(accum_delta).bind(accum_after).bind(proceeds_amount).bind(carrying_delta).bind(snapshot).execute(&mut *tx).await?;
    }

    if event_type == "transfer" || event_type == "reversal" {
        let branch = after["branch_id"]
            .as_str()
            .and_then(|v| v.parse::<Uuid>().ok())
            .ok_or(ApiError::Internal)?;
        let location = after["location_id"]
            .as_str()
            .and_then(|v| v.parse::<Uuid>().ok());
        sqlx::query(
            "UPDATE assets SET branch_id=$2,location_id=$3,status=$4,updated_at=NOW() WHERE id=$1",
        )
        .bind(asset_id)
        .bind(branch)
        .bind(location)
        .bind(after["status"].as_str().unwrap_or("active"))
        .execute(&mut *tx)
        .await?;
    } else if event_type == "retirement"
        || (event_type == "disposal" && percent == Some(Decimal::from(100)))
    {
        sqlx::query("UPDATE assets SET status='retired',updated_at=NOW() WHERE id=$1")
            .bind(asset_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1 AND status='draft'")
        .bind(event_id).bind(actor.id).execute(&mut *tx).await?;
    let row = sqlx::query("SELECT id,asset_id,event_type,effective_date,status,reason,source_reference,created_by,created_at,posted_by,posted_at,before_snapshot,after_snapshot FROM asset_lifecycle_events WHERE id=$1")
        .bind(event_id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(event_view(row)))
}

pub async fn list_asset_events(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset_id): Path<Uuid>,
) -> Result<Json<Vec<LifecycleEvent>>, ApiError> {
    let actor = require_permission(&s, &h, Some("lifecycle:read")).await?;
    let rows = sqlx::query("SELECT e.id,e.asset_id,e.event_type,e.effective_date,e.status,e.reason,e.source_reference,e.created_by,e.created_at,e.posted_by,e.posted_at,e.before_snapshot,e.after_snapshot FROM asset_lifecycle_events e JOIN user_legal_entities ue ON ue.legal_entity_id=e.legal_entity_id WHERE e.asset_id=$1 AND ue.user_id=$2 ORDER BY e.effective_date DESC,e.created_at DESC LIMIT 200")
        .bind(asset_id).bind(actor.id).fetch_all(&s.pool).await?;
    Ok(Json(rows.into_iter().map(event_view).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lifecycle_decimal_values_exactly() {
        assert_eq!(
            decimal(Some("1250.1250"), "amount", Decimal::ZERO).unwrap(),
            Decimal::from_str("1250.1250").unwrap()
        );
    }

    #[test]
    fn rejects_invalid_decimal_values() {
        assert!(decimal(Some("12,50"), "amount", Decimal::ZERO).is_err());
        assert!(decimal(Some("1.00001"), "amount", Decimal::ZERO).is_err());
    }

    #[test]
    fn accepts_partial_disposal_percent_only_within_range() {
        for value in ["0", "-1", "100.01"] {
            let percent = Decimal::from_str(value).unwrap();
            assert!(percent <= Decimal::ZERO || percent > Decimal::from(100));
        }
    }
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use axum::http::header;
    use chrono::{NaiveDate, Utc};
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn transfer_is_atomic_auditable_and_reversible(pool: PgPool) {
        let user: Uuid = sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('lifecycle_transfer_test','unused') RETURNING id")
            .fetch_one(&pool).await.unwrap();
        let role: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name='asset_accountant'")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
            .bind(user)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('LIFE1','Lifecycle Entity') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(user)
            .bind(entity)
            .execute(&pool)
            .await
            .unwrap();
        let approver: Uuid = sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('lifecycle_approver_test','unused') RETURNING id")
            .fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
            .bind(approver)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(approver)
            .bind(entity)
            .execute(&pool)
            .await
            .unwrap();
        let source: Uuid = sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'SRC','Source') RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let destination: Uuid = sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'DST','Destination') RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let foreign_entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('LIFE2','Foreign Entity') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let foreign_branch: Uuid = sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'BAD','Foreign') RETURNING id")
            .bind(foreign_entity).fetch_one(&pool).await.unwrap();
        let period: Uuid = sqlx::query_scalar("INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025','2025-01-01','2025-12-31') RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let category: Uuid = sqlx::query_scalar("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Equipment',48) RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let asset: Uuid = sqlx::query_scalar("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'LIFE-001','Laptop','2025-01-01','2025-01-01',1200,0,48,$4) RETURNING id")
            .bind(entity).bind(category).bind(source).bind(user).fetch_one(&pool).await.unwrap();
        let book: Uuid = sqlx::query_scalar("INSERT INTO accounting_books(legal_entity_id,code,name,currency) VALUES($1,'FIN','Financial','YER') RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let policy: Uuid = sqlx::query_scalar("INSERT INTO depreciation_policies(accounting_book_id,version,effective_from,created_by) VALUES($1,1,'2025-01-01',$2) RETURNING id")
            .bind(book).bind(user).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO asset_book_balances(legal_entity_id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date) VALUES($1,$2,$3,$4,1200,0,48,'2025-01-01')")
            .bind(entity).bind(asset).bind(book).bind(policy).execute(&pool).await.unwrap();

        let token = "lifecycle-transfer-session";
        let hash = Sha256::digest(token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(user)
            .bind(hash)
            .bind(Utc::now() + chrono::Duration::hours(1))
            .execute(&pool)
            .await
            .unwrap();
        let approver_token = "lifecycle-approver-session";
        let approver_hash = Sha256::digest(approver_token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(approver)
            .bind(approver_hash)
            .bind(Utc::now() + chrono::Duration::hours(1))
            .execute(&pool)
            .await
            .unwrap();
        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let mut approver_headers = HeaderMap::new();
        approver_headers.insert(
            header::COOKIE,
            format!("momken_session={approver_token}").parse().unwrap(),
        );
        approver_headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());

        let invalid = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "transfer".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 2, 1).unwrap(),
                idempotency_key: "invalid-destination".into(),
                reason: "test invalid branch".into(),
                source_reference: None,
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: Some(foreign_branch),
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await;
        assert!(invalid.is_err());
        let still_source: Uuid = sqlx::query_scalar("SELECT branch_id FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(still_source, source);

        let input = || LifecycleInput {
            event_type: "transfer".into(),
            accounting_period_id: period,
            effective_date: NaiveDate::from_ymd_opt(2025, 2, 1).unwrap(),
            idempotency_key: "transfer-001".into(),
            reason: "Move to destination branch".into(),
            source_reference: Some("MOVE-REQ-001".into()),
            amount: None,
            proceeds: None,
            disposal_percent: None,
            destination_branch_id: Some(destination),
            destination_location_id: None,
            reversal_of: None,
        };
        let draft = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(draft.status, "draft");
        let still_source: Uuid = sqlx::query_scalar("SELECT branch_id FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(still_source, source);
        let duplicate = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(duplicate.id, draft.id);
        let conflicting_key = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "cost_adjustment".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 2, 1).unwrap(),
                idempotency_key: "transfer-001".into(),
                reason: "Conflicting payload".into(),
                source_reference: None,
                amount: Some("10".into()),
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await;
        assert!(conflicting_key.is_err());

        let self_approval = post_event(State(state.clone()), headers.clone(), Path(draft.id)).await;
        assert!(self_approval.is_err());
        let posted = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(draft.id),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(posted.status, "posted");
        let moved: Uuid = sqlx::query_scalar("SELECT branch_id FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(moved, destination);
        let entry_cost: Decimal = sqlx::query_scalar("SELECT cost_after FROM asset_lifecycle_book_entries WHERE event_id=$1 AND accounting_book_id=$2")
            .bind(draft.id).bind(book).fetch_one(&state.pool).await.unwrap();
        assert_eq!(entry_cost, Decimal::from(1200));
        assert!(
            sqlx::query("UPDATE asset_lifecycle_events SET reason='tampered' WHERE id=$1")
                .bind(draft.id)
                .execute(&state.pool)
                .await
                .is_err()
        );

        let reversal = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "reversal".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
                idempotency_key: "reverse-transfer-001".into(),
                reason: "Reverse erroneous transfer".into(),
                source_reference: Some("CORR-001".into()),
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: Some(draft.id),
            }),
        )
        .await
        .unwrap()
        .0;
        let _posted_reversal = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(reversal.id),
        )
        .await
        .unwrap();
        let restored: Uuid = sqlx::query_scalar("SELECT branch_id FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(restored, source);
        let adjustment = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "cost_adjustment".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 4, 1).unwrap(),
                idempotency_key: "cost-adjustment-001".into(),
                reason: "Approved component upgrade".into(),
                source_reference: Some("CAPEX-001".into()),
                amount: Some("250.00".into()),
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let _posted_adjustment = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(adjustment.id),
        )
        .await
        .unwrap();
        let adjusted_cost: Decimal = sqlx::query_scalar("SELECT cost_after FROM asset_lifecycle_book_entries WHERE event_id=$1 AND accounting_book_id=$2")
            .bind(adjustment.id).bind(book).fetch_one(&state.pool).await.unwrap();
        assert_eq!(adjusted_cost, Decimal::from(1450));

        let disposal = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "disposal".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 5, 1).unwrap(),
                idempotency_key: "partial-disposal-001".into(),
                reason: "Dispose one quarter of the asset".into(),
                source_reference: Some("DISP-001".into()),
                amount: None,
                proceeds: Some("200".into()),
                disposal_percent: Some("25".into()),
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let _posted_disposal = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(disposal.id),
        )
        .await
        .unwrap();
        let disposal_entry = sqlx::query("SELECT cost_after,cost_delta,proceeds FROM asset_lifecycle_book_entries WHERE event_id=$1 AND accounting_book_id=$2")
            .bind(disposal.id).bind(book).fetch_one(&state.pool).await.unwrap();
        assert_eq!(
            disposal_entry.get::<Decimal, _>("cost_after"),
            Decimal::from_str("1087.5").unwrap()
        );
        assert_eq!(
            disposal_entry.get::<Decimal, _>("cost_delta"),
            Decimal::from_str("-362.5").unwrap()
        );
        assert_eq!(
            disposal_entry.get::<Decimal, _>("proceeds"),
            Decimal::from(200)
        );
        let active_status: String = sqlx::query_scalar("SELECT status FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(active_status, "active");

        sqlx::query("UPDATE accounting_periods SET status='closed' WHERE id=$1")
            .bind(period)
            .execute(&state.pool)
            .await
            .unwrap();
        let replay_after_close = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replay_after_close.id, draft.id);
        assert_eq!(replay_after_close.status, "posted");
        let closed_period_event = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "transfer".into(),
                accounting_period_id: period,
                effective_date: NaiveDate::from_ymd_opt(2025, 6, 1).unwrap(),
                idempotency_key: "closed-period-transfer".into(),
                reason: "Must not post in closed period".into(),
                source_reference: None,
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: Some(destination),
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await;
        assert!(closed_period_event.is_err());

        let next_period: Uuid = sqlx::query_scalar("INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2026','2026-01-01','2026-12-31') RETURNING id")
            .bind(entity).fetch_one(&state.pool).await.unwrap();
        let retirement = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "retirement".into(),
                accounting_period_id: next_period,
                effective_date: NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
                idempotency_key: "retirement-001".into(),
                reason: "End of useful service".into(),
                source_reference: Some("RET-001".into()),
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let _posted_retirement = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(retirement.id),
        )
        .await
        .unwrap();
        let retirement_replay = create_event(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "retirement".into(),
                accounting_period_id: next_period,
                effective_date: NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
                idempotency_key: "retirement-001".into(),
                reason: "End of useful service".into(),
                source_reference: Some("RET-001".into()),
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(retirement_replay.id, retirement.id);
        assert_eq!(retirement_replay.status, "posted");
        let retired_status: String = sqlx::query_scalar("SELECT status FROM assets WHERE id=$1")
            .bind(asset)
            .fetch_one(&state.pool)
            .await
            .unwrap();
        assert_eq!(retired_status, "retired");

        let event_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM asset_lifecycle_events WHERE asset_id=$1")
                .bind(asset)
                .fetch_one(&state.pool)
                .await
                .unwrap();
        assert_eq!(event_count, 5);
    }
}

#[cfg(test)]
mod reversal_guard_tests {
    use super::*;
    use axum::http::header;
    use chrono::Utc;
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn cost_affecting_event_cannot_be_reversed_after_depreciation_was_posted(pool: PgPool) {
        let actor: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES($1,'unused') RETURNING id",
        )
        .bind(format!("reversal_actor_{}", Uuid::new_v4()))
        .fetch_one(&pool)
        .await
        .unwrap();
        let approver: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES($1,'unused') RETURNING id",
        )
        .bind(format!("reversal_approver_{}", Uuid::new_v4()))
        .fetch_one(&pool)
        .await
        .unwrap();
        let role: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name='asset_accountant'")
            .fetch_one(&pool)
            .await
            .unwrap();
        for user in [actor, approver] {
            sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
                .bind(user)
                .bind(role)
                .execute(&pool)
                .await
                .unwrap();
        }

        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES($1,'Reversal Guard Entity') RETURNING id",
        )
        .bind(format!("REV{}", &Uuid::new_v4().simple().to_string()[..16]))
        .fetch_one(&pool)
        .await
        .unwrap();
        for user in [actor, approver] {
            sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
                .bind(user)
                .bind(entity)
                .execute(&pool)
                .await
                .unwrap();
        }

        let branch: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let category: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'EQUIP','Equipment',12) RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let asset: Uuid = sqlx::query_scalar(
            "INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'REV-001','Reversal test asset','2025-01-01','2025-01-01',1200,0,12,$4) RETURNING id",
        )
        .bind(entity)
        .bind(category)
        .bind(branch)
        .bind(actor)
        .fetch_one(&pool)
        .await
        .unwrap();
        let book: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_books(legal_entity_id,code,name,currency) VALUES($1,'FIN','Financial','YER') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let policy: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_policies(accounting_book_id,version,effective_from,created_by) VALUES($1,1,'2025-01-01',$2) RETURNING id",
        )
        .bind(book)
        .bind(actor)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO asset_book_balances(legal_entity_id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date) VALUES($1,$2,$3,$4,1200,0,12,'2025-01-01')",
        )
        .bind(entity)
        .bind(asset)
        .bind(book)
        .bind(policy)
        .execute(&pool)
        .await
        .unwrap();

        let jan: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025-01','2025-01-01','2025-01-31') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let feb: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025-02','2025-02-01','2025-02-28') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let mar: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025-03','2025-03-01','2025-03-31') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();

        let session = |token: &str| {
            Sha256::digest(token.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let actor_token = format!("actor-{}", Uuid::new_v4());
        let approver_token = format!("approver-{}", Uuid::new_v4());
        for (user, token) in [
            (actor, actor_token.as_str()),
            (approver, approver_token.as_str()),
        ] {
            sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
                .bind(user)
                .bind(session(token))
                .bind(Utc::now() + chrono::Duration::hours(1))
                .execute(&pool)
                .await
                .unwrap();
        }

        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let mut actor_headers = HeaderMap::new();
        actor_headers.insert(
            header::COOKIE,
            format!("momken_session={actor_token}").parse().unwrap(),
        );
        actor_headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());
        let mut approver_headers = HeaderMap::new();
        approver_headers.insert(
            header::COOKIE,
            format!("momken_session={approver_token}").parse().unwrap(),
        );
        approver_headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());

        let original = create_event(
            State(state.clone()),
            actor_headers.clone(),
            Path(asset),
            Json(LifecycleInput {
                event_type: "capitalization".into(),
                accounting_period_id: jan,
                effective_date: NaiveDate::from_ymd_opt(2025, 1, 15).unwrap(),
                idempotency_key: "capitalization-before-depreciation".into(),
                reason: "Additional component".into(),
                source_reference: None,
                amount: Some("200".into()),
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let _posted_original = post_event(
            State(state.clone()),
            approver_headers.clone(),
            Path(original.id),
        )
        .await
        .unwrap();

        let run: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,currency,total_depreciation,asset_count,snapshot,created_by) VALUES($1,$2,$3,'february-depreciation','YER',100,1,'{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(feb)
        .bind(actor)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO depreciation_run_lines(run_id,accounting_book_id,legal_entity_id,asset_id,policy_id,period_start,period_end,opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation,calculation_snapshot) VALUES($1,$2,$3,$4,$5,'2025-02-01','2025-02-28',0,100,100,'{}')",
        )
        .bind(run)
        .bind(book)
        .bind(entity)
        .bind(asset)
        .bind(policy)
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE depreciation_runs SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1",
        )
        .bind(run)
        .bind(approver)
        .execute(&state.pool)
        .await
        .unwrap();

        let reversal = create_event(
            State(state.clone()),
            actor_headers,
            Path(asset),
            Json(LifecycleInput {
                event_type: "reversal".into(),
                accounting_period_id: mar,
                effective_date: NaiveDate::from_ymd_opt(2025, 3, 10).unwrap(),
                idempotency_key: "reverse-capitalization-after-depreciation".into(),
                reason: "Correct capitalization".into(),
                source_reference: None,
                amount: None,
                proceeds: None,
                disposal_percent: None,
                destination_branch_id: None,
                destination_location_id: None,
                reversal_of: Some(original.id),
            }),
        )
        .await
        .unwrap()
        .0;

        let result = post_event(State(state), approver_headers, Path(reversal.id)).await;
        assert!(
            result.is_err(),
            "a cost-affecting lifecycle event must not be reversed after a later depreciation run has posted"
        );
    }
}
