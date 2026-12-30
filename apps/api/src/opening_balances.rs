//! Opening-balance reconciliation policy and validation.
//!
//! Approved v1 policy: ADR-0001 and ADR-0002.

use crate::error::ApiError;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

/// Deterministic v1 account normalization: debit-positive net = debit - credit.
pub fn debit_positive_net(debit: Decimal, credit: Decimal) -> Result<Decimal, ApiError> {
    validate_source_balance(debit, credit)?;
    Ok(debit - credit)
}

/// Source debit and credit columns are non-negative and mutually exclusive.
pub fn validate_source_balance(debit: Decimal, credit: Decimal) -> Result<(), ApiError> {
    if debit < Decimal::ZERO
        || credit < Decimal::ZERO
        || (debit > Decimal::ZERO && credit > Decimal::ZERO)
    {
        return Err(ApiError::Validation(
            "source debit and credit balances must be non-negative and only one side may be positive".into(),
        ));
    }
    Ok(())
}

/// v1 closing imports must be dated exactly on the accounting period end.
pub fn validate_closing_date(
    closing_date: NaiveDate,
    period_end: NaiveDate,
) -> Result<(), ApiError> {
    if closing_date != period_end {
        return Err(ApiError::Validation(
            "closing_date must equal the selected accounting period end".into(),
        ));
    }
    Ok(())
}

/// Evidence strength is ordered from strongest to weakest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EvidenceTier {
    OtherSupportingEvidence,
    FixedAssetRegister,
    ApprovedOpeningSchedule,
    SignedAuditedTrialBalance,
}

