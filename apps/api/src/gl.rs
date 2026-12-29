use crate::{
    auth::{ensure_origin, require_permission},
    db::AppState,
    error::ApiError,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, Row};
use std::{collections::HashMap, str::FromStr};
use uuid::Uuid;

#[derive(Debug, Clone)]
struct DraftLine {
    account_id: Uuid,
    asset_id: Option<Uuid>,
    debit: Decimal,
    credit: Decimal,
    description: String,
    dimensions: Value,
}
fn validate_line(debit: Decimal, credit: Decimal) -> Result<(), ApiError> {
    if debit < Decimal::ZERO
        || credit < Decimal::ZERO
        || ((debit > Decimal::ZERO) == (credit > Decimal::ZERO))
    {
        return Err(ApiError::Validation(
            "each journal line must contain exactly one positive debit or credit".into(),
        ));
    }
    Ok(())
}
fn journal_totals(lines: &[DraftLine]) -> Result<(Decimal, Decimal), ApiError> {
    if lines.is_empty() {
        return Err(ApiError::Validation(
            "journal must contain at least one line".into(),
        ));
    }
    let mut debit = Decimal::ZERO;
    let mut credit = Decimal::ZERO;
    for line in lines {
        validate_line(line.debit, line.credit)?;
        debit += line.debit;
        credit += line.credit;
    }
    if debit != credit {
        return Err(ApiError::Validation(format!(
            "journal is not balanced: debit {debit} differs from credit {credit}"
        )));
    }
    Ok((debit, credit))
}
fn push_pair(
    lines: &mut Vec<DraftLine>,
    debit_account: Uuid,
    credit_account: Uuid,
    asset: Option<Uuid>,
    amount: Decimal,
    description: &str,
) {
    if amount <= Decimal::ZERO {
        return;
    }
    lines.push(DraftLine {
        account_id: debit_account,
        asset_id: asset,
        debit: amount,
        credit: Decimal::ZERO,
        description: description.into(),
        dimensions: json!({}),
    });
    lines.push(DraftLine {
        account_id: credit_account,
        asset_id: asset,
        debit: Decimal::ZERO,
        credit: amount,
        description: description.into(),
        dimensions: json!({}),
    });
}
fn require_mapping_account(row: &sqlx::postgres::PgRow, key: &str) -> Result<Uuid, ApiError> {
    row.try_get::<Option<Uuid>, _>(key)?.ok_or_else(|| {
        ApiError::Validation(format!("GL mapping is missing required account: {key}"))
    })
}