use crate::{
    auth::{ensure_origin, require_permission},
    db::AppState,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::str::FromStr;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct OpeningAccountLineInput {
    pub account_id: Uuid,
    pub debit_balance: String,
    pub credit_balance: String,
}

#[derive(Debug, Deserialize)]
pub struct AssetOpeningAccumulatedInput {
    pub asset_id: Uuid,
    pub account_id: Uuid,
    pub accumulated_depreciation: String,
}

#[derive(Debug, Deserialize)]
pub struct OpeningBalanceImportInput {
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub effective_date: NaiveDate,
    pub currency: String,
    pub evidence_tier: String,
    pub source_reference: String,
    pub evidence_reference: String,
    pub idempotency_key: String,
    pub accounts: Vec<OpeningAccountLineInput>,
    #[serde(default)]
    pub asset_opening_accumulated_depreciation: Vec<AssetOpeningAccumulatedInput>,
}

#[derive(Debug, Serialize)]
pub struct OpeningBalanceImportView {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub effective_date: NaiveDate,
    pub currency: String,
    pub evidence_tier: String,
    pub source_reference: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub account_line_count: i64,
    pub asset_line_count: i64,
    pub open_conflict_count: i64,
    pub resolved_conflict_count: i64,
}

fn parse_opening_amount(value: &str, field: &str) -> Result<Decimal, ApiError> {
    let amount = Decimal::from_str(value.trim())
        .map_err(|_| ApiError::Validation(format!("{field} must be a decimal string")))?;
    if amount < Decimal::ZERO || amount.scale() > 4 {
        return Err(ApiError::Validation(format!(
            "{field} must be non-negative with at most four decimal places"
        )));
    }
    Ok(amount)
}

fn sha256_hex(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn evidence_tier_valid(value: &str) -> bool {
    matches!(
        value,
        "signed_audited_trial_balance"
            | "approved_opening_schedule"
            | "fixed_asset_register"
            | "other_supporting_evidence"
    )
}

pub async fn create_opening_balance_import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OpeningBalanceImportInput>,
) -> Result<Json<OpeningBalanceImportView>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("gl:write")).await?;
    if input.source_reference.trim().is_empty()
        || input.source_reference.len() > 160
        || input.evidence_reference.trim().is_empty()
        || input.evidence_reference.len() > 500
        || input.idempotency_key.trim().is_empty()
        || input.idempotency_key.len() > 120
        || !evidence_tier_valid(&input.evidence_tier)
        || input.currency.trim().len() != 3
        || input.accounts.is_empty()
        || input.accounts.len() > 5000
        || input.asset_opening_accumulated_depreciation.len() > 10000
    {
        return Err(ApiError::Validation(
            "opening balance package metadata, evidence tier, currency and line counts are invalid"
                .into(),
        ));
    }
    let currency = input.currency.trim().to_ascii_uppercase();
    if !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(ApiError::Validation(
            "currency must be a three-letter ISO code".into(),
        ));
    }

    let payload = serde_json::to_string(&json!({
        "legal_entity_id": input.legal_entity_id,
        "accounting_book_id": input.accounting_book_id,
        "effective_date": input.effective_date,
        "currency": currency,
        "evidence_tier": input.evidence_tier,
        "source_reference": input.source_reference.trim(),
        "evidence_reference": input.evidence_reference.trim(),
        "accounts": input.accounts.iter().map(|line| json!({
            "account_id": line.account_id,
            "debit_balance": line.debit_balance.trim(),
            "credit_balance": line.credit_balance.trim()
        })).collect::<Vec<_>>(),
        "asset_opening_accumulated_depreciation": input.asset_opening_accumulated_depreciation.iter().map(|line| json!({
            "asset_id": line.asset_id,
            "account_id": line.account_id,
            "accumulated_depreciation": line.accumulated_depreciation.trim()
        })).collect::<Vec<_>>()
    })).map_err(|error| ApiError::Validation(format!("could not serialize opening balance evidence: {error}")))?;
    let payload_hash = sha256_hex(&payload);
    let mut tx = state.pool.begin().await?;
    let book = sqlx::query(
        "SELECT b.currency,b.legal_entity_id FROM accounting_books b          JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id          WHERE b.id=$1 AND b.legal_entity_id=$2 AND ue.user_id=$3 AND b.is_active",
    )
    .bind(input.accounting_book_id)
    .bind(input.legal_entity_id)
    .bind(actor.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let book_currency: String = book.get("currency");
    if book_currency.trim() != currency {
        return Err(ApiError::Validation(
            "opening balance currency must match the accounting book currency; FX conversion is not supported".into(),
        ));
    }

    if let Some(existing) = sqlx::query(
        "SELECT id,source_payload_sha256 FROM opening_balance_imports          WHERE legal_entity_id=$1 AND idempotency_key=$2",
    )
    .bind(input.legal_entity_id)
    .bind(input.idempotency_key.trim())
    .fetch_optional(&mut *tx)
    .await?
    {
        if existing.get::<String, _>("source_payload_sha256").trim() != payload_hash {
            return Err(ApiError::Validation(
                "opening balance idempotency key was reused with a different payload".into(),
            ));
        }
        let id: Uuid = existing.get("id");
        let view = load_opening_balance_view(&mut tx, id).await?;
        tx.commit().await?;
        return Ok(Json(view));
    }

    let mut seen_accounts = std::collections::HashSet::new();
    for line in &input.accounts {
        let debit = parse_opening_amount(&line.debit_balance, "debit_balance")?;
        let credit = parse_opening_amount(&line.credit_balance, "credit_balance")?;
        validate_source_balance(debit, credit)?;
        if !seen_accounts.insert(line.account_id) {
            return Err(ApiError::Validation(
                "opening package contains a duplicate GL account".into(),
            ));
        }
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND is_active)",
        )
        .bind(line.account_id)
        .bind(input.legal_entity_id)
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Err(ApiError::Validation(
                "opening account must be active and belong to the selected entity".into(),
            ));
        }
    }

    let import_id: Uuid = sqlx::query_scalar(
        "INSERT INTO opening_balance_imports(legal_entity_id,accounting_book_id,effective_date,currency,evidence_tier,source_reference,source_payload_sha256,evidence_reference,idempotency_key,created_by)          VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id",
    )
    .bind(input.legal_entity_id)
    .bind(input.accounting_book_id)
    .bind(input.effective_date)
    .bind(&currency)
    .bind(&input.evidence_tier)
    .bind(input.source_reference.trim())
    .bind(&payload_hash)
    .bind(input.evidence_reference.trim())
    .bind(input.idempotency_key.trim())
    .bind(actor.id)
    .fetch_one(&mut *tx)
    .await?;

    for line in &input.accounts {
        sqlx::query(
            "INSERT INTO opening_balance_accounts(import_id,legal_entity_id,accounting_book_id,effective_date,account_id,currency,debit_balance,credit_balance)              VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(import_id)
        .bind(input.legal_entity_id)
        .bind(input.accounting_book_id)
        .bind(input.effective_date)
        .bind(line.account_id)
        .bind(&currency)
        .bind(parse_opening_amount(&line.debit_balance, "debit_balance")?)
        .bind(parse_opening_amount(&line.credit_balance, "credit_balance")?)
        .execute(&mut *tx)
        .await?;
    }

    let mut seen_assets = std::collections::HashSet::new();
    for line in &input.asset_opening_accumulated_depreciation {
        let amount =
            parse_opening_amount(&line.accumulated_depreciation, "accumulated_depreciation")?;
        if !seen_assets.insert(line.asset_id) {
            return Err(ApiError::Validation(
                "opening package contains duplicate asset opening depreciation rows".into(),
            ));
        }
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM assets a JOIN asset_book_balances ab ON ab.asset_id=a.id              AND ab.accounting_book_id=$3 WHERE a.id=$1 AND a.legal_entity_id=$2)",
        )
        .bind(line.asset_id)
        .bind(input.legal_entity_id)
        .bind(input.accounting_book_id)
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Err(ApiError::Validation(
                "asset opening depreciation requires an asset assigned to the selected book".into(),
            ));
        }
        let mapped: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM asset_gl_mappings m WHERE m.accounting_book_id=$1              AND m.legal_entity_id=$2 AND m.event_type='depreciation' AND m.is_active              AND m.effective_from<=$3 AND m.accumulated_depreciation_account_id=$4              AND m.effective_from=(SELECT MAX(m2.effective_from) FROM asset_gl_mappings m2                WHERE m2.accounting_book_id=m.accounting_book_id AND m2.event_type='depreciation'                AND m2.is_active AND m2.effective_from<=$3))",
        )
        .bind(input.accounting_book_id)
        .bind(input.legal_entity_id)
        .bind(input.effective_date)
        .bind(line.account_id)
        .fetch_one(&mut *tx)
        .await?;
        if !mapped {
            return Err(ApiError::Validation("asset opening accumulated depreciation account must be the effective mapped accumulated-depreciation account on the cut-off date".into()));
        }
        let account_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND is_active)",
        )
        .bind(line.account_id)
        .bind(input.legal_entity_id)
        .fetch_one(&mut *tx)
        .await?;
        if !account_valid {
            return Err(ApiError::Validation(
                "asset opening depreciation account is invalid".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO asset_opening_accumulated_depreciation(import_id,legal_entity_id,accounting_book_id,effective_date,asset_id,account_id,currency,accumulated_depreciation,source_reference,evidence_reference,source_payload_sha256)              VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(import_id)
        .bind(input.legal_entity_id)
        .bind(input.accounting_book_id)
        .bind(input.effective_date)
        .bind(line.asset_id)
        .bind(line.account_id)
        .bind(&currency)
        .bind(amount)
        .bind(input.source_reference.trim())
        .bind(input.evidence_reference.trim())
        .bind(&payload_hash)
        .execute(&mut *tx)
        .await?;
    }

    let view = load_opening_balance_view(&mut tx, import_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn load_opening_balance_view(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<OpeningBalanceImportView, ApiError> {
    let row = sqlx::query(
        "SELECT id,legal_entity_id,accounting_book_id,effective_date,currency,evidence_tier,source_reference,status,created_at          FROM opening_balance_imports WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    let account_line_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM opening_balance_accounts WHERE import_id=$1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    let asset_line_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM asset_opening_accumulated_depreciation WHERE import_id=$1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    let open_conflict_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM opening_balance_evidence_conflicts WHERE import_id=$1 AND status='open'",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    let resolved_conflict_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM opening_balance_evidence_conflicts WHERE import_id=$1 AND status='resolved'",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(OpeningBalanceImportView {
        id: row.get("id"),
        legal_entity_id: row.get("legal_entity_id"),
        accounting_book_id: row.get("accounting_book_id"),
        effective_date: row.get("effective_date"),
        currency: row.get::<String, _>("currency").trim().into(),
        evidence_tier: row.get("evidence_tier"),
        source_reference: row.get("source_reference"),
        status: row.get("status"),
        created_at: row.get("created_at"),
        account_line_count,
        asset_line_count,
        open_conflict_count,
        resolved_conflict_count,
    })
}

#[derive(Debug, Deserialize)]
pub struct OpeningEvidenceConflictInput {
    pub account_id: Uuid,
    pub candidate_evidence_tier: String,
    pub candidate_source_reference: String,
    pub candidate_evidence_reference: String,
    pub candidate_debit_balance: String,
    pub candidate_credit_balance: String,
}

#[derive(Debug, Deserialize)]
pub struct ResolveOpeningEvidenceConflictInput {
    pub resolution: String,
    pub resolution_note: String,
}

#[derive(Debug, Serialize)]
pub struct OpeningEvidenceConflictView {
    pub id: Uuid,
    pub import_id: Uuid,
    pub account_id: Uuid,
    pub candidate_evidence_tier: String,
    pub candidate_source_reference: String,
    pub candidate_evidence_reference: String,
    pub candidate_payload_sha256: String,
    pub candidate_debit_balance: String,
    pub candidate_credit_balance: String,
    pub status: String,
    pub resolution: Option<String>,
    pub resolution_note: Option<String>,
}

async fn load_opening_evidence_conflict(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<OpeningEvidenceConflictView, ApiError> {
    let row = sqlx::query(
        "SELECT id,import_id,account_id,candidate_evidence_tier,candidate_source_reference,candidate_evidence_reference,candidate_payload_sha256,          candidate_debit_balance,candidate_credit_balance,status,resolution,resolution_note          FROM opening_balance_evidence_conflicts WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(OpeningEvidenceConflictView {
        id: row.get("id"),
        import_id: row.get("import_id"),
        account_id: row.get("account_id"),
        candidate_evidence_tier: row.get("candidate_evidence_tier"),
        candidate_source_reference: row.get("candidate_source_reference"),
        candidate_evidence_reference: row.get("candidate_evidence_reference"),
        candidate_payload_sha256: row
            .get::<String, _>("candidate_payload_sha256")
            .trim()
            .into(),
        candidate_debit_balance: row.get::<Decimal, _>("candidate_debit_balance").to_string(),
        candidate_credit_balance: row
            .get::<Decimal, _>("candidate_credit_balance")
            .to_string(),
        status: row.get("status"),
        resolution: row.get("resolution"),
        resolution_note: row.get("resolution_note"),
    })
}

pub async fn create_opening_balance_evidence_conflict(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(import_id): Path<Uuid>,
    Json(input): Json<OpeningEvidenceConflictInput>,
) -> Result<Json<OpeningEvidenceConflictView>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("gl:write")).await?;
    if !evidence_tier_valid(&input.candidate_evidence_tier)
        || input.candidate_source_reference.trim().is_empty()
        || input.candidate_source_reference.len() > 160
        || input.candidate_evidence_reference.trim().is_empty()
        || input.candidate_evidence_reference.len() > 500
    {
        return Err(ApiError::Validation(
            "alternative evidence tier and source references are required".into(),
        ));
    }
    let debit = parse_opening_amount(&input.candidate_debit_balance, "candidate_debit_balance")?;
    let credit = parse_opening_amount(&input.candidate_credit_balance, "candidate_credit_balance")?;
    validate_source_balance(debit, credit)?;
    let payload = serde_json::to_string(&json!({
        "import_id": import_id,
        "account_id": input.account_id,
        "evidence_tier": input.candidate_evidence_tier,
        "source_reference": input.candidate_source_reference.trim(),
        "evidence_reference": input.candidate_evidence_reference.trim(),
        "debit": debit.to_string(),
        "credit": credit.to_string()
    }))
    .map_err(|error| {
        ApiError::Validation(format!("could not serialize alternative evidence: {error}"))
    })?;
    let payload_hash = sha256_hex(&payload);
    let mut tx = state.pool.begin().await?;
    let package = sqlx::query(
        "SELECT legal_entity_id,accounting_book_id,status FROM opening_balance_imports WHERE id=$1 FOR UPDATE",
    )
    .bind(import_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let entity: Uuid = package.get("legal_entity_id");
    if package.get::<String, _>("status") != "pending" {
        return Err(ApiError::Validation(
            "evidence conflicts can only be recorded against pending opening packages".into(),
        ));
    }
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
    let primary = sqlx::query(
        "SELECT debit_balance,credit_balance FROM opening_balance_accounts WHERE import_id=$1 AND account_id=$2",
    )
    .bind(import_id)
    .bind(input.account_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::Validation("conflict account must already have a primary package balance".into()))?;
    let primary_debit: Decimal = primary.get("debit_balance");
    let primary_credit: Decimal = primary.get("credit_balance");
    if primary_debit == debit && primary_credit == credit {
        return Err(ApiError::Validation("alternative evidence has the same account balance; record corroborating evidence outside the conflict workflow".into()));
    }
    let conflict_id: Uuid = sqlx::query_scalar(
        "INSERT INTO opening_balance_evidence_conflicts(import_id,legal_entity_id,accounting_book_id,account_id,candidate_evidence_tier,candidate_source_reference,candidate_evidence_reference,candidate_payload_sha256,candidate_debit_balance,candidate_credit_balance,created_by)          VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) RETURNING id",
    )
    .bind(import_id)
    .bind(entity)
    .bind(package.get::<Uuid, _>("accounting_book_id"))
    .bind(input.account_id)
    .bind(&input.candidate_evidence_tier)
    .bind(input.candidate_source_reference.trim())
    .bind(input.candidate_evidence_reference.trim())
    .bind(payload_hash)
    .bind(debit)
    .bind(credit)
    .bind(actor.id)
    .fetch_one(&mut *tx)
    .await?;
    let view = load_opening_evidence_conflict(&mut tx, conflict_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

pub async fn list_opening_balance_evidence_conflicts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(import_id): Path<Uuid>,
) -> Result<Json<Vec<OpeningEvidenceConflictView>>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("gl:read")).await?;
    let entity: Option<Uuid> =
        sqlx::query_scalar("SELECT legal_entity_id FROM opening_balance_imports WHERE id=$1")
            .bind(import_id)
            .fetch_optional(&state.pool)
            .await?;
    let entity = entity.ok_or(ApiError::NotFound)?;
    let access: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(entity)
    .fetch_one(&state.pool)
    .await?;
    if !access {
        return Err(ApiError::NotFound);
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM opening_balance_evidence_conflicts WHERE import_id=$1 ORDER BY created_at,id",
    )
    .bind(import_id)
    .fetch_all(&state.pool)
    .await?;
    let mut tx = state.pool.begin().await?;
    let mut conflicts = Vec::with_capacity(ids.len());
    for id in ids {
        conflicts.push(load_opening_evidence_conflict(&mut tx, id).await?);
    }
    tx.commit().await?;
    Ok(Json(conflicts))
}

pub async fn resolve_opening_balance_evidence_conflict(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(conflict_id): Path<Uuid>,
    Json(input): Json<ResolveOpeningEvidenceConflictInput>,
) -> Result<Json<OpeningEvidenceConflictView>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("gl:opening_balance:approve")).await?;
    if !matches!(
        input.resolution.as_str(),
        "keep_package_evidence" | "use_candidate_evidence"
    ) || input.resolution_note.trim().is_empty()
        || input.resolution_note.len() > 500
    {
        return Err(ApiError::Validation(
            "resolution must select package or alternative evidence and include a reason".into(),
        ));
    }
    let mut tx = state.pool.begin().await?;
    let row = sqlx::query(
        "SELECT c.import_id,c.account_id,c.candidate_debit_balance,c.candidate_credit_balance,c.status,          i.legal_entity_id,i.status AS package_status FROM opening_balance_evidence_conflicts c          JOIN opening_balance_imports i ON i.id=c.import_id WHERE c.id=$1 FOR UPDATE OF i,c",
    )
    .bind(conflict_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let entity: Uuid = row.get("legal_entity_id");
    let access: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(entity)
    .fetch_one(&mut *tx)
    .await?;
    if !access {
        return Err(ApiError::NotFound);
    }
    if row.get::<String, _>("status") != "open"
        || row.get::<String, _>("package_status") != "pending"
    {
        return Err(ApiError::Validation(
            "only open conflicts on pending packages can be resolved".into(),
        ));
    }
    if input.resolution == "use_candidate_evidence" {
        let changed = sqlx::query(
            "UPDATE opening_balance_accounts SET debit_balance=$3,credit_balance=$4              WHERE import_id=$1 AND account_id=$2",
        )
        .bind(row.get::<Uuid, _>("import_id"))
        .bind(row.get::<Uuid, _>("account_id"))
        .bind(row.get::<Decimal, _>("candidate_debit_balance"))
        .bind(row.get::<Decimal, _>("candidate_credit_balance"))
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(ApiError::Validation(
                "primary opening balance row is missing for this conflict".into(),
            ));
        }
    }
    sqlx::query(
        "UPDATE opening_balance_evidence_conflicts SET status='resolved',resolution=$2,resolution_note=$3,resolved_by=$4,resolved_at=NOW() WHERE id=$1",
    )
    .bind(conflict_id)
    .bind(&input.resolution)
    .bind(input.resolution_note.trim())
    .bind(actor.id)
    .execute(&mut *tx)
    .await?;
    let view = load_opening_evidence_conflict(&mut tx, conflict_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

pub async fn approve_opening_balance_import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<OpeningBalanceImportView>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("gl:opening_balance:approve")).await?;
    let mut tx = state.pool.begin().await?;
    let package_status: Option<String> =
        sqlx::query_scalar("SELECT status FROM opening_balance_imports WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if package_status.as_deref() != Some("pending") {
        return Err(ApiError::Validation(
            "only pending opening balance packages can be approved".into(),
        ));
    }
    let unresolved_conflicts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM opening_balance_evidence_conflicts WHERE import_id=$1 AND status='open'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if unresolved_conflicts > 0 {
        return Err(ApiError::Validation(
            "all opening evidence conflicts must be resolved before package approval".into(),
        ));
    }
    let has_lines: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM opening_balance_accounts WHERE import_id=$1)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if !has_lines {
        return Err(ApiError::Validation(
            "opening package must contain at least one GL account balance before approval".into(),
        ));
    }
    let updated = sqlx::query(
        "UPDATE opening_balance_imports SET status='approved',approved_by=$2,approved_at=NOW()          WHERE id=$1 AND status='pending' AND EXISTS(SELECT 1 FROM user_legal_entities ue          WHERE ue.user_id=$2 AND ue.legal_entity_id=opening_balance_imports.legal_entity_id) RETURNING id",
    )
    .bind(id)
    .bind(actor.id)
    .fetch_optional(&mut *tx)
    .await?;
    if updated.is_none() {
        return Err(ApiError::Validation(
            "only pending opening balance packages can be approved".into(),
        ));
    }
    let view = load_opening_balance_view(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
pub struct ClosingBalanceLineInput {
    pub account_id: Uuid,
    pub debit_balance: String,
    pub credit_balance: String,
}

#[derive(Debug, Deserialize)]
pub struct ClosingTrialBalanceImportInput {
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub closing_date: NaiveDate,
    pub currency: String,
    pub source_reference: String,
    pub idempotency_key: String,
    pub lines: Vec<ClosingBalanceLineInput>,
}

#[derive(Debug, Serialize)]
pub struct ClosingTrialBalanceImportView {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub closing_date: NaiveDate,
    pub currency: String,
    pub balance_basis: String,
    pub source_reference: String,
    pub line_count: i64,
}

pub async fn import_closing_trial_balance(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ClosingTrialBalanceImportInput>,
) -> Result<Json<ClosingTrialBalanceImportView>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("reconciliation:write")).await?;
    if input.source_reference.trim().is_empty()
        || input.source_reference.len() > 160
        || input.idempotency_key.trim().is_empty()
        || input.idempotency_key.len() > 120
        || input.lines.is_empty()
        || input.lines.len() > 5000
        || input.currency.trim().len() != 3
    {
        return Err(ApiError::Validation(
            "closing trial balance metadata and 1–5000 lines are required".into(),
        ));
    }
    let currency = input.currency.trim().to_ascii_uppercase();
    if !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(ApiError::Validation(
            "currency must be a three-letter ISO code".into(),
        ));
    }
    let payload = serde_json::to_string(&json!({
        "entity": input.legal_entity_id,
        "book": input.accounting_book_id,
        "period": input.accounting_period_id,
        "closing_date": input.closing_date,
        "currency": currency,
        "source_reference": input.source_reference.trim(),
        "lines": input.lines.iter().map(|line| json!({
            "account_id": line.account_id,
            "debit_balance": line.debit_balance.trim(),
            "credit_balance": line.credit_balance.trim()
        })).collect::<Vec<_>>()
    }))
    .map_err(|error| {
        ApiError::Validation(format!(
            "could not serialize closing trial balance: {error}"
        ))
    })?;
    let payload_hash = sha256_hex(&payload);
    let mut tx = state.pool.begin().await?;
    let scope = sqlx::query(
        "SELECT b.currency,b.legal_entity_id,p.ends_on FROM accounting_books b          JOIN accounting_periods p ON p.id=$3 AND p.legal_entity_id=b.legal_entity_id          JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id          WHERE b.id=$1 AND b.legal_entity_id=$2 AND ue.user_id=$4 AND b.is_active",
    )
    .bind(input.accounting_book_id)
    .bind(input.legal_entity_id)
    .bind(input.accounting_period_id)
    .bind(actor.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let book_currency: String = scope.get("currency");
    let period_end: NaiveDate = scope.get("ends_on");
    validate_closing_date(input.closing_date, period_end)?;
    if book_currency.trim() != currency {
        return Err(ApiError::Validation("closing trial balance currency must match the accounting book; implicit FX conversion is disabled".into()));
    }
    if let Some(existing) = sqlx::query(
        "SELECT id,accounting_book_id,accounting_period_id,closing_date,currency,source_payload_sha256          FROM gl_balance_imports WHERE legal_entity_id=$1 AND idempotency_key=$2 AND is_finalized=TRUE",
    )
    .bind(input.legal_entity_id)
    .bind(input.idempotency_key.trim())
    .fetch_optional(&mut *tx)
    .await?
    {
        if existing.get::<Option<Uuid>, _>("accounting_book_id") != Some(input.accounting_book_id)
            || existing.get::<Uuid, _>("accounting_period_id") != input.accounting_period_id
            || existing.get::<Option<NaiveDate>, _>("closing_date") != Some(input.closing_date)
            || existing.get::<Option<String>, _>("currency").as_deref().map(str::trim) != Some(currency.as_str())
            || existing.get::<Option<String>, _>("source_payload_sha256").as_deref().map(str::trim) != Some(payload_hash.as_str())
        {
            return Err(ApiError::Validation("closing import idempotency key was reused with a different payload".into()));
        }
        let id: Uuid = existing.get("id");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM gl_balance_import_lines WHERE import_id=$1")
            .bind(id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        return Ok(Json(ClosingTrialBalanceImportView {
            id,
            legal_entity_id: input.legal_entity_id,
            accounting_book_id: input.accounting_book_id,
            accounting_period_id: input.accounting_period_id,
            closing_date: input.closing_date,
            currency,
            balance_basis: "period_end_closing_trial_balance".into(),
            source_reference: input.source_reference.trim().into(),
            line_count: count,
        }));
    }

    let mut seen = std::collections::HashSet::new();
    let mut debit_total = Decimal::ZERO;
    let mut credit_total = Decimal::ZERO;
    for line in &input.lines {
        if !seen.insert(line.account_id) {
            return Err(ApiError::Validation(
                "closing trial balance contains duplicate accounts".into(),
            ));
        }
        let debit = parse_opening_amount(&line.debit_balance, "debit_balance")?;
        let credit = parse_opening_amount(&line.credit_balance, "credit_balance")?;
        validate_source_balance(debit, credit)?;
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id=$1 AND legal_entity_id=$2 AND is_active)",
        )
        .bind(line.account_id)
        .bind(input.legal_entity_id)
        .fetch_one(&mut *tx)
        .await?;
        if !active {
            return Err(ApiError::Validation(
                "closing trial balance account must be active and belong to the selected entity"
                    .into(),
            ));
        }
        debit_total += debit;
        credit_total += credit;
    }
    if debit_total != credit_total {
        return Err(ApiError::Validation(
            "closing trial balance must balance: debit total differs from credit total".into(),
        ));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO gl_balance_imports(legal_entity_id,accounting_period_id,source_reference,idempotency_key,imported_by,balance_basis,accounting_book_id,closing_date,currency,source_payload_sha256)          VALUES($1,$2,$3,$4,$5,'period_end_closing_trial_balance',$6,$7,$8,$9) RETURNING id",
    )
    .bind(input.legal_entity_id)
    .bind(input.accounting_period_id)
    .bind(input.source_reference.trim())
    .bind(input.idempotency_key.trim())
    .bind(actor.id)
    .bind(input.accounting_book_id)
    .bind(input.closing_date)
    .bind(&currency)
    .bind(&payload_hash)
    .fetch_one(&mut *tx)
    .await?;
    for line in &input.lines {
        sqlx::query(
            "INSERT INTO gl_balance_import_lines(import_id,legal_entity_id,account_id,currency,debit_balance,credit_balance) VALUES($1,$2,$3,$4,$5,$6)",
        )
        .bind(id)
        .bind(input.legal_entity_id)
        .bind(line.account_id)
        .bind(&currency)
        .bind(parse_opening_amount(&line.debit_balance, "debit_balance")?)
        .bind(parse_opening_amount(&line.credit_balance, "credit_balance")?)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE gl_balance_imports SET is_finalized=TRUE WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(ClosingTrialBalanceImportView {
        id,
        legal_entity_id: input.legal_entity_id,
        accounting_book_id: input.accounting_book_id,
        accounting_period_id: input.accounting_period_id,
        closing_date: input.closing_date,
        currency,
        balance_basis: "period_end_closing_trial_balance".into(),
        source_reference: input.source_reference.trim().into(),
        line_count: input.lines.len() as i64,
    }))
}

#[derive(Debug, Deserialize)]
pub struct OpeningAwareReconciliationInput {
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub gl_import_id: Uuid,
}

#[derive(Debug)]
struct OpeningMovement {
    account_id: Uuid,
    debit: Decimal,
    credit: Decimal,
    source_type: String,
    source_id: Uuid,
    movement_date: NaiveDate,
}

fn add_opening_movement(
    balances: &mut std::collections::HashMap<Uuid, (Decimal, Vec<serde_json::Value>)>,
    opening_dates: &std::collections::HashMap<Uuid, NaiveDate>,
    movement: OpeningMovement,
    totals: &mut (Decimal, Decimal),
) -> Result<(), ApiError> {
    if movement.debit < Decimal::ZERO
        || movement.credit < Decimal::ZERO
        || (movement.debit > Decimal::ZERO && movement.credit > Decimal::ZERO)
    {
        return Err(ApiError::Validation(
            "derived subledger movement has invalid debit/credit sides".into(),
        ));
    }
    let cutoff = opening_dates.get(&movement.account_id).ok_or_else(|| {
        ApiError::Validation(format!(
            "missing approved opening baseline for mapped GL account {}",
            movement.account_id
        ))
    })?;
    if movement.movement_date <= *cutoff {
        return Ok(());
    }
    totals.0 += movement.debit;
    totals.1 += movement.credit;
    let entry = balances.get_mut(&movement.account_id).ok_or_else(|| {
        ApiError::Validation(format!(
            "movement account {} is outside the approved mapping scope",
            movement.account_id
        ))
    })?;
    entry.0 += movement.debit - movement.credit;
    entry.1.push(json!({
        "source_type": movement.source_type,
        "source_id": movement.source_id,
        "effective_date": movement.movement_date
    }));
    Ok(())
}