#[derive(Deserialize)]
pub struct GlAccountInput {
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub account_type: String,
}
#[derive(Serialize, FromRow)]
pub struct GlAccount {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub account_type: String,
    pub is_active: bool,
}
pub async fn create_account(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<GlAccountInput>,
) -> Result<Json<GlAccount>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("gl:write")).await?;
    let code = i.code.trim().to_uppercase();
    let name = i.name.trim();
    if code.is_empty()
        || code.len() > 40
        || name.is_empty()
        || name.len() > 200
        || !["asset", "liability", "equity", "revenue", "expense"]
            .contains(&i.account_type.as_str())
    {
        return Err(ApiError::Validation(
            "account code, name and valid account_type are required".into(),
        ));
    }
    let row=sqlx::query_as::<_,GlAccount>("INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) SELECT $1,$2,$3,$4,$5 WHERE EXISTS(SELECT 1 FROM user_legal_entities WHERE legal_entity_id=$1 AND user_id=$5) RETURNING id,legal_entity_id,code,name,account_type,is_active")
 .bind(i.legal_entity_id).bind(code).bind(name).bind(i.account_type).bind(actor.id).fetch_optional(&s.pool).await?.ok_or(ApiError::Forbidden)?;
    Ok(Json(row))
}
#[derive(Deserialize)]
pub struct AccountQuery {
    pub legal_entity_id: Uuid,
}
pub async fn list_accounts(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<AccountQuery>,
) -> Result<Json<Vec<GlAccount>>, ApiError> {
    let actor = require_permission(&s, &h, Some("gl:read")).await?;
    let rows=sqlx::query_as::<_,GlAccount>("SELECT a.id,a.legal_entity_id,a.code,a.name,a.account_type,a.is_active FROM gl_accounts a JOIN user_legal_entities ue ON ue.legal_entity_id=a.legal_entity_id WHERE ue.user_id=$1 AND a.legal_entity_id=$2 ORDER BY a.code")
 .bind(actor.id).bind(q.legal_entity_id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct MappingInput {
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub event_type: String,
    pub effective_from: NaiveDate,
    pub fixed_asset_account_id: Option<Uuid>,
    pub accumulated_depreciation_account_id: Option<Uuid>,
    pub depreciation_expense_account_id: Option<Uuid>,
    pub offset_account_id: Option<Uuid>,
    pub proceeds_account_id: Option<Uuid>,
    pub gain_account_id: Option<Uuid>,
    pub loss_account_id: Option<Uuid>,
}
#[derive(Serialize, FromRow)]
pub struct GlMapping {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub event_type: String,
    pub effective_from: NaiveDate,
    pub is_active: bool,
}
pub async fn create_mapping(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<MappingInput>,
) -> Result<Json<GlMapping>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("gl:write")).await?;
    if ![
        "depreciation",
        "capitalization",
        "cost_adjustment",
        "disposal",
        "retirement",
    ]
    .contains(&i.event_type.as_str())
    {
        return Err(ApiError::Validation(
            "unsupported GL mapping event_type".into(),
        ));
    }
    let required: Vec<Uuid> = match i.event_type.as_str() {
        "depreciation" => vec![
            i.accumulated_depreciation_account_id.ok_or_else(|| {
                ApiError::Validation("accumulated depreciation account is required".into())
            })?,
            i.depreciation_expense_account_id.ok_or_else(|| {
                ApiError::Validation("depreciation expense account is required".into())
            })?,
        ],
        "capitalization" | "cost_adjustment" => vec![
            i.fixed_asset_account_id
                .ok_or_else(|| ApiError::Validation("fixed asset account is required".into()))?,
            i.offset_account_id
                .ok_or_else(|| ApiError::Validation("offset account is required".into()))?,
        ],
        _ => vec![
            i.fixed_asset_account_id
                .ok_or_else(|| ApiError::Validation("fixed asset account is required".into()))?,
            i.accumulated_depreciation_account_id.ok_or_else(|| {
                ApiError::Validation("accumulated depreciation account is required".into())
            })?,
            i.proceeds_account_id
                .ok_or_else(|| ApiError::Validation("proceeds account is required".into()))?,
            i.gain_account_id
                .ok_or_else(|| ApiError::Validation("gain account is required".into()))?,
            i.loss_account_id
                .ok_or_else(|| ApiError::Validation("loss account is required".into()))?,
        ],
    };
    let mut tx = s.pool.begin().await?;
    let book_ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounting_books b JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id WHERE b.id=$1 AND b.legal_entity_id=$2 AND ue.user_id=$3 AND b.is_active)")
 .bind(i.accounting_book_id).bind(i.legal_entity_id).bind(actor.id).fetch_one(&mut *tx).await?;
    if !book_ok {
        return Err(ApiError::NotFound);
    }
    for account in required {
        let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND is_active)").bind(account).bind(i.legal_entity_id).fetch_one(&mut *tx).await?;
        if !ok {
            return Err(ApiError::Validation(
                "all mapped accounts must be active and belong to the same legal entity".into(),
            ));
        }
    }
    let typed_accounts = [
        (i.fixed_asset_account_id, "asset"),
        (i.accumulated_depreciation_account_id, "asset"),
        (i.depreciation_expense_account_id, "expense"),
        (i.proceeds_account_id, "asset"),
        (i.gain_account_id, "revenue"),
        (i.loss_account_id, "expense"),
    ];
    for (account, expected_type) in typed_accounts {
        if let Some(account_id) = account {
            let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND account_type=$3 AND is_active)")
                .bind(account_id).bind(i.legal_entity_id).bind(expected_type).fetch_one(&mut *tx).await?;
            if !valid {
                return Err(ApiError::Validation(format!(
                    "mapped account must have account_type {expected_type}"
                )));
            }
        }
    }
    let row=sqlx::query_as::<_,GlMapping>("INSERT INTO asset_gl_mappings(legal_entity_id,accounting_book_id,event_type,effective_from,fixed_asset_account_id,accumulated_depreciation_account_id,depreciation_expense_account_id,offset_account_id,proceeds_account_id,gain_account_id,loss_account_id,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id,legal_entity_id,accounting_book_id,event_type,effective_from,is_active")
 .bind(i.legal_entity_id).bind(i.accounting_book_id).bind(i.event_type).bind(i.effective_from).bind(i.fixed_asset_account_id).bind(i.accumulated_depreciation_account_id).bind(i.depreciation_expense_account_id).bind(i.offset_account_id).bind(i.proceeds_account_id).bind(i.gain_account_id).bind(i.loss_account_id).bind(actor.id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct MappingQuery {
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Option<Uuid>,
}
pub async fn list_mappings(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<MappingQuery>,
) -> Result<Json<Vec<GlMapping>>, ApiError> {
    let actor = require_permission(&s, &h, Some("gl:read")).await?;
    let rows=sqlx::query_as::<_,GlMapping>("SELECT m.id,m.legal_entity_id,m.accounting_book_id,m.event_type,m.effective_from,m.is_active FROM asset_gl_mappings m JOIN user_legal_entities ue ON ue.legal_entity_id=m.legal_entity_id WHERE ue.user_id=$1 AND m.legal_entity_id=$2 AND ($3::uuid IS NULL OR m.accounting_book_id=$3) ORDER BY m.accounting_book_id,m.event_type,m.effective_from DESC")
        .bind(actor.id).bind(q.legal_entity_id).bind(q.accounting_book_id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct JournalPreviewInput {
    pub source_type: String,
    pub source_id: Uuid,
    pub accounting_book_id: Option<Uuid>,
    pub idempotency_key: String,
}
#[derive(Serialize, FromRow)]
pub struct JournalBatch {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub source_type: String,
    pub source_id: Uuid,
    pub currency: String,
    pub status: String,
    pub total_debit: Decimal,
    pub total_credit: Decimal,
    pub line_count: i32,
    pub created_at: DateTime<Utc>,
    pub exported_at: Option<DateTime<Utc>>,
}
#[derive(Serialize, FromRow)]
pub struct JournalLine {
    pub id: Uuid,
    pub journal_batch_id: Uuid,
    pub line_number: i32,
    pub account_id: Uuid,
    pub asset_id: Option<Uuid>,
    pub debit: Decimal,
    pub credit: Decimal,
    pub currency: String,
    pub dimensions: Value,
    pub description: String,
}
#[derive(Serialize)]
pub struct JournalView {
    pub batch: JournalBatch,
    pub lines: Vec<JournalLine>,
}

async fn load_journal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<JournalView, ApiError> {
    let batch=sqlx::query_as::<_,JournalBatch>("SELECT id,legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,currency,status,total_debit,total_credit,line_count,created_at,exported_at FROM journal_batches WHERE id=$1")
 .bind(id).fetch_one(&mut **tx).await?;
    let lines=sqlx::query_as::<_,JournalLine>("SELECT id,journal_batch_id,line_number,account_id,asset_id,debit,credit,currency,dimensions,description FROM journal_lines WHERE journal_batch_id=$1 ORDER BY line_number")
 .bind(id).fetch_all(&mut **tx).await?;
    Ok(JournalView { batch, lines })
}
async fn active_mapping(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    book: Uuid,
    event_type: &str,
    date: NaiveDate,
) -> Result<sqlx::postgres::PgRow, ApiError> {
    sqlx::query("SELECT m.* FROM asset_gl_mappings m WHERE m.accounting_book_id=$1 AND m.event_type=$2 AND m.is_active AND m.effective_from<=$3 ORDER BY m.effective_from DESC LIMIT 1")
 .bind(book).bind(event_type).bind(date).fetch_optional(&mut **tx).await?.ok_or_else(||ApiError::Validation(format!("no active GL mapping for {event_type} on {date}")))
}

pub async fn preview_journal(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<JournalPreviewInput>,
) -> Result<Json<JournalView>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("gl:write")).await?;
    if !["depreciation_run", "lifecycle_event"].contains(&i.source_type.as_str())
        || i.idempotency_key.trim().is_empty()
        || i.idempotency_key.len() > 120
    {
        return Err(ApiError::Validation(
            "source_type and idempotency_key are invalid".into(),
        ));
    }
    let mut tx = s.pool.begin().await?;
    let (entity, book, period, currency, effective, event_type, reversal_of, status): (
        Uuid,
        Uuid,
        Uuid,
        String,
        NaiveDate,
        String,
        Option<Uuid>,
        String,
    ) = if i.source_type == "depreciation_run" {
        let row=sqlx::query("SELECT r.legal_entity_id,r.accounting_book_id,r.accounting_period_id,r.currency,p.starts_on,r.status,NULL::varchar AS event_type,NULL::uuid AS reversal_of FROM depreciation_runs r JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE r.id=$1")
   .bind(i.source_id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
        (
            row.get("legal_entity_id"),
            row.get("accounting_book_id"),
            row.get("accounting_period_id"),
            row.get::<String, _>("currency"),
            row.get("starts_on"),
            "depreciation".to_string(),
            None,
            row.get::<String, _>("status"),
        )
    } else {
        let book = i.accounting_book_id.ok_or_else(|| {
            ApiError::Validation(
                "accounting_book_id is required for lifecycle journal preview".into(),
            )
        })?;
        let row=sqlx::query("SELECT e.legal_entity_id,e.accounting_period_id,e.effective_date,e.event_type,e.reversal_of,e.status,b.currency FROM asset_lifecycle_events e JOIN asset_lifecycle_book_entries le ON le.event_id=e.id AND le.accounting_book_id=$2 JOIN accounting_books b ON b.id=le.accounting_book_id WHERE e.id=$1")
   .bind(i.source_id).bind(book).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
        (
            row.get("legal_entity_id"),
            book,
            row.get("accounting_period_id"),
            row.get::<String, _>("currency"),
            row.get("effective_date"),
            row.get("event_type"),
            row.get::<Option<Uuid>, _>("reversal_of"),
            row.get("status"),
        )
    };
    let entity_access: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(entity)
    .fetch_one(&mut *tx)
    .await?;
    if !entity_access {
        return Err(ApiError::NotFound);
    }
    if status != "posted" {
        return Err(ApiError::Validation(
            "only posted subledger transactions can be journalized".into(),
        ));
    }
    if let Some(existing) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM journal_batches WHERE legal_entity_id=$1 AND idempotency_key=$2",
    )
    .bind(entity)
    .bind(i.idempotency_key.trim())
    .fetch_optional(&mut *tx)
    .await?
    {
        let view = load_journal(&mut tx, existing).await?;
        if view.batch.source_type != i.source_type
            || view.batch.source_id != i.source_id
            || view.batch.accounting_book_id != book
        {
            return Err(ApiError::Validation(
                "journal idempotency key was used for another source".into(),
            ));
        }
        tx.commit().await?;
        return Ok(Json(view));
    }
    if let Some(existing)=sqlx::query_scalar::<_,Uuid>("SELECT id FROM journal_batches WHERE accounting_book_id=$1 AND source_type=$2 AND source_id=$3").bind(book).bind(&i.source_type).bind(i.source_id).fetch_optional(&mut *tx).await?{
  let view=load_journal(&mut tx,existing).await?;tx.commit().await?;return Ok(Json(view));
 }
    let mut lines: Vec<DraftLine> = Vec::new();
    if i.source_type == "depreciation_run" {
        let m = active_mapping(&mut tx, book, "depreciation", effective).await?;
        let debit = require_mapping_account(&m, "depreciation_expense_account_id")?;
        let credit = require_mapping_account(&m, "accumulated_depreciation_account_id")?;
        let source_lines=sqlx::query("SELECT asset_id,depreciation_amount FROM depreciation_run_lines WHERE run_id=$1 ORDER BY asset_id").bind(i.source_id).fetch_all(&mut *tx).await?;
        for row in source_lines {
            let amount: Decimal = row.get("depreciation_amount");
            let asset: Uuid = row.get("asset_id");
            push_pair(
                &mut lines,
                debit,
                credit,
                Some(asset),
                amount,
                "Depreciation expense",
            );
        }
    } else if event_type == "reversal" {
        let original = reversal_of.ok_or(ApiError::Internal)?;
        let original_batch=sqlx::query("SELECT id FROM journal_batches WHERE source_type='lifecycle_event' AND source_id=$1 AND accounting_book_id=$2 AND status='exported'")
   .bind(original).bind(book).fetch_optional(&mut *tx).await?.ok_or_else(||ApiError::Validation("export the original lifecycle journal before previewing its reversal".into()))?;
        let original_id: Uuid = original_batch.get("id");
        let rows=sqlx::query("SELECT account_id,asset_id,debit,credit,description,dimensions FROM journal_lines WHERE journal_batch_id=$1 ORDER BY line_number").bind(original_id).fetch_all(&mut *tx).await?;
        for row in rows {
            lines.push(DraftLine {
                account_id: row.get("account_id"),
                asset_id: row.get("asset_id"),
                debit: row.get("credit"),
                credit: row.get("debit"),
                description: format!("Reversal: {}", row.get::<String, _>("description")),
                dimensions: row.get("dimensions"),
            });
        }
    } else {
        if event_type == "transfer" {
            return Err(ApiError::Validation(
                "transfers do not create financial journal entries".into(),
            ));
        }
        let m = active_mapping(&mut tx, book, &event_type, effective).await?;
        let entry=sqlx::query("SELECT asset_id,cost_delta,accumulated_depreciation_delta,proceeds,carrying_value_delta FROM asset_lifecycle_book_entries WHERE event_id=$1 AND accounting_book_id=$2")
   .bind(i.source_id).bind(book).fetch_one(&mut *tx).await?;
        let asset: Uuid = entry.get("asset_id");
        let cost_delta: Decimal = entry.get("cost_delta");
        let accum_delta: Decimal = entry.get("accumulated_depreciation_delta");
        let proceeds: Decimal = entry.get("proceeds");
        let carrying_delta: Decimal = entry.get("carrying_value_delta");
        match event_type.as_str() {
            "capitalization" | "cost_adjustment" => {
                let fixed = require_mapping_account(&m, "fixed_asset_account_id")?;
                let offset = require_mapping_account(&m, "offset_account_id")?;
                if cost_delta > Decimal::ZERO {
                    push_pair(
                        &mut lines,
                        fixed,
                        offset,
                        Some(asset),
                        cost_delta,
                        "Asset capitalization / cost adjustment",
                    );
                } else if cost_delta < Decimal::ZERO {
                    push_pair(
                        &mut lines,
                        offset,
                        fixed,
                        Some(asset),
                        -cost_delta,
                        "Asset cost reduction",
                    );
                }
            }
            "disposal" | "retirement" => {
                let fixed = require_mapping_account(&m, "fixed_asset_account_id")?;
                let accum = require_mapping_account(&m, "accumulated_depreciation_account_id")?;
                let proceeds_account = require_mapping_account(&m, "proceeds_account_id")?;
                let gain = require_mapping_account(&m, "gain_account_id")?;
                let loss = require_mapping_account(&m, "loss_account_id")?;
                if accum_delta < Decimal::ZERO {
                    lines.push(DraftLine {
                        account_id: accum,
                        asset_id: Some(asset),
                        debit: -accum_delta,
                        credit: Decimal::ZERO,
                        description: "Remove accumulated depreciation".into(),
                        dimensions: json!({}),
                    });
                }
                if proceeds > Decimal::ZERO {
                    lines.push(DraftLine {
                        account_id: proceeds_account,
                        asset_id: Some(asset),
                        debit: proceeds,
                        credit: Decimal::ZERO,
                        description: "Disposal proceeds".into(),
                        dimensions: json!({}),
                    });
                }
                if cost_delta < Decimal::ZERO {
                    lines.push(DraftLine {
                        account_id: fixed,
                        asset_id: Some(asset),
                        debit: Decimal::ZERO,
                        credit: -cost_delta,
                        description: "Remove asset cost".into(),
                        dimensions: json!({}),
                    });
                }
                if carrying_delta < Decimal::ZERO {
                    lines.push(DraftLine {
                        account_id: loss,
                        asset_id: Some(asset),
                        debit: -carrying_delta,
                        credit: Decimal::ZERO,
                        description: "Loss on disposal".into(),
                        dimensions: json!({}),
                    });
                }
                if carrying_delta > Decimal::ZERO {
                    lines.push(DraftLine {
                        account_id: gain,
                        asset_id: Some(asset),
                        debit: Decimal::ZERO,
                        credit: carrying_delta,
                        description: "Gain on disposal".into(),
                        dimensions: json!({}),
                    });
                }
            }
            _ => {
                return Err(ApiError::Validation(
                    "unsupported lifecycle event for GL journal".into(),
                ))
            }
        }
    }
    let (debit, credit) = journal_totals(&lines)?;
    let batch=sqlx::query_as::<_,JournalBatch>("INSERT INTO journal_batches(legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,idempotency_key,currency,total_debit,total_credit,line_count,snapshot,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id,legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,currency,status,total_debit,total_credit,line_count,created_at,exported_at")
 .bind(entity).bind(book).bind(period).bind(&i.source_type).bind(i.source_id).bind(i.idempotency_key.trim()).bind(&currency).bind(debit).bind(credit).bind(lines.len() as i32).bind(json!({"source_type":i.source_type,"source_id":i.source_id,"effective_date":effective})).bind(actor.id).fetch_one(&mut *tx).await?;
    for (index, line) in lines.iter().enumerate() {
        sqlx::query("INSERT INTO journal_lines(journal_batch_id,legal_entity_id,line_number,account_id,asset_id,debit,credit,currency,dimensions,description) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
   .bind(batch.id).bind(entity).bind(index as i32+1).bind(line.account_id).bind(line.asset_id).bind(line.debit).bind(line.credit).bind(&currency).bind(&line.dimensions).bind(&line.description).execute(&mut *tx).await?;
    }
    let view = load_journal(&mut tx, batch.id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

pub async fn get_journal(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<JournalView>, ApiError> {
    let actor = require_permission(&s, &h, Some("gl:read")).await?;
    let mut tx = s.pool.begin().await?;
    let entity:Option<Uuid>=sqlx::query_scalar("SELECT legal_entity_id FROM journal_batches WHERE id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=journal_batches.legal_entity_id AND ue.user_id=$2)").bind(id).bind(actor.id).fetch_optional(&mut *tx).await?;
    if entity.is_none() {
        return Err(ApiError::NotFound);
    }
    let view = load_journal(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(view))
}
pub async fn export_journal(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<JournalBatch>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("gl:write")).await?;
    let mut tx = s.pool.begin().await?;
    let batch=sqlx::query("SELECT b.*,p.status AS period_status FROM journal_batches b JOIN accounting_periods p ON p.id=b.accounting_period_id WHERE b.id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=b.legal_entity_id AND ue.user_id=$2) FOR UPDATE OF b")
  .bind(id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    if batch.get::<String, _>("status") == "exported" {
        let row=sqlx::query_as::<_,JournalBatch>("SELECT id,legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,currency,status,total_debit,total_credit,line_count,created_at,exported_at FROM journal_batches WHERE id=$1").bind(id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        return Ok(Json(row));
    }
    if batch.get::<String, _>("period_status") != "open" {
        return Err(ApiError::Validation(
            "journal export requires an open accounting period".into(),
        ));
    }
    let totals=sqlx::query("SELECT COALESCE(SUM(l.debit),0) AS debit,COALESCE(SUM(l.credit),0) AS credit,COUNT(*)::int AS line_count,BOOL_AND(a.is_active) AS all_accounts_active,BOOL_AND(l.currency=b.currency) AS currency_match FROM journal_lines l JOIN gl_accounts a ON a.id=l.account_id JOIN journal_batches b ON b.id=l.journal_batch_id WHERE l.journal_batch_id=$1").bind(id).fetch_one(&mut *tx).await?;
    let debit: Decimal = totals.get("debit");
    let credit: Decimal = totals.get("credit");
    let count: i32 = totals.get("line_count");
    let active: Option<bool> = totals.get("all_accounts_active");
    let currency_match: Option<bool> = totals.get("currency_match");
    let stored_debit: Decimal = batch.get("total_debit");
    let stored_credit: Decimal = batch.get("total_credit");
    let stored_count: i32 = batch.get("line_count");
    if count == 0
        || debit != credit
        || active != Some(true)
        || currency_match != Some(true)
        || debit != stored_debit
        || credit != stored_credit
        || count != stored_count
    {
        return Err(ApiError::Validation("journal export blocked: lines, active account mappings and balanced debit/credit totals are required".into()));
    }
    let row=sqlx::query_as::<_,JournalBatch>("UPDATE journal_batches SET status='exported',exported_by=$2,exported_at=NOW() WHERE id=$1 RETURNING id,legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,currency,status,total_debit,total_credit,line_count,created_at,exported_at").bind(id).bind(actor.id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct GlBalanceLineInput {
    pub account_id: Uuid,
    pub currency: String,
    pub debit_balance: String,
    pub credit_balance: String,
}
#[derive(Deserialize)]
pub struct GlBalanceImportInput {
    pub legal_entity_id: Uuid,
    pub accounting_period_id: Uuid,
    pub source_reference: String,
    pub idempotency_key: String,
    pub lines: Vec<GlBalanceLineInput>,
}
#[derive(Serialize)]
pub struct GlBalanceImportView {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_period_id: Uuid,
    pub source_reference: String,
    pub imported_at: DateTime<Utc>,
    pub line_count: i64,
}
fn parse_money(value: &str, field: &str) -> Result<Decimal, ApiError> {
    let n = Decimal::from_str(value.trim())
        .map_err(|_| ApiError::Validation(format!("{field} must be a decimal string")))?;
    if n < Decimal::ZERO || n.scale() > 4 {
        return Err(ApiError::Validation(format!(
            "{field} must be non-negative with at most four decimal places"
        )));
    }
    Ok(n)
}
pub async fn import_gl_balances(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<GlBalanceImportInput>,
) -> Result<Json<GlBalanceImportView>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("reconciliation:write")).await?;
    if i.source_reference.trim().is_empty()
        || i.source_reference.len() > 160
        || i.idempotency_key.trim().is_empty()
        || i.idempotency_key.len() > 120
        || i.lines.is_empty()
        || i.lines.len() > 5000
    {
        return Err(ApiError::Validation(
            "GL import requires source reference, idempotency key and 1–5000 lines".into(),
        ));
    }
    let mut tx = s.pool.begin().await?;
    let entity=sqlx::query("SELECT functional_currency FROM legal_entities WHERE id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities WHERE legal_entity_id=$1 AND user_id=$2)")
  .bind(i.legal_entity_id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let functional_currency: String = entity.get("functional_currency");
    let period_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM accounting_periods WHERE id=$1 AND legal_entity_id=$2)",
    )
    .bind(i.accounting_period_id)
    .bind(i.legal_entity_id)
    .fetch_one(&mut *tx)
    .await?;
    if !period_ok {
        return Err(ApiError::Validation(
            "GL import period must belong to the selected legal entity".into(),
        ));
    }
    if let Some(existing)=sqlx::query("SELECT id,source_reference,accounting_period_id,imported_at FROM gl_balance_imports WHERE legal_entity_id=$1 AND idempotency_key=$2 AND is_finalized=TRUE")
      .bind(i.legal_entity_id).bind(i.idempotency_key.trim()).fetch_optional(&mut *tx).await? {
        if existing.get::<String,_>("source_reference")!=i.source_reference.trim() || existing.get::<Uuid,_>("accounting_period_id")!=i.accounting_period_id {
            return Err(ApiError::Validation("GL import idempotency key was reused with a different source".into()));
        }
        let id:Uuid=existing.get("id");
        let stored=sqlx::query("SELECT account_id,currency,debit_balance,credit_balance FROM gl_balance_import_lines WHERE import_id=$1 ORDER BY account_id").bind(id).fetch_all(&mut *tx).await?;
        if stored.len()!=i.lines.len(){return Err(ApiError::Validation("GL import idempotency key was reused with a different line set".into()));}
        for line in &i.lines {
            let debit=parse_money(&line.debit_balance,"debit_balance")?;
            let credit=parse_money(&line.credit_balance,"credit_balance")?;
            let prior=stored.iter().find(|r|r.get::<Uuid,_>("account_id")==line.account_id).ok_or_else(||ApiError::Validation("GL import idempotency key was reused with different accounts".into()))?;
            if prior.get::<String,_>("currency")!=line.currency.trim() || prior.get::<Decimal,_>("debit_balance")!=debit || prior.get::<Decimal,_>("credit_balance")!=credit {
                return Err(ApiError::Validation("GL import idempotency key was reused with a different balance payload".into()));
            }
        }
        let count=stored.len() as i64;
        let view=GlBalanceImportView{id,legal_entity_id:i.legal_entity_id,accounting_period_id:i.accounting_period_id,source_reference:i.source_reference.trim().into(),imported_at:existing.get("imported_at"),line_count:count};
        tx.commit().await?;return Ok(Json(view));
    }
    let mut seen = HashMap::new();
    let mut total_debit = Decimal::ZERO;
    let mut total_credit = Decimal::ZERO;
    for line in &i.lines {
        if line.currency.trim() != functional_currency {
            return Err(ApiError::Validation(
                "GL balance currency must match the legal entity functional currency".into(),
            ));
        }
        let debit = parse_money(&line.debit_balance, "debit_balance")?;
        let credit = parse_money(&line.credit_balance, "credit_balance")?;
        if (debit > Decimal::ZERO) == (credit > Decimal::ZERO) {
            return Err(ApiError::Validation(
                "each GL balance line must contain exactly one positive debit or credit balance"
                    .into(),
            ));
        }
        if seen.insert(line.account_id, (debit, credit)).is_some() {
            return Err(ApiError::Validation(
                "GL import contains a duplicate account".into(),
            ));
        }
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND is_active)").bind(line.account_id).bind(i.legal_entity_id).fetch_one(&mut *tx).await?;
        if !valid {
            return Err(ApiError::Validation(
                "GL import accounts must be active and belong to the selected entity".into(),
            ));
        }
        total_debit += debit;
        total_credit += credit;
    }
    if total_debit != total_credit {
        return Err(ApiError::Validation(format!(
            "trial balance is unbalanced: debit {total_debit}, credit {total_credit}"
        )));
    }
    let import_id:Uuid=sqlx::query_scalar("INSERT INTO gl_balance_imports(legal_entity_id,accounting_period_id,source_reference,idempotency_key,imported_by) VALUES($1,$2,$3,$4,$5) RETURNING id")
  .bind(i.legal_entity_id).bind(i.accounting_period_id).bind(i.source_reference.trim()).bind(i.idempotency_key.trim()).bind(actor.id).fetch_one(&mut *tx).await?;
    for line in &i.lines {
        sqlx::query("INSERT INTO gl_balance_import_lines(import_id,legal_entity_id,account_id,currency,debit_balance,credit_balance) VALUES($1,$2,$3,$4,$5,$6)")
   .bind(import_id).bind(i.legal_entity_id).bind(line.account_id).bind(line.currency.trim()).bind(parse_money(&line.debit_balance,"debit_balance")?).bind(parse_money(&line.credit_balance,"credit_balance")?).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE gl_balance_imports SET is_finalized=TRUE WHERE id=$1 AND is_finalized=FALSE",
    )
    .bind(import_id)
    .execute(&mut *tx)
    .await?;
    let imported_at: DateTime<Utc> =
        sqlx::query_scalar("SELECT imported_at FROM gl_balance_imports WHERE id=$1")
            .bind(import_id)
            .fetch_one(&mut *tx)
            .await?;
    let view = GlBalanceImportView {
        id: import_id,
        legal_entity_id: i.legal_entity_id,
        accounting_period_id: i.accounting_period_id,
        source_reference: i.source_reference.trim().into(),
        imported_at,
        line_count: i.lines.len() as i64,
    };
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Deserialize)]
pub struct ReconciliationInput {
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub gl_import_id: Uuid,
}
#[derive(Serialize, FromRow)]
pub struct ReconciliationRun {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub gl_import_id: Uuid,
    pub status: String,
    pub matched_count: i32,
    pub unmatched_count: i32,
    pub total_difference: Decimal,
    pub created_at: DateTime<Utc>,
}
#[derive(Serialize, FromRow)]
pub struct ReconciliationLine {
    pub id: Uuid,
    pub run_id: Uuid,
    pub account_id: Uuid,
    pub currency: String,
    pub subledger_balance: Decimal,
    pub gl_balance: Decimal,
    pub difference: Decimal,
    pub status: String,
    pub source_references: Value,
}
#[derive(Serialize)]
pub struct ReconciliationView {
    pub run: ReconciliationRun,
    pub lines: Vec<ReconciliationLine>,
}
pub async fn reconcile_gl(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<ReconciliationInput>,
) -> Result<Json<ReconciliationView>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("reconciliation:write")).await?;
    let mut tx = s.pool.begin().await?;
    let scope=sqlx::query("SELECT b.legal_entity_id,b.currency,p.ends_on,gi.accounting_period_id FROM accounting_books b JOIN accounting_periods p ON p.id=$2 AND p.legal_entity_id=b.legal_entity_id JOIN gl_balance_imports gi ON gi.id=$3 AND gi.legal_entity_id=b.legal_entity_id WHERE b.id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=b.legal_entity_id AND ue.user_id=$4)")
 .bind(i.accounting_book_id).bind(i.accounting_period_id).bind(i.gl_import_id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let entity: Uuid = scope.get("legal_entity_id");
    let currency: String = scope.get("currency");
    let period_end: NaiveDate = scope.get("ends_on");
    let import_period: Uuid = scope.get("accounting_period_id");
    if import_period != i.accounting_period_id {
        return Err(ApiError::Validation(
            "GL balance import and reconciliation must use the same accounting period".into(),
        ));
    }
    let import_currencies:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM gl_balance_import_lines WHERE import_id=$1 AND currency<>$2)").bind(i.gl_import_id).bind(&currency).fetch_one(&mut *tx).await?;
    if !import_currencies {
        return Err(ApiError::Validation(
            "GL import currency must match the accounting book currency".into(),
        ));
    }
    let mut balances: HashMap<Uuid, (Decimal, Decimal, Value)> = HashMap::new();
    let sub=sqlx::query("SELECT l.account_id,SUM(l.debit-l.credit) AS balance,ARRAY_AGG(DISTINCT b.id) AS batch_ids FROM journal_lines l JOIN journal_batches b ON b.id=l.journal_batch_id JOIN accounting_periods p ON p.id=b.accounting_period_id WHERE b.accounting_book_id=$1 AND b.status='exported' AND p.ends_on<=$2 GROUP BY l.account_id")
  .bind(i.accounting_book_id).bind(period_end).fetch_all(&mut *tx).await?;
    for row in sub {
        let account: Uuid = row.get("account_id");
        let value: Decimal = row.get("balance");
        let batches: Vec<Uuid> = row.get("batch_ids");
        balances.insert(account, (value, Decimal::ZERO, json!(batches)));
    }
    let gl=sqlx::query("SELECT account_id,debit_balance-credit_balance AS balance FROM gl_balance_import_lines WHERE import_id=$1").bind(i.gl_import_id).fetch_all(&mut *tx).await?;
    for row in gl {
        let account: Uuid = row.get("account_id");
        let value: Decimal = row.get("balance");
        let entry = balances
            .entry(account)
            .or_insert((Decimal::ZERO, Decimal::ZERO, json!([])));
        entry.1 = value;
    }
    let mut matched = 0i32;
    let mut unmatched = 0i32;
    let mut total_difference = Decimal::ZERO;
    for (subledger, gl_balance, _) in balances.values() {
        let difference = *subledger - *gl_balance;
        if difference == Decimal::ZERO {
            matched += 1;
        } else {
            unmatched += 1;
            total_difference += difference.abs();
        }
    }
    let run_id:Uuid=sqlx::query_scalar("INSERT INTO reconciliation_runs(legal_entity_id,accounting_book_id,accounting_period_id,gl_import_id,matched_count,unmatched_count,total_difference,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
  .bind(entity).bind(i.accounting_book_id).bind(i.accounting_period_id).bind(i.gl_import_id).bind(matched).bind(unmatched).bind(total_difference).bind(actor.id).fetch_one(&mut *tx).await?;
    for (account, (subledger, gl_balance, refs)) in balances {
        let difference = subledger - gl_balance;
        let status = if difference == Decimal::ZERO {
            "matched"
        } else {
            "unmatched"
        };
        sqlx::query("INSERT INTO reconciliation_lines(run_id,legal_entity_id,account_id,currency,subledger_balance,gl_balance,difference,status,source_references) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
   .bind(run_id).bind(entity).bind(account).bind(&currency).bind(subledger).bind(gl_balance).bind(difference).bind(status).bind(refs).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE reconciliation_runs SET is_finalized=TRUE WHERE id=$1 AND is_finalized=FALSE",
    )
    .bind(run_id)
    .execute(&mut *tx)
    .await?;
    let run=sqlx::query_as::<_,ReconciliationRun>("SELECT id,legal_entity_id,accounting_book_id,accounting_period_id,gl_import_id,status,matched_count,unmatched_count,total_difference,created_at FROM reconciliation_runs WHERE id=$1")
  .bind(run_id).fetch_one(&mut *tx).await?;
    let lines=sqlx::query_as::<_,ReconciliationLine>("SELECT id,run_id,account_id,currency,subledger_balance,gl_balance,difference,status,source_references FROM reconciliation_lines WHERE run_id=$1 ORDER BY account_id").bind(run_id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(ReconciliationView { run, lines }))
}

#[derive(Deserialize)]
pub struct ReportQuery {
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Option<Uuid>,
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub status: Option<String>,
}
pub async fn run_report(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(report_type): Path<String>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let actor = require_permission(&s, &h, Some("reports:read")).await?;
    if q.from_date > q.to_date {
        return Err(ApiError::Validation(
            "from_date must not be after to_date".into(),
        ));
    }
    let allowed = [
        "asset_register",
        "cost_roll_forward",
        "accumulated_depreciation",
        "depreciation_expense",
        "net_book_value",
        "additions_disposals",
        "asset_movements",
    ];
    if !allowed.contains(&report_type.as_str()) {
        return Err(ApiError::Validation("unsupported report type".into()));
    }
    let entity_access: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(q.legal_entity_id)
    .fetch_one(&s.pool)
    .await?;
    if !entity_access {
        return Err(ApiError::NotFound);
    }
    if report_type != "asset_register" {
        let book = q.accounting_book_id.ok_or_else(|| {
            ApiError::Validation("accounting_book_id is required for this report".into())
        })?;
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM accounting_books WHERE id=$1 AND legal_entity_id=$2)",
        )
        .bind(book)
        .bind(q.legal_entity_id)
        .fetch_one(&s.pool)
        .await?;
        if !ok {
            return Err(ApiError::NotFound);
        }
    }
    let mut rows = Vec::new();
    match report_type.as_str() {
        "asset_register" => {
            let result=sqlx::query("SELECT id,asset_tag,name,branch_id,location_id,status,acquisition_date,acquisition_cost,residual_value,useful_life_months FROM assets WHERE legal_entity_id=$1 AND acquisition_date BETWEEN $2 AND $3 AND ($4::text IS NULL OR status=$4) ORDER BY asset_tag")
    .bind(q.legal_entity_id).bind(q.from_date).bind(q.to_date).bind(q.status.as_deref()).fetch_all(&s.pool).await?;
            for r in result {
                rows.push(json!({"asset_id":r.get::<Uuid,_>("id"),"asset_tag":r.get::<String,_>("asset_tag"),"name":r.get::<String,_>("name"),"branch_id":r.get::<Uuid,_>("branch_id"),"location_id":r.get::<Option<Uuid>,_>("location_id"),"status":r.get::<String,_>("status"),"acquisition_date":r.get::<NaiveDate,_>("acquisition_date"),"acquisition_cost":r.get::<Decimal,_>("acquisition_cost").to_string(),"residual_value":r.get::<Decimal,_>("residual_value").to_string(),"useful_life_months":r.get::<i32,_>("useful_life_months")}));
            }
        }
        "cost_roll_forward" => {
            let result=sqlx::query("SELECT a.id,a.asset_tag,ab.acquisition_cost+COALESCE(SUM(le.cost_delta) FILTER(WHERE e.status='posted' AND e.effective_date<$3),0) AS opening_cost,ab.acquisition_cost+COALESCE(SUM(le.cost_delta) FILTER(WHERE e.status='posted' AND e.effective_date<=$4),0) AS closing_cost,COALESCE(SUM(le.cost_delta) FILTER(WHERE e.status='posted' AND e.effective_date BETWEEN $3 AND $4),0) AS period_change FROM asset_book_balances ab JOIN assets a ON a.id=ab.asset_id LEFT JOIN asset_lifecycle_book_entries le ON le.asset_id=a.id AND le.accounting_book_id=ab.accounting_book_id LEFT JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE ab.legal_entity_id=$1 AND ab.accounting_book_id=$2 AND ($5::text IS NULL OR a.status=$5) GROUP BY a.id,a.asset_tag,ab.acquisition_cost ORDER BY a.asset_tag")
    .bind(q.legal_entity_id).bind(q.accounting_book_id).bind(q.from_date).bind(q.to_date).bind(q.status.as_deref()).fetch_all(&s.pool).await?;
            for r in result {
                rows.push(json!({"asset_id":r.get::<Uuid,_>("id"),"asset_tag":r.get::<String,_>("asset_tag"),"opening_cost":r.get::<Decimal,_>("opening_cost").to_string(),"period_change":r.get::<Decimal,_>("period_change").to_string(),"closing_cost":r.get::<Decimal,_>("closing_cost").to_string()}));
            }
        }
        "accumulated_depreciation" | "net_book_value" => {
            let result=sqlx::query("SELECT a.id,a.asset_tag,ab.acquisition_cost+COALESCE((SELECT SUM(le.cost_delta) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=a.id AND le.accounting_book_id=ab.accounting_book_id AND e.status='posted' AND e.effective_date>COALESCE(opening.effective_date,'0001-01-01'::date) AND e.effective_date<=$3),0) AS cost,COALESCE(opening.accumulated_depreciation,0)+COALESCE((SELECT SUM(l.depreciation_amount) FROM depreciation_run_lines l JOIN depreciation_runs r ON r.id=l.run_id JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE l.asset_id=a.id AND l.accounting_book_id=ab.accounting_book_id AND r.status='posted' AND p.ends_on>COALESCE(opening.effective_date,'0001-01-01'::date) AND p.ends_on<=$3),0)+COALESCE((SELECT SUM(le.accumulated_depreciation_delta) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=a.id AND le.accounting_book_id=ab.accounting_book_id AND e.status='posted' AND e.effective_date>COALESCE(opening.effective_date,'0001-01-01'::date) AND e.effective_date<=$3),0) AS accumulated,opening.import_id AS opening_import_id,opening.effective_date AS opening_effective_date,opening.source_reference AS opening_source_reference FROM asset_book_balances ab JOIN assets a ON a.id=ab.asset_id LEFT JOIN LATERAL (SELECT oad.accumulated_depreciation,oad.import_id,oad.effective_date,COALESCE((SELECT c.candidate_source_reference FROM opening_balance_evidence_conflicts c WHERE c.import_id=oad.import_id AND c.account_id=oad.account_id AND c.status='resolved' AND c.resolution='use_candidate_evidence'),obi.source_reference) AS source_reference FROM asset_opening_accumulated_depreciation oad JOIN opening_balance_imports obi ON obi.id=oad.import_id WHERE oad.asset_id=a.id AND oad.accounting_book_id=ab.accounting_book_id AND oad.legal_entity_id=ab.legal_entity_id AND obi.status='approved' AND oad.effective_date<=$3 ORDER BY oad.effective_date DESC,obi.created_at DESC LIMIT 1) opening ON TRUE WHERE ab.legal_entity_id=$1 AND ab.accounting_book_id=$2 AND ($4::text IS NULL OR a.status=$4) ORDER BY a.asset_tag")
    .bind(q.legal_entity_id).bind(q.accounting_book_id).bind(q.to_date).bind(q.status.as_deref()).fetch_all(&s.pool).await?;
            for r in result {
                let cost: Decimal = r.get("cost");
                let accumulated: Decimal = r.get("accumulated");
                let mut item = json!({"asset_id":r.get::<Uuid,_>("id"),"asset_tag":r.get::<String,_>("asset_tag"),"cost":cost.to_string(),"accumulated_depreciation":accumulated.to_string(),"opening_balance_import_id":r.get::<Option<Uuid>,_>("opening_import_id"),"opening_effective_date":r.get::<Option<NaiveDate>,_>("opening_effective_date").map(|date| date.to_string()),"opening_source_reference":r.get::<Option<String>,_>("opening_source_reference")});
                if report_type == "net_book_value" {
                    item["net_book_value"] = json!((cost - accumulated).to_string());
                }
                rows.push(item);
            }
        }
        "depreciation_expense" => {
            let result=sqlx::query("SELECT a.id,a.asset_tag,SUM(l.depreciation_amount) AS expense FROM depreciation_run_lines l JOIN depreciation_runs r ON r.id=l.run_id JOIN accounting_periods p ON p.id=r.accounting_period_id JOIN assets a ON a.id=l.asset_id WHERE r.legal_entity_id=$1 AND r.accounting_book_id=$2 AND r.status='posted' AND p.ends_on BETWEEN $3 AND $4 AND ($5::text IS NULL OR a.status=$5) GROUP BY a.id,a.asset_tag ORDER BY a.asset_tag")
    .bind(q.legal_entity_id).bind(q.accounting_book_id).bind(q.from_date).bind(q.to_date).bind(q.status.as_deref()).fetch_all(&s.pool).await?;
            for r in result {
                rows.push(json!({"asset_id":r.get::<Uuid,_>("id"),"asset_tag":r.get::<String,_>("asset_tag"),"depreciation_expense":r.get::<Decimal,_>("expense").to_string()}));
            }
        }
        "additions_disposals" => {
            let result=sqlx::query("SELECT e.event_type,COUNT(DISTINCT e.id)::bigint AS event_count,SUM(le.cost_delta) AS cost_change,SUM(le.proceeds) AS proceeds FROM asset_lifecycle_events e JOIN asset_lifecycle_book_entries le ON le.event_id=e.id WHERE e.legal_entity_id=$1 AND le.accounting_book_id=$2 AND e.status='posted' AND e.effective_date BETWEEN $3 AND $4 AND e.event_type IN ('capitalization','cost_adjustment','disposal','retirement') GROUP BY e.event_type ORDER BY e.event_type")
    .bind(q.legal_entity_id).bind(q.accounting_book_id).bind(q.from_date).bind(q.to_date).fetch_all(&s.pool).await?;
            for r in result {
                rows.push(json!({"event_type":r.get::<String,_>("event_type"),"event_count":r.get::<i64,_>("event_count"),"cost_change":r.get::<Decimal,_>("cost_change").to_string(),"proceeds":r.get::<Decimal,_>("proceeds").to_string()}));
            }
        }
        "asset_movements" => {
            let result=sqlx::query("SELECT id,asset_id,effective_date,reason,source_reference,before_snapshot,after_snapshot FROM asset_lifecycle_events e WHERE e.legal_entity_id=$1 AND e.event_type='transfer' AND e.status='posted' AND e.effective_date BETWEEN $2 AND $3 AND EXISTS(SELECT 1 FROM asset_book_balances ab WHERE ab.asset_id=e.asset_id AND ab.accounting_book_id=$4) ORDER BY e.effective_date,e.id")
    .bind(q.legal_entity_id).bind(q.from_date).bind(q.to_date).bind(q.accounting_book_id).fetch_all(&s.pool).await?;
            for r in result {
                rows.push(json!({"event_id":r.get::<Uuid,_>("id"),"asset_id":r.get::<Uuid,_>("asset_id"),"effective_date":r.get::<NaiveDate,_>("effective_date"),"reason":r.get::<String,_>("reason"),"source_reference":r.get::<Option<String>,_>("source_reference"),"before":r.get::<Value,_>("before_snapshot"),"after":r.get::<Value,_>("after_snapshot")}));
            }
        }
        _ => {}
    }
    Ok(Json(rows))
}

#[derive(Serialize, FromRow)]
pub struct AuditEvent {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub actor_id: Uuid,
    pub action: String,
    pub object_type: String,
    pub object_id: Uuid,
    pub occurred_at: DateTime<Utc>,
    pub effective_date: Option<NaiveDate>,
    pub correlation_reference: Option<String>,
    pub before_snapshot: Value,
    pub after_snapshot: Value,
}
#[derive(Deserialize)]
pub struct AuditQuery {
    pub legal_entity_id: Uuid,
    pub object_type: Option<String>,
    pub from_date: Option<DateTime<Utc>>,
    pub to_date: Option<DateTime<Utc>>,
    pub limit: Option<i64>,
}
pub async fn list_audit_events(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Vec<AuditEvent>>, ApiError> {
    let actor = require_permission(&s, &h, Some("audit:read")).await?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows=sqlx::query_as::<_,AuditEvent>("SELECT a.id,a.legal_entity_id,a.actor_id,a.action,a.object_type,a.object_id,a.occurred_at,a.effective_date,a.correlation_reference,a.before_snapshot,a.after_snapshot FROM audit_events a JOIN user_legal_entities ue ON ue.legal_entity_id=a.legal_entity_id WHERE ue.user_id=$1 AND a.legal_entity_id=$2 AND ($3::text IS NULL OR a.object_type=$3) AND ($4::timestamptz IS NULL OR a.occurred_at >= $4) AND ($5::timestamptz IS NULL OR a.occurred_at <= $5) ORDER BY a.occurred_at DESC LIMIT $6")
 .bind(actor.id).bind(q.legal_entity_id).bind(q.object_type.as_deref()).bind(q.from_date).bind(q.to_date).bind(limit).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn line(debit: Decimal, credit: Decimal) -> DraftLine {
        DraftLine {
            account_id: Uuid::nil(),
            asset_id: None,
            debit,
            credit,
            description: String::new(),
            dimensions: json!({}),
        }
    }

    #[test]
    fn accepts_balanced_debit_and_credit_lines() {
        let lines = vec![
            line(Decimal::from(125), Decimal::ZERO),
            line(Decimal::ZERO, Decimal::from(125)),
        ];
        assert_eq!(
            journal_totals(&lines).unwrap(),
            (Decimal::from(125), Decimal::from(125))
        );
    }
    #[test]
    fn rejects_unbalanced_journal_totals() {
        let lines = vec![
            line(Decimal::from(125), Decimal::ZERO),
            line(Decimal::ZERO, Decimal::from(120)),
        ];
        assert!(journal_totals(&lines).is_err());
    }
    #[test]
    fn rejects_lines_with_both_sides_or_no_amount() {
        assert!(validate_line(Decimal::from(1), Decimal::from(1)).is_err());
        assert!(validate_line(Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_line(Decimal::from(-1), Decimal::ZERO).is_err());
    }
    #[test]
    fn keeps_decimal_precision_without_float_conversion() {
        let amount = Decimal::from_str("0.1001").unwrap();
        let lines = vec![line(amount, Decimal::ZERO), line(Decimal::ZERO, amount)];
        assert_eq!(journal_totals(&lines).unwrap().0, amount);
    }
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use axum::http::{header, HeaderMap};
    use chrono::Utc;
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn journals_exports_audit_reports_and_reconciliation_are_controlled(pool: PgPool) {
        let user:Uuid=sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('gl_flow_test','unused') RETURNING id").fetch_one(&pool).await.unwrap();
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
        let entity:Uuid=sqlx::query_scalar("INSERT INTO legal_entities(code,name,functional_currency) VALUES('GL1','GL Entity','YER') RETURNING id").fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(user)
            .bind(entity)
            .execute(&pool)
            .await
            .unwrap();
        let branch:Uuid=sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id").bind(entity).fetch_one(&pool).await.unwrap();
        let category:Uuid=sqlx::query_scalar("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Assets',48) RETURNING id").bind(entity).fetch_one(&pool).await.unwrap();
        let period:Uuid=sqlx::query_scalar("INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'FY25','2025-01-01','2025-12-31') RETURNING id").bind(entity).fetch_one(&pool).await.unwrap();
        let book:Uuid=sqlx::query_scalar("INSERT INTO accounting_books(legal_entity_id,code,name,book_type,currency) VALUES($1,'FIN','Financial','financial','YER') RETURNING id").bind(entity).fetch_one(&pool).await.unwrap();
        let asset:Uuid=sqlx::query_scalar("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'GL-ASSET-1','Laptop','2025-01-01','2025-01-01',1000,0,48,$4) RETURNING id").bind(entity).bind(category).bind(branch).bind(user).fetch_one(&pool).await.unwrap();
        let policy:Uuid=sqlx::query_scalar("INSERT INTO depreciation_policies(accounting_book_id,version,method,convention,rounding_scale,effective_from,created_by) VALUES($1,1,'straight_line','full_month',2,'2025-01-01',$2) RETURNING id").bind(book).bind(user).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO asset_book_balances(legal_entity_id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date) VALUES($1,$2,$3,$4,1000,0,48,'2025-01-01')").bind(entity).bind(asset).bind(book).bind(policy).execute(&pool).await.unwrap();

        let token = "gl-flow-session";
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
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());
        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };

        let fixed = create_account(
            State(state.clone()),
            headers.clone(),
            Json(GlAccountInput {
                legal_entity_id: entity,
                code: "1500".into(),
                name: "Fixed Assets".into(),
                account_type: "asset".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        let offset = create_account(
            State(state.clone()),
            headers.clone(),
            Json(GlAccountInput {
                legal_entity_id: entity,
                code: "2000".into(),
                name: "Capitalization Clearing".into(),
                account_type: "liability".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        let expense = create_account(
            State(state.clone()),
            headers.clone(),
            Json(GlAccountInput {
                legal_entity_id: entity,
                code: "6100".into(),
                name: "Other Expense".into(),
                account_type: "expense".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        let payable = create_account(
            State(state.clone()),
            headers.clone(),
            Json(GlAccountInput {
                legal_entity_id: entity,
                code: "2100".into(),
                name: "Other Payable".into(),
                account_type: "liability".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        let _mapping = create_mapping(
            State(state.clone()),
            headers.clone(),
            Json(MappingInput {
                legal_entity_id: entity,
                accounting_book_id: book,
                event_type: "capitalization".into(),
                effective_from: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
                fixed_asset_account_id: Some(fixed.id),
                accumulated_depreciation_account_id: None,
                depreciation_expense_account_id: None,
                offset_account_id: Some(offset.id),
                proceeds_account_id: None,
                gain_account_id: None,
                loss_account_id: None,
            }),
        )
        .await
        .unwrap();

        let event:Uuid=sqlx::query_scalar("INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,amount,before_snapshot,after_snapshot,created_by) VALUES($1,$2,'capitalization',$3,'2025-02-01','draft','GL-CAP-1','Capitalization',100,'{}','{}',$4) RETURNING id")
            .bind(entity).bind(asset).bind(period).bind(user).fetch_one(&state.pool).await.unwrap();
        sqlx::query("INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,1000,100,1100,0,0,0,0,0,'{}')")
            .bind(event).bind(entity).bind(asset).bind(book).execute(&state.pool).await.unwrap();
        sqlx::query("UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1")
            .bind(event).bind(user).execute(&state.pool).await.unwrap();

        let preview = preview_journal(
            State(state.clone()),
            headers.clone(),
            Json(JournalPreviewInput {
                source_type: "lifecycle_event".into(),
                source_id: event,
                accounting_book_id: Some(book),
                idempotency_key: "GL-JOURNAL-1".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(preview.batch.status, "previewed");
        assert_eq!(preview.batch.total_debit, Decimal::from(100));
        assert_eq!(preview.batch.total_credit, Decimal::from(100));
        assert_eq!(preview.lines.len(), 2);
        let replay = preview_journal(
            State(state.clone()),
            headers.clone(),
            Json(JournalPreviewInput {
                source_type: "lifecycle_event".into(),
                source_id: event,
                accounting_book_id: Some(book),
                idempotency_key: "GL-JOURNAL-1".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replay.batch.id, preview.batch.id);
        let exported = export_journal(
            State(state.clone()),
            headers.clone(),
            Path(preview.batch.id),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(exported.status, "exported");
        let exported_again = export_journal(
            State(state.clone()),
            headers.clone(),
            Path(preview.batch.id),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(exported_again.id, exported.id);
        assert!(sqlx::query(
            "UPDATE journal_lines SET description='tampered' WHERE journal_batch_id=$1"
        )
        .bind(exported.id)
        .execute(&state.pool)
        .await
        .is_err());

        let import = import_gl_balances(
            State(state.clone()),
            headers.clone(),
            Json(GlBalanceImportInput {
                legal_entity_id: entity,
                accounting_period_id: period,
                source_reference: "TB-FY25".into(),
                idempotency_key: "TB-IMPORT-1".into(),
                lines: vec![
                    GlBalanceLineInput {
                        account_id: fixed.id,
                        currency: "YER".into(),
                        debit_balance: "100".into(),
                        credit_balance: "0".into(),
                    },
                    GlBalanceLineInput {
                        account_id: offset.id,
                        currency: "YER".into(),
                        debit_balance: "0".into(),
                        credit_balance: "90".into(),
                    },
                    GlBalanceLineInput {
                        account_id: expense.id,
                        currency: "YER".into(),
                        debit_balance: "10".into(),
                        credit_balance: "0".into(),
                    },
                    GlBalanceLineInput {
                        account_id: payable.id,
                        currency: "YER".into(),
                        debit_balance: "0".into(),
                        credit_balance: "20".into(),
                    },
                ],
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(import.line_count, 4);
        assert!(sqlx::query("INSERT INTO gl_balance_import_lines(import_id,legal_entity_id,account_id,currency,debit_balance,credit_balance) VALUES($1,$2,$3,'YER',1,0)")
            .bind(import.id).bind(entity).bind(fixed.id).execute(&state.pool).await.is_err());
        let import_replay = import_gl_balances(
            State(state.clone()),
            headers.clone(),
            Json(GlBalanceImportInput {
                legal_entity_id: entity,
                accounting_period_id: period,
                source_reference: "TB-FY25".into(),
                idempotency_key: "TB-IMPORT-1".into(),
                lines: vec![
                    GlBalanceLineInput {
                        account_id: fixed.id,
                        currency: "YER".into(),
                        debit_balance: "100".into(),
                        credit_balance: "0".into(),
                    },
                    GlBalanceLineInput {
                        account_id: offset.id,
                        currency: "YER".into(),
                        debit_balance: "0".into(),
                        credit_balance: "90".into(),
                    },
                    GlBalanceLineInput {
                        account_id: expense.id,
                        currency: "YER".into(),
                        debit_balance: "10".into(),
                        credit_balance: "0".into(),
                    },
                    GlBalanceLineInput {
                        account_id: payable.id,
                        currency: "YER".into(),
                        debit_balance: "0".into(),
                        credit_balance: "20".into(),
                    },
                ],
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(import_replay.id, import.id);
        let reconcile = reconcile_gl(
            State(state.clone()),
            headers.clone(),
            Json(ReconciliationInput {
                accounting_book_id: book,
                accounting_period_id: period,
                gl_import_id: import.id,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(reconcile.run.matched_count, 1);
        assert_eq!(reconcile.run.unmatched_count, 3);
        assert_eq!(reconcile.lines.len(), 4);
        assert_eq!(reconcile.run.total_difference, Decimal::from(40));
        assert!(sqlx::query("INSERT INTO reconciliation_lines(run_id,legal_entity_id,account_id,currency,subledger_balance,gl_balance,difference,status,source_references) VALUES($1,$2,$3,'YER',0,0,0,'matched','[]')")
            .bind(reconcile.run.id).bind(entity).bind(fixed.id).execute(&state.pool).await.is_err());

        // A reversal must not be journaled from an original batch that is only previewed.
        let pending_event:Uuid=sqlx::query_scalar("INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,amount,before_snapshot,after_snapshot,created_by) VALUES($1,$2,'capitalization',$3,'2025-03-01','draft','GL-CAP-PENDING','Pending capitalization',50,'{}','{}',$4) RETURNING id")
            .bind(entity).bind(asset).bind(period).bind(user).fetch_one(&state.pool).await.unwrap();
        sqlx::query("INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,1100,50,1150,0,0,0,0,0,'{}')")
            .bind(pending_event).bind(entity).bind(asset).bind(book).execute(&state.pool).await.unwrap();
        sqlx::query("UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1")
            .bind(pending_event).bind(user).execute(&state.pool).await.unwrap();
        let pending_original = preview_journal(
            State(state.clone()),
            headers.clone(),
            Json(JournalPreviewInput {
                source_type: "lifecycle_event".into(),
                source_id: pending_event,
                accounting_book_id: Some(book),
                idempotency_key: "GL-PENDING-ORIGINAL".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(pending_original.batch.status, "previewed");

        let reversal_event:Uuid=sqlx::query_scalar("INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,reversal_of,before_snapshot,after_snapshot,created_by) VALUES($1,$2,'reversal',$3,'2025-04-01','draft','GL-REVERSAL-PENDING','Reverse pending capitalization',$4,'{}','{}',$5) RETURNING id")
            .bind(entity).bind(asset).bind(period).bind(pending_event).bind(user).fetch_one(&state.pool).await.unwrap();
        sqlx::query("INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,1150,-50,1100,0,0,0,0,0,'{}')")
            .bind(reversal_event).bind(entity).bind(asset).bind(book).execute(&state.pool).await.unwrap();
        sqlx::query("UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1")
            .bind(reversal_event).bind(user).execute(&state.pool).await.unwrap();
        let rejected_reversal = preview_journal(
            State(state.clone()),
            headers.clone(),
            Json(JournalPreviewInput {
                source_type: "lifecycle_event".into(),
                source_id: reversal_event,
                accounting_book_id: Some(book),
                idempotency_key: "GL-REVERSAL-BLOCKED".into(),
            }),
        )
        .await;
        assert!(rejected_reversal.is_err());

        // Once the original journal is exported, its reversal can be previewed.
        let _ = export_journal(
            State(state.clone()),
            headers.clone(),
            Path(pending_original.batch.id),
        )
        .await
        .unwrap();
        let accepted_reversal = preview_journal(
            State(state.clone()),
            headers.clone(),
            Json(JournalPreviewInput {
                source_type: "lifecycle_event".into(),
                source_id: reversal_event,
                accounting_book_id: Some(book),
                idempotency_key: "GL-REVERSAL-EXPORTED".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(
            accepted_reversal.batch.total_debit,
            pending_original.batch.total_credit
        );
        assert_eq!(
            accepted_reversal.batch.total_credit,
            pending_original.batch.total_debit
        );

        let report = run_report(
            State(state.clone()),
            headers.clone(),
            Path("cost_roll_forward".into()),
            Query(ReportQuery {
                legal_entity_id: entity,
                accounting_book_id: Some(book),
                from_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
                to_date: NaiveDate::from_ymd_opt(2025, 12, 31).unwrap(),
                status: None,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(report.len(), 1);
        assert_eq!(
            Decimal::from_str(report[0]["opening_cost"].as_str().unwrap()).unwrap(),
            Decimal::from(1000)
        );
        assert_eq!(
            Decimal::from_str(report[0]["period_change"].as_str().unwrap()).unwrap(),
            Decimal::from(100)
        );
        assert_eq!(
            Decimal::from_str(report[0]["closing_cost"].as_str().unwrap()).unwrap(),
            Decimal::from(1100)
        );

        let audit = list_audit_events(
            State(state.clone()),
            headers.clone(),
            Query(AuditQuery {
                legal_entity_id: entity,
                object_type: Some("journal_batches".into()),
                from_date: None,
                to_date: None,
                limit: Some(20),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(audit.len(), 5);
        assert!(audit.iter().all(|event| event.actor_id == user));
        assert!(sqlx::query(
            "UPDATE audit_events SET action='tampered' WHERE object_type='journal_batches'"
        )
        .execute(&state.pool)
        .await
        .is_err());
    }
}