/// Reconciles a closing trial balance against approved opening balances plus source
/// subledger movements. Exported journal lines are not added as an independent stream.
pub async fn reconcile_opening_aware(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OpeningAwareReconciliationInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    ensure_origin(&headers, &state.web_origin)?;
    let actor = require_permission(&state, &headers, Some("reconciliation:write")).await?;
    let mut tx = state.pool.begin().await?;
    let scope = sqlx::query(
        "SELECT b.legal_entity_id,b.currency,p.starts_on,p.ends_on,gi.accounting_period_id AS import_period,          gi.accounting_book_id AS import_book,gi.closing_date,gi.currency AS import_currency,gi.balance_basis          FROM accounting_books b JOIN accounting_periods p ON p.id=$2 AND p.legal_entity_id=b.legal_entity_id          JOIN gl_balance_imports gi ON gi.id=$3 AND gi.legal_entity_id=b.legal_entity_id          WHERE b.id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=b.legal_entity_id AND ue.user_id=$4)",
    )
    .bind(input.accounting_book_id)
    .bind(input.accounting_period_id)
    .bind(input.gl_import_id)
    .bind(actor.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let entity: Uuid = scope.get("legal_entity_id");
    let currency: String = scope.get("currency");
    let period_start: NaiveDate = scope.get("starts_on");
    let period_end: NaiveDate = scope.get("ends_on");
    if scope.get::<Option<Uuid>, _>("import_book") != Some(input.accounting_book_id)
        || scope.get::<Uuid, _>("import_period") != input.accounting_period_id
        || scope.get::<Option<NaiveDate>, _>("closing_date") != Some(period_end)
        || scope.get::<Option<String>, _>("import_currency").as_deref() != Some(currency.as_str())
        || scope.get::<String, _>("balance_basis") != "period_end_closing_trial_balance"
    {
        return Err(ApiError::Validation("reconciliation requires an explicitly book-scoped closing trial balance dated at the accounting period end in the book currency".into()));
    }
    let existing = sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT result FROM opening_aware_reconciliation_runs WHERE accounting_book_id=$1 AND accounting_period_id=$2 AND gl_import_id=$3",
    )
    .bind(input.accounting_book_id)
    .bind(input.accounting_period_id)
    .bind(input.gl_import_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(result) = existing {
        tx.commit().await?;
        return Ok(Json(result));
    }

    // Resolve the latest active mapping for each event role at the selected closing date.
    let mappings = sqlx::query(
        "SELECT event_type,fixed_asset_account_id,accumulated_depreciation_account_id,          depreciation_expense_account_id,offset_account_id,proceeds_account_id,gain_account_id,loss_account_id          FROM asset_gl_mappings m WHERE accounting_book_id=$1 AND legal_entity_id=$2 AND is_active AND effective_from<=$4          AND (effective_from >= $3 OR effective_from=(SELECT MAX(m2.effective_from) FROM asset_gl_mappings m2          WHERE m2.accounting_book_id=m.accounting_book_id AND m2.event_type=m.event_type          AND m2.is_active AND m2.effective_from<$3))",
    )
    .bind(input.accounting_book_id)
    .bind(entity)
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&mut *tx)
    .await?;
    let mut mapped_accounts = std::collections::HashSet::new();
    for mapping in &mappings {
        for field in [
            "fixed_asset_account_id",
            "accumulated_depreciation_account_id",
            "depreciation_expense_account_id",
            "offset_account_id",
            "proceeds_account_id",
            "gain_account_id",
            "loss_account_id",
        ] {
            if let Some(account) = mapping.get::<Option<Uuid>, _>(field) {
                mapped_accounts.insert(account);
            }
        }
    }
    if mapped_accounts.is_empty() {
        return Err(ApiError::Validation(
            "no active effective-dated asset GL mappings exist for this book and closing date"
                .into(),
        ));
    }

    // Select the latest approved opening baseline for each mapped account before the
    // first day of the selected period. A zero balance must be explicitly supplied.
    // A reversal may reference an older mapping snapshot. Include its original
    // exported journal accounts in the reconciliation scope before baseline lookup.
    let reversal_accounts = sqlx::query(
        "SELECT DISTINCT jl.account_id FROM asset_lifecycle_events e \
         JOIN journal_batches jb ON jb.source_type='lifecycle_event' AND jb.source_id=e.reversal_of \
           AND jb.accounting_book_id=$1 AND jb.status='exported' \
         JOIN journal_lines jl ON jl.journal_batch_id=jb.id \
         WHERE e.legal_entity_id=$2 AND e.event_type='reversal' AND e.status='posted' \
           AND e.effective_date>=$3 AND e.effective_date<=$4",
    )
    .bind(input.accounting_book_id)
    .bind(entity)
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&mut *tx)
    .await?;
    for row in reversal_accounts {
        mapped_accounts.insert(row.get("account_id"));
    }

    let opening_rows = sqlx::query(
        "SELECT DISTINCT ON(oba.account_id) oba.account_id,oba.debit_balance-oba.credit_balance AS net_balance,          obi.id AS opening_import_id,obi.effective_date,obi.source_reference          FROM opening_balance_accounts oba JOIN opening_balance_imports obi ON obi.id=oba.import_id          WHERE obi.legal_entity_id=$1 AND obi.accounting_book_id=$2 AND obi.currency=$3          AND obi.status='approved' AND obi.effective_date<$4          ORDER BY oba.account_id,obi.effective_date DESC,obi.created_at DESC",
    )
    .bind(entity)
    .bind(input.accounting_book_id)
    .bind(&currency)
    .bind(period_start)
    .fetch_all(&mut *tx)
    .await?;
    let mut balances: std::collections::HashMap<Uuid, (Decimal, Vec<serde_json::Value>)> =
        std::collections::HashMap::new();
    let mut opening_dates: std::collections::HashMap<Uuid, NaiveDate> =
        std::collections::HashMap::new();
    let mut baseline_imports = std::collections::HashSet::new();
    let mut baseline_date: Option<NaiveDate> = None;
    for row in opening_rows {
        let account: Uuid = row.get("account_id");
        if !mapped_accounts.contains(&account) {
            continue;
        }
        let date: NaiveDate = row.get("effective_date");
        if baseline_date.is_some_and(|existing| existing != date) {
            return Err(ApiError::Validation("all mapped GL accounts must use the same approved opening cut-off date for v1 reconciliation".into()));
        }
        baseline_date = Some(date);
        opening_dates.insert(account, date);
        let opening_import: Uuid = row.get("opening_import_id");
        baseline_imports.insert(opening_import);
        let package_source: String = row.get("source_reference");
        let conflict_rows = sqlx::query(
            "SELECT id,candidate_source_reference,candidate_payload_sha256,resolution FROM opening_balance_evidence_conflicts WHERE import_id=$1 AND account_id=$2 AND status='resolved' ORDER BY created_at",
        )
        .bind(opening_import)
        .bind(account)
        .fetch_all(&mut *tx)
        .await?;
        let mut selected_source = package_source.clone();
        let mut source_references = vec![json!({
            "source_type": "opening_balance",
            "source_id": opening_import,
            "source_reference": package_source,
            "effective_date": date
        })];
        for conflict in conflict_rows {
            let resolution: String = conflict.get("resolution");
            let candidate_reference: String = conflict.get("candidate_source_reference");
            let selected = resolution == "use_candidate_evidence";
            if selected {
                selected_source = candidate_reference.clone();
            }
            source_references.push(json!({
                "source_type": "opening_balance_evidence_conflict",
                "source_id": conflict.get::<Uuid, _>("id"),
                "source_reference": candidate_reference,
                "payload_sha256": conflict.get::<String, _>("candidate_payload_sha256").trim(),
                "resolution": resolution,
                "selected": selected
            }));
        }
        if let Some(primary) = source_references.first_mut() {
            primary["source_reference"] = json!(selected_source);
        }
        balances.insert(account, (row.get("net_balance"), source_references));
    }
    let missing_baseline_accounts = mapped_accounts
        .iter()
        .filter(|account| !opening_dates.contains_key(*account))
        .map(Uuid::to_string)
        .collect::<Vec<_>>();
    if !missing_baseline_accounts.is_empty() {
        let blocked = json!({
            "status": "blocked_missing_opening_baseline",
            "legal_entity_id": entity,
            "accounting_book_id": input.accounting_book_id,
            "accounting_period_id": input.accounting_period_id,
            "gl_import_id": input.gl_import_id,
            "missing_baseline_accounts": missing_baseline_accounts,
            "message": "Each mapped GL account requires an approved opening balance, including an explicit zero balance where applicable."
        });
        tx.commit().await?;
        return Ok(Json(blocked));
    }
    let cutoff = baseline_date.ok_or_else(|| {
        ApiError::Validation(
            "no approved opening baseline exists for the mapped reconciliation scope".into(),
        )
    })?;

    let mut movement_totals = (Decimal::ZERO, Decimal::ZERO);
    let depreciation_rows = sqlx::query(
        "SELECT r.id AS source_id,p.ends_on AS movement_date,l.depreciation_amount,          m.depreciation_expense_account_id,m.accumulated_depreciation_account_id          FROM depreciation_runs r JOIN accounting_periods p ON p.id=r.accounting_period_id          JOIN depreciation_run_lines l ON l.run_id=r.id          JOIN LATERAL (SELECT m1.* FROM asset_gl_mappings m1 WHERE m1.accounting_book_id=r.accounting_book_id            AND m1.event_type='depreciation' AND m1.is_active AND m1.effective_from<=p.ends_on            ORDER BY m1.effective_from DESC LIMIT 1) m ON TRUE          WHERE r.accounting_book_id=$1 AND r.legal_entity_id=$2 AND r.status='posted'            AND p.ends_on>=$3 AND p.ends_on<=$4",
    )
    .bind(input.accounting_book_id)
    .bind(entity)
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&mut *tx)
    .await?;
    for row in depreciation_rows {
        let source_id: Uuid = row.get("source_id");
        let date: NaiveDate = row.get("movement_date");
        let amount: Decimal = row.get("depreciation_amount");
        let expense: Uuid = row
            .get::<Option<Uuid>, _>("depreciation_expense_account_id")
            .ok_or_else(|| {
                ApiError::Validation(
                    "effective depreciation mapping is missing expense account".into(),
                )
            })?;
        let accumulated: Uuid = row
            .get::<Option<Uuid>, _>("accumulated_depreciation_account_id")
            .ok_or_else(|| {
                ApiError::Validation(
                    "effective depreciation mapping is missing accumulated-depreciation account"
                        .into(),
                )
            })?;
        add_opening_movement(
            &mut balances,
            &opening_dates,
            OpeningMovement {
                account_id: expense,
                debit: amount,
                credit: Decimal::ZERO,
                source_type: "depreciation_run".into(),
                source_id,
                movement_date: date,
            },
            &mut movement_totals,
        )?;
        add_opening_movement(
            &mut balances,
            &opening_dates,
            OpeningMovement {
                account_id: accumulated,
                debit: Decimal::ZERO,
                credit: amount,
                source_type: "depreciation_run".into(),
                source_id,
                movement_date: date,
            },
            &mut movement_totals,
        )?;
    }

    let lifecycle_rows = sqlx::query(
        "SELECT e.id AS source_id,e.event_type,COALESCE(original.event_type,e.event_type) AS mapping_event_type,          e.effective_date,le.cost_delta,le.accumulated_depreciation_delta,le.proceeds,le.carrying_value_delta,          e.reversal_of,m.fixed_asset_account_id,m.accumulated_depreciation_account_id,          m.offset_account_id,m.proceeds_account_id,m.gain_account_id,m.loss_account_id          FROM asset_lifecycle_events e JOIN asset_lifecycle_book_entries le ON le.event_id=e.id AND le.accounting_book_id=$1          LEFT JOIN asset_lifecycle_events original ON original.id=e.reversal_of          JOIN LATERAL (SELECT m1.* FROM asset_gl_mappings m1 WHERE m1.accounting_book_id=$1            AND m1.event_type=COALESCE(original.event_type,e.event_type) AND m1.is_active AND m1.effective_from<=e.effective_date            ORDER BY m1.effective_from DESC LIMIT 1) m ON TRUE          WHERE e.legal_entity_id=$2 AND e.status='posted' AND e.effective_date>=$3 AND e.effective_date<=$4            AND e.event_type IN ('capitalization','cost_adjustment','disposal','retirement','reversal')",
    )
    .bind(input.accounting_book_id)
    .bind(entity)
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&mut *tx)
    .await?;
    for row in lifecycle_rows {
        let source_id: Uuid = row.get("source_id");
        let event_type: String = row.get("event_type");
        let mapped_type: String = row.get("mapping_event_type");
        let date: NaiveDate = row.get("effective_date");
        let cost_delta: Decimal = row.get("cost_delta");
        let accum_delta: Decimal = row.get("accumulated_depreciation_delta");
        let proceeds: Decimal = row.get("proceeds");
        let carrying: Decimal = row.get("carrying_value_delta");
        if event_type == "reversal" {
            let original: Option<Uuid> = row.get("reversal_of");
            let original_id = original.ok_or_else(|| {
                ApiError::Validation("reversal has no original lifecycle event".into())
            })?;
            let original_batch: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM journal_batches WHERE source_type='lifecycle_event' AND source_id=$1 AND accounting_book_id=$2 AND status='exported'",
            ).bind(original_id).bind(input.accounting_book_id).fetch_optional(&mut *tx).await?;
            let batch = original_batch.ok_or_else(|| {
                ApiError::Validation(
                    "reversal requires the original exported journal as its exact source evidence"
                        .into(),
                )
            })?;
            let original_lines = sqlx::query(
                "SELECT account_id,debit,credit FROM journal_lines WHERE journal_batch_id=$1",
            )
            .bind(batch)
            .fetch_all(&mut *tx)
            .await?;
            for line in original_lines {
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: line.get("account_id"),
                        debit: line.get("credit"),
                        credit: line.get("debit"),
                        source_type: "lifecycle_reversal".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
            continue;
        }
        if mapped_type == "capitalization" || mapped_type == "cost_adjustment" {
            let fixed: Uuid = row
                .get::<Option<Uuid>, _>("fixed_asset_account_id")
                .ok_or_else(|| {
                    ApiError::Validation(
                        "effective lifecycle mapping is missing fixed-asset account".into(),
                    )
                })?;
            let offset: Uuid =
                row.get::<Option<Uuid>, _>("offset_account_id")
                    .ok_or_else(|| {
                        ApiError::Validation(
                            "effective lifecycle mapping is missing offset account".into(),
                        )
                    })?;
            let (debit_account, credit_account, amount) = if cost_delta > Decimal::ZERO {
                (fixed, offset, cost_delta)
            } else {
                (offset, fixed, -cost_delta)
            };
            if amount > Decimal::ZERO {
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: debit_account,
                        debit: amount,
                        credit: Decimal::ZERO,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: credit_account,
                        debit: Decimal::ZERO,
                        credit: amount,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
        } else if mapped_type == "disposal" || mapped_type == "retirement" {
            let fixed: Uuid = row
                .get::<Option<Uuid>, _>("fixed_asset_account_id")
                .ok_or_else(|| {
                    ApiError::Validation("disposal mapping is missing fixed-asset account".into())
                })?;
            let accumulated: Uuid = row
                .get::<Option<Uuid>, _>("accumulated_depreciation_account_id")
                .ok_or_else(|| {
                    ApiError::Validation(
                        "disposal mapping is missing accumulated-depreciation account".into(),
                    )
                })?;
            if cost_delta > Decimal::ZERO || accum_delta > Decimal::ZERO || proceeds < Decimal::ZERO
            {
                return Err(ApiError::Validation("disposal movement source facts have unsupported signs; review the event before reconciliation".into()));
            }
            if accum_delta < Decimal::ZERO {
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: accumulated,
                        debit: -accum_delta,
                        credit: Decimal::ZERO,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
            if proceeds > Decimal::ZERO {
                let account: Uuid = row
                    .get::<Option<Uuid>, _>("proceeds_account_id")
                    .ok_or_else(|| {
                        ApiError::Validation("disposal mapping is missing proceeds account".into())
                    })?;
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: account,
                        debit: proceeds,
                        credit: Decimal::ZERO,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
            if cost_delta < Decimal::ZERO {
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: fixed,
                        debit: Decimal::ZERO,
                        credit: -cost_delta,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
            if carrying < Decimal::ZERO {
                let account: Uuid =
                    row.get::<Option<Uuid>, _>("loss_account_id")
                        .ok_or_else(|| {
                            ApiError::Validation("disposal mapping is missing loss account".into())
                        })?;
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: account,
                        debit: -carrying,
                        credit: Decimal::ZERO,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            } else if carrying > Decimal::ZERO {
                let account: Uuid =
                    row.get::<Option<Uuid>, _>("gain_account_id")
                        .ok_or_else(|| {
                            ApiError::Validation("disposal mapping is missing gain account".into())
                        })?;
                add_opening_movement(
                    &mut balances,
                    &opening_dates,
                    OpeningMovement {
                        account_id: account,
                        debit: Decimal::ZERO,
                        credit: carrying,
                        source_type: "lifecycle_event".into(),
                        source_id,
                        movement_date: date,
                    },
                    &mut movement_totals,
                )?;
            }
        }
    }

    if movement_totals.0 != movement_totals.1 {
        return Err(ApiError::Validation(format!(
            "derived source movements are not balanced under the approved posting matrix (debit {}, credit {})",
            movement_totals.0, movement_totals.1
        )));
    }

    let gl_rows = sqlx::query(
        "SELECT account_id,debit_balance-credit_balance AS balance FROM gl_balance_import_lines WHERE import_id=$1",
    )
    .bind(input.gl_import_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut gl_balances = std::collections::HashMap::new();
    for row in gl_rows {
        gl_balances.insert(
            row.get::<Uuid, _>("account_id"),
            row.get::<Decimal, _>("balance"),
        );
    }

    let mut lines = Vec::new();
    let mut matched = 0i32;
    let mut unmatched = 0i32;
    let mut total_difference = Decimal::ZERO;
    for account in &mapped_accounts {
        let (subledger, refs) = balances.get(account).ok_or_else(|| {
            ApiError::Validation(format!(
                "mapped account {account} has no opening balance record"
            ))
        })?;
        let gl_balance = gl_balances.get(account).copied().unwrap_or(Decimal::ZERO);
        let difference = gl_balance - *subledger;
        let status = if difference == Decimal::ZERO {
            matched += 1;
            "matched"
        } else {
            unmatched += 1;
            total_difference += difference.abs();
            "unmatched"
        };
        lines.push(json!({
            "account_id": account,
            "currency": currency.trim(),
            "opening_plus_movements_balance": subledger.to_string(),
            "closing_gl_balance": gl_balance.to_string(),
            "difference_gl_minus_subledger": difference.to_string(),
            "status": status,
            "source_references": refs
        }));
    }
    lines.sort_by_key(|line| line["account_id"].as_str().unwrap_or_default().to_string());
    let excluded = gl_balances
        .iter()
        .filter(|(account, _)| !mapped_accounts.contains(*account))
        .map(|(account, balance)| {
            json!({
                "account_id": account,
                "closing_gl_balance": balance.to_string(),
                "status": "excluded_unmapped",
                "reason": "account is not in the effective-dated asset GL mapping scope"
            })
        })
        .collect::<Vec<_>>();
    let run_id = Uuid::new_v4();
    let result = json!({
        "id": run_id,
        "legal_entity_id": entity,
        "accounting_book_id": input.accounting_book_id,
        "accounting_period_id": input.accounting_period_id,
        "gl_import_id": input.gl_import_id,
        "balance_basis": "period_end_closing_trial_balance",
        "closing_date": period_end,
        "baseline_effective_date": cutoff,
        "currency": currency.trim(),
        "matched_count": matched,
        "unmatched_count": unmatched,
        "excluded_unmapped_count": excluded.len(),
        "total_absolute_difference": total_difference.to_string(),
        "lines": lines,
        "excluded_unmapped_accounts": excluded,
        "opening_balance_import_ids": baseline_imports
    });
    sqlx::query(
        "INSERT INTO opening_aware_reconciliation_runs(id,legal_entity_id,accounting_book_id,accounting_period_id,gl_import_id,baseline_effective_date,matched_count,unmatched_count,excluded_count,total_difference,result,created_by)          VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(run_id)
    .bind(entity)
    .bind(input.accounting_book_id)
    .bind(input.accounting_period_id)
    .bind(input.gl_import_id)
    .bind(cutoff)
    .bind(matched)
    .bind(unmatched)
    .bind(excluded.len() as i32)
    .bind(total_difference)
    .bind(&result)
    .bind(actor.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(result))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn debit_positive_net_preserves_credit_normal_contra_balances_as_negative() {
        assert_eq!(
            debit_positive_net(Decimal::from_str("125.50").unwrap(), Decimal::ZERO).unwrap(),
            Decimal::from_str("125.50").unwrap()
        );
        assert_eq!(
            debit_positive_net(Decimal::ZERO, Decimal::from_str("125.50").unwrap()).unwrap(),
            Decimal::from_str("-125.50").unwrap()
        );
    }

    #[test]
    fn debit_positive_net_rejects_negative_source_sides() {
        assert!(debit_positive_net(Decimal::from(-1), Decimal::ZERO).is_err());
        assert!(debit_positive_net(Decimal::ZERO, Decimal::from(-1)).is_err());
    }

    #[test]
    fn closing_date_must_equal_accounting_period_end() {
        let period_end = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
        assert!(validate_closing_date(period_end, period_end).is_ok());
        assert!(
            validate_closing_date(NaiveDate::from_ymd_opt(2025, 12, 30).unwrap(), period_end)
                .is_err()
        );
    }

    #[test]
    fn evidence_tier_order_is_explicit_and_stable() {
        assert!(EvidenceTier::SignedAuditedTrialBalance > EvidenceTier::ApprovedOpeningSchedule);
        assert!(EvidenceTier::ApprovedOpeningSchedule > EvidenceTier::FixedAssetRegister);
        assert!(EvidenceTier::FixedAssetRegister > EvidenceTier::OtherSupportingEvidence);
    }

    #[test]
    fn source_balance_requires_one_side_only() {
        assert!(validate_source_balance(Decimal::from(10), Decimal::ZERO).is_ok());
        assert!(validate_source_balance(Decimal::ZERO, Decimal::from(10)).is_ok());
        assert!(validate_source_balance(Decimal::ZERO, Decimal::ZERO).is_ok());
        assert!(validate_source_balance(Decimal::from(10), Decimal::from(1)).is_err());
        assert!(validate_source_balance(Decimal::from(-1), Decimal::ZERO).is_err());
    }
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use axum::http::header;
    use chrono::Utc;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn approved_opening_evidence_is_immutable_and_idempotent(pool: PgPool) {
        let user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('opening_balance_test','unused') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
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
        sqlx::query(
            "INSERT INTO role_permissions(role_id,permission_id)              SELECT $1,id FROM permissions WHERE name='gl:opening_balance:approve'",
        )
        .bind(role)
        .execute(&pool)
        .await
        .unwrap();
        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name,functional_currency) VALUES('OB1','Opening Entity','YER') RETURNING id",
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
        let book: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_books(legal_entity_id,code,name,book_type,currency) VALUES($1,'FIN','Financial','financial','YER') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let account: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'1500','Fixed assets','asset',$2) RETURNING id",
        )
        .bind(entity)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();

        let token = "opening-balance-session";
        let token_hash = Sha256::digest(token.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(user)
            .bind(token_hash)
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
            pool: pool.clone(),
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let input = OpeningBalanceImportInput {
            legal_entity_id: entity,
            accounting_book_id: book,
            effective_date: NaiveDate::from_ymd_opt(2024, 12, 31).unwrap(),
            currency: "YER".into(),
            evidence_tier: "signed_audited_trial_balance".into(),
            source_reference: "AUDITED-TB-2024".into(),
            evidence_reference: "vault://opening/tb-2024".into(),
            idempotency_key: "OB-2024-BASELINE".into(),
            accounts: vec![OpeningAccountLineInput {
                account_id: account,
                debit_balance: "100.00".into(),
                credit_balance: "0".into(),
            }],
            asset_opening_accumulated_depreciation: vec![],
        };
        let created =
            create_opening_balance_import(State(state.clone()), headers.clone(), Json(input))
                .await
                .unwrap()
                .0;
        assert_eq!(created.status, "pending");
        assert_eq!(created.account_line_count, 1);

        let replay = create_opening_balance_import(
            State(state.clone()),
            headers.clone(),
            Json(OpeningBalanceImportInput {
                legal_entity_id: entity,
                accounting_book_id: book,
                effective_date: NaiveDate::from_ymd_opt(2024, 12, 31).unwrap(),
                currency: "YER".into(),
                evidence_tier: "signed_audited_trial_balance".into(),
                source_reference: "AUDITED-TB-2024".into(),
                evidence_reference: "vault://opening/tb-2024".into(),
                idempotency_key: "OB-2024-BASELINE".into(),
                accounts: vec![OpeningAccountLineInput {
                    account_id: account,
                    debit_balance: "100.00".into(),
                    credit_balance: "0".into(),
                }],
                asset_opening_accumulated_depreciation: vec![],
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replay.id, created.id);

        let conflict = create_opening_balance_evidence_conflict(
            State(state.clone()),
            headers.clone(),
            Path(created.id),
            Json(OpeningEvidenceConflictInput {
                account_id: account,
                candidate_evidence_tier: "signed_audited_trial_balance".into(),
                candidate_source_reference: "AUDITED-TB-2024-REV1".into(),
                candidate_evidence_reference: "vault://opening/tb-2024-revision".into(),
                candidate_debit_balance: "110.00".into(),
                candidate_credit_balance: "0".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(conflict.status, "open");
        let conflict_history = list_opening_balance_evidence_conflicts(
            State(state.clone()),
            headers.clone(),
            Path(created.id),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(conflict_history.len(), 1);
        assert_eq!(
            conflict_history[0].candidate_evidence_reference,
            "vault://opening/tb-2024-revision"
        );
        assert!(approve_opening_balance_import(
            State(state.clone()),
            headers.clone(),
            Path(created.id)
        )
        .await
        .is_err());

        let resolved = resolve_opening_balance_evidence_conflict(
            State(state.clone()),
            headers.clone(),
            Path(conflict.id),
            Json(ResolveOpeningEvidenceConflictInput {
                resolution: "use_candidate_evidence".into(),
                resolution_note: "Controller verified the amended signed trial balance supersedes the initial extract.".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(resolved.status, "resolved");
        let approved =
            approve_opening_balance_import(State(state.clone()), headers.clone(), Path(created.id))
                .await
                .unwrap()
                .0;
        assert_eq!(approved.status, "approved");
        assert_eq!(approved.open_conflict_count, 0);
        assert_eq!(approved.resolved_conflict_count, 1);
        let selected_balance: Decimal = sqlx::query_scalar(
            "SELECT debit_balance FROM opening_balance_accounts WHERE import_id=$1 AND account_id=$2",
        )
        .bind(created.id)
        .bind(account)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(selected_balance, Decimal::from(110));
        assert!(sqlx::query(
            "UPDATE opening_balance_accounts SET debit_balance=101 WHERE import_id=$1",
        )
        .bind(created.id)
        .execute(&pool)
        .await
        .is_err());
        assert!(sqlx::query(
            "UPDATE opening_balance_imports SET source_reference='tampered' WHERE id=$1",
        )
        .bind(created.id)
        .execute(&pool)
        .await
        .is_err());
        let audit_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_events WHERE object_type='opening_balance_imports' AND object_id=$1",
        )
        .bind(created.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(audit_count, 2);
        let approval_actor: Uuid = sqlx::query_scalar(
            "SELECT actor_id FROM audit_events WHERE object_type='opening_balance_imports' AND object_id=$1 AND action='status_changed'",
        )
        .bind(created.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(approval_actor, user);
        let conflict_audit_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_events WHERE object_type='opening_balance_evidence_conflicts' AND object_id=$1",
        )
        .bind(conflict.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(conflict_audit_count, 2);

        // A row belonging to an approved package must not be movable into a
        // pending package, which would otherwise bypass the append-only guard.
        let pending = create_opening_balance_import(
            State(state.clone()),
            headers.clone(),
            Json(OpeningBalanceImportInput {
                legal_entity_id: entity,
                accounting_book_id: book,
                effective_date: NaiveDate::from_ymd_opt(2023, 12, 31).unwrap(),
                currency: "YER".into(),
                evidence_tier: "approved_opening_schedule".into(),
                source_reference: "FINANCE-OPENING-2023".into(),
                evidence_reference: "vault://opening/2023".into(),
                idempotency_key: "OB-2023-BASELINE".into(),
                accounts: vec![OpeningAccountLineInput {
                    account_id: account,
                    debit_balance: "90".into(),
                    credit_balance: "0".into(),
                }],
                asset_opening_accumulated_depreciation: vec![],
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(
            sqlx::query("UPDATE opening_balance_accounts SET import_id=$2 WHERE import_id=$1",)
                .bind(created.id)
                .bind(pending.id)
                .execute(&pool)
                .await
                .is_err()
        );
    }
}

#[cfg(test)]
mod reconciliation_tests {
    use super::*;
    use axum::http::header;
    use chrono::Utc;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn closing_reconciliation_uses_opening_baseline_and_excludes_unmapped_accounts(
        pool: PgPool,
    ) {
        let user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('opening_reconcile_test','unused') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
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
        sqlx::query(
            "INSERT INTO role_permissions(role_id,permission_id)              SELECT $1,id FROM permissions WHERE name='gl:opening_balance:approve'",
        )
        .bind(role).execute(&pool).await.unwrap();

        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name,functional_currency) VALUES('OR1','Opening Reconcile Entity','YER') RETURNING id",
        ).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(user)
            .bind(entity)
            .execute(&pool)
            .await
            .unwrap();
        let period: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'FY25','2025-01-01','2025-12-31') RETURNING id",
        ).bind(entity).fetch_one(&pool).await.unwrap();
        let book: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_books(legal_entity_id,code,name,book_type,currency) VALUES($1,'FIN','Financial','financial','YER') RETURNING id",
        ).bind(entity).fetch_one(&pool).await.unwrap();

        let fixed: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'1500','Fixed assets','asset',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();
        let accum: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'1590','Accumulated depreciation','asset',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();
        let expense: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'6100','Depreciation expense','expense',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();
        let offset: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'2000','Capitalization offset','liability',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();
        let proceeds: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'1100','Disposal proceeds','asset',$2) RETURNING id",
        )
        .bind(entity)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        let gain: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'4200','Disposal gain','revenue',$2) RETURNING id",
        )
        .bind(entity)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        let loss: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'6200','Disposal loss','expense',$2) RETURNING id",
        )
        .bind(entity)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();

        let unmapped_debit: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'9990','Unmapped debit','asset',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();
        let unmapped_credit: Uuid = sqlx::query_scalar(
            "INSERT INTO gl_accounts(legal_entity_id,code,name,account_type,created_by) VALUES($1,'9991','Unmapped credit','liability',$2) RETURNING id",
        ).bind(entity).bind(user).fetch_one(&pool).await.unwrap();

        sqlx::query(
            "INSERT INTO asset_gl_mappings(legal_entity_id,accounting_book_id,event_type,fixed_asset_account_id,offset_account_id,effective_from,created_by)              VALUES($1,$2,'capitalization',$3,$4,'2024-12-31',$5)",
        ).bind(entity).bind(book).bind(fixed).bind(offset).bind(user).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO asset_gl_mappings(legal_entity_id,accounting_book_id,event_type,accumulated_depreciation_account_id,depreciation_expense_account_id,effective_from,created_by)              VALUES($1,$2,'depreciation',$3,$4,'2024-12-31',$5)",
        ).bind(entity).bind(book).bind(accum).bind(expense).bind(user).execute(&pool).await.unwrap();

        sqlx::query(
            "INSERT INTO asset_gl_mappings(legal_entity_id,accounting_book_id,event_type,fixed_asset_account_id,offset_account_id,effective_from,created_by) VALUES($1,$2,'cost_adjustment',$3,$4,'2024-12-31',$5)",
        )
        .bind(entity)
        .bind(book)
        .bind(fixed)
        .bind(offset)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO asset_gl_mappings(legal_entity_id,accounting_book_id,event_type,fixed_asset_account_id,accumulated_depreciation_account_id,proceeds_account_id,gain_account_id,loss_account_id,effective_from,created_by) VALUES($1,$2,'disposal',$3,$4,$5,$6,$7,'2024-12-31',$8)",
        )
        .bind(entity)
        .bind(book)
        .bind(fixed)
        .bind(accum)
        .bind(proceeds)
        .bind(gain)
        .bind(loss)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let branch: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let category: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Equipment',60) RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let asset: Uuid = sqlx::query_scalar(
            "INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'FA-OPEN-001','Migrated server','2020-01-01','2020-01-01',100,0,60,$4) RETURNING id",
        )
        .bind(entity)
        .bind(category)
        .bind(branch)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        let policy: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_policies(accounting_book_id,version,method,convention,rounding_scale,effective_from,created_by) VALUES($1,1,'straight_line','full_month',2,'2020-01-01',$2) RETURNING id",
        )
        .bind(book)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO asset_book_balances(legal_entity_id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date) VALUES($1,$2,$3,$4,100,0,60,'2020-01-01')",
        )
        .bind(entity)
        .bind(asset)
        .bind(book)
        .bind(policy)
        .execute(&pool)
        .await
        .unwrap();
        let depreciation_run: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,status,currency,total_depreciation,asset_count,snapshot,created_by) VALUES($1,$2,$3,'DEPR-2025','previewed','YER',10,1,'{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO depreciation_run_lines(run_id,accounting_book_id,legal_entity_id,asset_id,policy_id,period_start,period_end,opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation,calculation_snapshot) VALUES($1,$2,$3,$4,$5,'2025-01-01','2025-12-31',20,10,30,'{}')",
        )
        .bind(depreciation_run)
        .bind(book)
        .bind(entity)
        .bind(asset)
        .bind(policy)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE depreciation_runs SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1",
        )
        .bind(depreciation_run)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let lifecycle_event: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,source_reference,amount,before_snapshot,after_snapshot,created_by) VALUES($1,$2,'cost_adjustment',$3,'2025-06-30','draft','LIFE-2025-01','Approved capital improvement','CAPEX-2025-01',20,'{}','{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(asset)
        .bind(period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,100,20,120,20,0,20,0,0,'{}')",
        )
        .bind(lifecycle_event)
        .bind(entity)
        .bind(asset)
        .bind(book)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1",
        )
        .bind(lifecycle_event)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let disposal_event: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,source_reference,amount,proceeds,disposal_percent,before_snapshot,after_snapshot,created_by) VALUES($1,$2,'disposal',$3,'2025-09-30','draft','DISP-2025-01','Partial disposal with proceeds and gain','DISPOSAL-2025-01',50,35,50,'{}','{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(asset)
        .bind(period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,proceeds,carrying_value_delta,snapshot) VALUES($1,$2,$3,$4,120,-50,70,30,-20,10,35,5,'{}')",
        )
        .bind(disposal_event)
        .bind(entity)
        .bind(asset)
        .bind(book)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1",
        )
        .bind(disposal_event)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let token = "opening-reconcile-session";
        let token_hash = Sha256::digest(token.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(user)
            .bind(token_hash)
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
            pool: pool.clone(),
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };

        let opening = create_opening_balance_import(
            State(state.clone()),
            headers.clone(),
            Json(OpeningBalanceImportInput {
                legal_entity_id: entity,
                accounting_book_id: book,
                effective_date: NaiveDate::from_ymd_opt(2024, 12, 31).unwrap(),
                currency: "YER".into(),
                evidence_tier: "signed_audited_trial_balance".into(),
                source_reference: "AUDITED-OPENING-2024".into(),
                evidence_reference: "vault://opening/2024".into(),
                idempotency_key: "OPENING-2024".into(),
                accounts: vec![
                    OpeningAccountLineInput {
                        account_id: fixed,
                        debit_balance: "100".into(),
                        credit_balance: "0".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: accum,
                        debit_balance: "0".into(),
                        credit_balance: "20".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: expense,
                        debit_balance: "0".into(),
                        credit_balance: "0".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: offset,
                        debit_balance: "0".into(),
                        credit_balance: "80".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: proceeds,
                        debit_balance: "0".into(),
                        credit_balance: "0".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: gain,
                        debit_balance: "0".into(),
                        credit_balance: "0".into(),
                    },
                    OpeningAccountLineInput {
                        account_id: loss,
                        debit_balance: "0".into(),
                        credit_balance: "0".into(),
                    },
                ],
                asset_opening_accumulated_depreciation: vec![AssetOpeningAccumulatedInput {
                    asset_id: asset,
                    account_id: accum,
                    accumulated_depreciation: "20".into(),
                }],
            }),
        )
        .await
        .unwrap()
        .0;
        let approved =
            approve_opening_balance_import(State(state.clone()), headers.clone(), Path(opening.id))
                .await
                .unwrap()
                .0;
        assert_eq!(approved.status, "approved");

        let closing = import_closing_trial_balance(
            State(state.clone()),
            headers.clone(),
            Json(ClosingTrialBalanceImportInput {
                legal_entity_id: entity,
                accounting_book_id: book,
                accounting_period_id: period,
                closing_date: NaiveDate::from_ymd_opt(2025, 12, 31).unwrap(),
                currency: "YER".into(),
                source_reference: "CLOSING-TB-2025".into(),
                idempotency_key: "CLOSING-2025".into(),
                lines: vec![
                    ClosingBalanceLineInput {
                        account_id: fixed,
                        debit_balance: "70".into(),
                        credit_balance: "0".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: accum,
                        debit_balance: "0".into(),
                        credit_balance: "10".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: expense,
                        debit_balance: "10".into(),
                        credit_balance: "0".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: offset,
                        debit_balance: "0".into(),
                        credit_balance: "100".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: proceeds,
                        debit_balance: "35".into(),
                        credit_balance: "0".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: gain,
                        debit_balance: "0".into(),
                        credit_balance: "5".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: loss,
                        debit_balance: "0".into(),
                        credit_balance: "0".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: unmapped_debit,
                        debit_balance: "50".into(),
                        credit_balance: "0".into(),
                    },
                    ClosingBalanceLineInput {
                        account_id: unmapped_credit,
                        debit_balance: "0".into(),
                        credit_balance: "50".into(),
                    },
                ],
            }),
        )
        .await
        .unwrap()
        .0;

        // Exported journal batches mirror the posted source events. Reconciliation
        // must use the depreciation/lifecycle subledger sources exactly once.
        let depreciation_batch: Uuid = sqlx::query_scalar(
            "INSERT INTO journal_batches(legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,idempotency_key,currency,status,total_debit,total_credit,line_count,snapshot,created_by) VALUES($1,$2,$3,'depreciation_run',$4,'JRN-DEPR-2025','YER','previewed',10,10,2,'{}',$5) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(depreciation_run)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO journal_lines(journal_batch_id,legal_entity_id,line_number,account_id,asset_id,debit,credit,currency,description) VALUES($1,$2,1,$3,$4,10,0,'YER','Depreciation expense'),($1,$2,2,$5,$4,0,10,'YER','Accumulated depreciation')",
        )
        .bind(depreciation_batch)
        .bind(entity)
        .bind(expense)
        .bind(asset)
        .bind(accum)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE journal_batches SET status='exported',exported_by=$2,exported_at=NOW() WHERE id=$1",
        )
        .bind(depreciation_batch)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let lifecycle_batch: Uuid = sqlx::query_scalar(
            "INSERT INTO journal_batches(legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,idempotency_key,currency,status,total_debit,total_credit,line_count,snapshot,created_by) VALUES($1,$2,$3,'lifecycle_event',$4,'JRN-LIFE-2025','YER','previewed',20,20,2,'{}',$5) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(lifecycle_event)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO journal_lines(journal_batch_id,legal_entity_id,line_number,account_id,asset_id,debit,credit,currency,description) VALUES($1,$2,1,$3,$4,20,0,'YER','Capital improvement'),($1,$2,2,$5,$4,0,20,'YER','Capitalization offset')",
        )
        .bind(lifecycle_batch)
        .bind(entity)
        .bind(fixed)
        .bind(asset)
        .bind(offset)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE journal_batches SET status='exported',exported_by=$2,exported_at=NOW() WHERE id=$1",
        )
        .bind(lifecycle_batch)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let disposal_batch: Uuid = sqlx::query_scalar(
            "INSERT INTO journal_batches(legal_entity_id,accounting_book_id,accounting_period_id,source_type,source_id,idempotency_key,currency,status,total_debit,total_credit,line_count,snapshot,created_by) VALUES($1,$2,$3,'lifecycle_event',$4,'JRN-DISP-2025','YER','previewed',55,55,4,'{}',$5) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(disposal_event)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO journal_lines(journal_batch_id,legal_entity_id,line_number,account_id,asset_id,debit,credit,currency,description) VALUES($1,$2,1,$3,$4,20,0,'YER','Accumulated depreciation removed'),($1,$2,2,$5,$4,35,0,'YER','Disposal proceeds'),($1,$2,3,$6,$4,0,50,'YER','Gross cost removed'),($1,$2,4,$7,$4,0,5,'YER','Disposal gain')",
        )
        .bind(disposal_batch)
        .bind(entity)
        .bind(accum)
        .bind(asset)
        .bind(proceeds)
        .bind(fixed)
        .bind(gain)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE journal_batches SET status='exported',exported_by=$2,exported_at=NOW() WHERE id=$1",
        )
        .bind(disposal_batch)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let request = OpeningAwareReconciliationInput {
            accounting_book_id: book,
            accounting_period_id: period,
            gl_import_id: closing.id,
        };
        let first = reconcile_opening_aware(State(state.clone()), headers.clone(), Json(request))
            .await
            .unwrap()
            .0;
        assert_eq!(first["matched_count"], 7);
        assert_eq!(first["unmatched_count"], 0);
        assert_eq!(first["excluded_unmapped_count"], 2);

        let asset_report = crate::gl::run_report(
            State(state.clone()),
            headers.clone(),
            Path("accumulated_depreciation".into()),
            axum::extract::Query(crate::gl::ReportQuery {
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
        assert_eq!(asset_report.len(), 1);
        assert_eq!(
            asset_report[0]["accumulated_depreciation"]
                .as_str()
                .unwrap()
                .parse::<Decimal>()
                .unwrap(),
            Decimal::from(10)
        );
        assert_eq!(
            asset_report[0]["cost"]
                .as_str()
                .unwrap()
                .parse::<Decimal>()
                .unwrap(),
            Decimal::from(70)
        );
        assert_eq!(
            asset_report[0]["opening_source_reference"],
            "AUDITED-OPENING-2024"
        );

        let second = reconcile_opening_aware(
            State(state.clone()),
            headers,
            Json(OpeningAwareReconciliationInput {
                accounting_book_id: book,
                accounting_period_id: period,
                gl_import_id: closing.id,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(first, second);
        let runs: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM opening_aware_reconciliation_runs WHERE gl_import_id=$1",
        )
        .bind(closing.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(runs, 1);

        let reconciliation_run_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM opening_aware_reconciliation_runs WHERE gl_import_id=$1",
        )
        .bind(closing.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let audit: (Uuid, String) = sqlx::query_as(
            "SELECT actor_id,action FROM audit_events WHERE object_type='opening_aware_reconciliation_runs' AND object_id=$1",
        )
        .bind(reconciliation_run_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(audit.0, user);
        assert_eq!(audit.1, "created");
    }
}
