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
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::FromRow;
use std::str::FromStr;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct BookInput {
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub book_type: Option<String>,
    pub currency: Option<String>,
}
#[derive(Serialize, FromRow)]
pub struct Book {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub book_type: String,
    pub currency: String,
    pub is_active: bool,
}
pub async fn list_books(
    State(s): State<AppState>,
    h: HeaderMap,
) -> Result<Json<Vec<Book>>, ApiError> {
    let u = require_permission(&s, &h, Some("accounting:read")).await?;
    let rows=sqlx::query_as::<_,Book>("SELECT b.id,b.legal_entity_id,b.code,b.name,b.book_type,b.currency,b.is_active FROM accounting_books b JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id WHERE ue.user_id=$1 ORDER BY b.code").bind(u.id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}
pub async fn create_book(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<BookInput>,
) -> Result<Json<Book>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("accounting:write")).await?;
    let code = i.code.trim().to_uppercase();
    let name = i.name.trim();
    let kind = i.book_type.as_deref().unwrap_or("financial");
    let currency = i.currency.as_deref().unwrap_or("YER").trim().to_uppercase();
    if code.is_empty()
        || code.len() > 30
        || name.is_empty()
        || name.len() > 160
        || !["financial", "management", "tax"].contains(&kind)
        || currency.len() != 3
    {
        return Err(ApiError::Validation(
            "invalid book code, name, type or currency".into(),
        ));
    }
    let row=sqlx::query_as::<_,Book>("INSERT INTO accounting_books(legal_entity_id,code,name,book_type,currency) SELECT $1,$2,$3,$4,$5 WHERE EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$6 AND legal_entity_id=$1) RETURNING id,legal_entity_id,code,name,book_type,currency,is_active").bind(i.legal_entity_id).bind(code).bind(name).bind(kind).bind(currency).bind(u.id).fetch_optional(&s.pool).await?.ok_or(ApiError::Forbidden)?;
    Ok(Json(row))
}
#[derive(Deserialize)]
pub struct PolicyInput {
    pub version: i32,
    pub convention: Option<String>,
    pub rounding_scale: Option<i16>,
    pub effective_from: NaiveDate,
}
#[derive(Serialize, FromRow)]
pub struct Policy {
    pub id: Uuid,
    pub accounting_book_id: Uuid,
    pub version: i32,
    pub method: String,
    pub convention: String,
    pub rounding_scale: i16,
    pub effective_from: NaiveDate,
}
pub async fn list_policies(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(book_id): Path<Uuid>,
) -> Result<Json<Vec<Policy>>, ApiError> {
    let actor = require_permission(&s, &h, Some("accounting:read")).await?;
    let rows = sqlx::query_as::<_, Policy>(
        "SELECT p.id,p.accounting_book_id,p.version,p.method,p.convention,p.rounding_scale,p.effective_from FROM depreciation_policies p JOIN accounting_books b ON b.id=p.accounting_book_id JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id WHERE b.id=$1 AND ue.user_id=$2 ORDER BY p.version DESC",
    )
    .bind(book_id)
    .bind(actor.id)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(rows))
}
pub async fn create_policy(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(book_id): Path<Uuid>,
    Json(i): Json<PolicyInput>,
) -> Result<Json<Policy>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("accounting:write")).await?;
    let convention = i.convention.as_deref().unwrap_or("full_month");
    let scale = i.rounding_scale.unwrap_or(2);
    if i.version <= 0
        || !["full_month", "next_month", "daily_prorata"].contains(&convention)
        || !(0..=4).contains(&scale)
    {
        return Err(ApiError::Validation(
            "invalid policy version, convention or rounding scale".into(),
        ));
    }
    let row=sqlx::query_as::<_,Policy>("INSERT INTO depreciation_policies(accounting_book_id,version,convention,rounding_scale,effective_from,created_by) SELECT b.id,$2,$3,$4,$5,$6 FROM accounting_books b JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id WHERE b.id=$1 AND ue.user_id=$6 RETURNING id,accounting_book_id,version,method,convention,rounding_scale,effective_from").bind(book_id).bind(i.version).bind(convention).bind(scale).bind(i.effective_from).bind(u.id).fetch_optional(&s.pool).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(row))
}
#[derive(Deserialize)]
pub struct BalanceInput {
    pub asset_id: Uuid,
    pub policy_id: Uuid,
    pub acquisition_cost: String,
    pub residual_value: String,
    pub useful_life_months: i32,
    pub in_service_date: NaiveDate,
}
#[derive(Serialize, FromRow)]
pub struct Balance {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub accounting_book_id: Uuid,
    pub policy_id: Uuid,
    pub acquisition_cost: Decimal,
    pub residual_value: Decimal,
    pub useful_life_months: i32,
    pub in_service_date: NaiveDate,
}
pub async fn assign_asset(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(book_id): Path<Uuid>,
    Json(i): Json<BalanceInput>,
) -> Result<Json<Balance>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("accounting:write")).await?;
    let cost = Decimal::from_str(i.acquisition_cost.trim())
        .map_err(|_| ApiError::Validation("acquisition_cost must be decimal".into()))?;
    let residual = Decimal::from_str(i.residual_value.trim())
        .map_err(|_| ApiError::Validation("residual_value must be decimal".into()))?;
    if cost <= Decimal::ZERO
        || residual < Decimal::ZERO
        || residual > cost
        || i.useful_life_months <= 0
    {
        return Err(ApiError::Validation(
            "invalid book cost, residual value or useful life".into(),
        ));
    }
    let row=sqlx::query_as::<_,Balance>("INSERT INTO asset_book_balances(legal_entity_id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date) SELECT a.legal_entity_id,a.id,b.id,p.id,$4,$5,$6,$7 FROM assets a JOIN accounting_books b ON b.id=$2 AND b.legal_entity_id=a.legal_entity_id JOIN depreciation_policies p ON p.id=$3 AND p.accounting_book_id=b.id JOIN user_legal_entities ue ON ue.legal_entity_id=a.legal_entity_id AND ue.user_id=$8 WHERE a.id=$1 AND a.status<>'retired' RETURNING id,asset_id,accounting_book_id,policy_id,acquisition_cost,residual_value,useful_life_months,in_service_date").bind(i.asset_id).bind(book_id).bind(i.policy_id).bind(cost).bind(residual).bind(i.useful_life_months).bind(i.in_service_date).bind(u.id).fetch_optional(&s.pool).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(row))
}

#[derive(Clone, Debug, Serialize)]
pub struct ScheduleLine {
    pub period_start: NaiveDate,
    pub depreciation: Decimal,
    pub accumulated: Decimal,
    pub net_book_value: Decimal,
}
#[derive(FromRow)]
struct CalcInput {
    pub asset_id: Uuid,
    pub policy_id: Uuid,
    pub acquisition_cost: Decimal,
    pub residual_value: Decimal,
    pub useful_life_months: i32,
    pub in_service_date: NaiveDate,
    pub retirement_date: Option<NaiveDate>,
    pub convention: String,
    pub rounding_scale: i16,
    pub posted_accumulated: Decimal,
    pub last_posted_end: Option<NaiveDate>,
}
#[derive(Clone, Debug, FromRow)]
struct LifecycleAdjustment {
    id: Uuid,
    effective_date: NaiveDate,
    event_type: String,
    disposal_percent: Option<Decimal>,
    reversal_of: Option<Uuid>,
    cost_delta: Decimal,
    accumulated_depreciation_delta: Decimal,
}
fn month_start(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap()
}
fn add_month(d: NaiveDate, n: u32) -> NaiveDate {
    d.checked_add_months(chrono::Months::new(n)).unwrap()
}
#[cfg(test)]
fn schedule(c: &CalcInput) -> Vec<ScheduleLine> {
    let basis = c.acquisition_cost - c.residual_value;
    if basis <= Decimal::ZERO {
        return Vec::new();
    }
    let monthly = (basis / Decimal::from(c.useful_life_months)).round_dp(c.rounding_scale as u32);
    let mut accumulated = Decimal::ZERO;
    let mut out = Vec::new();
    if c.convention == "daily_prorata" {
        let useful_life_end = c
            .in_service_date
            .checked_add_months(chrono::Months::new(c.useful_life_months as u32))
            .unwrap();
        let retirement_end = c.retirement_date.and_then(|date| date.succ_opt());
        let end = retirement_end.map_or(useful_life_end, |d| d.min(useful_life_end));
        let retired_before_end_of_life = retirement_end.is_some_and(|d| d < useful_life_end);
        let mut period = month_start(c.in_service_date);
        while period < end {
            let next = add_month(period, 1);
            let active_start = if period < c.in_service_date {
                c.in_service_date
            } else {
                period
            };
            let active_end = if next < end { next } else { end };
            let active_days = (active_end - active_start).num_days().max(0);
            let days = (next - period).num_days();
            let mut amount = (monthly * Decimal::from(active_days) / Decimal::from(days))
                .round_dp(c.rounding_scale as u32);
            if next >= end && !retired_before_end_of_life {
                amount = (basis - accumulated).max(Decimal::ZERO);
            }
            accumulated += amount;
            out.push(ScheduleLine {
                period_start: period,
                depreciation: amount,
                accumulated,
                net_book_value: c.acquisition_cost - accumulated,
            });
            period = next;
        }
        return out;
    }
    let first = month_start(c.in_service_date);
    let start = if c.convention == "next_month" {
        add_month(first, 1)
    } else {
        first
    };
    for idx in 0..c.useful_life_months {
        let period = add_month(start, idx as u32);
        let mut amount = monthly;
        if idx == c.useful_life_months - 1 || accumulated + amount > basis {
            amount = (basis - accumulated).max(Decimal::ZERO);
        }
        accumulated += amount;
        out.push(ScheduleLine {
            period_start: period,
            depreciation: amount,
            accumulated,
            net_book_value: c.acquisition_cost - accumulated,
        });
    }
    if let Some(retirement_date) = c.retirement_date {
        let retirement_month = month_start(retirement_date);
        if c.convention == "next_month" {
            out.retain(|line| line.period_start < retirement_month);
        } else {
            out.retain(|line| line.period_start <= retirement_month);
        }
    }
    out
}
fn prospective_schedule(
    c: &CalcInput,
    period_start: NaiveDate,
    period_end: NaiveDate,
    mut cost: Decimal,
    mut accumulated: Decimal,
    adjustments: &[LifecycleAdjustment],
) -> Vec<ScheduleLine> {
    let useful_life_end = c
        .in_service_date
        .checked_add_months(chrono::Months::new(c.useful_life_months as u32))
        .unwrap();
    let period_end_exclusive = period_end.succ_opt().unwrap_or(period_end);
    let mut cursor = if c.convention == "next_month" {
        add_month(month_start(c.in_service_date), 1).max(period_start)
    } else if c.convention == "daily_prorata" {
        c.in_service_date.max(period_start)
    } else {
        month_start(c.in_service_date).max(period_start)
    };
    let mut adjustment_index = 0usize;
    let mut removed_period_depreciation: Vec<(Uuid, Decimal)> = Vec::new();
    let mut period_depreciation_balance = Decimal::ZERO;
    while adjustment_index < adjustments.len()
        && adjustments[adjustment_index].effective_date < cursor
    {
        cost += adjustments[adjustment_index].cost_delta;
        accumulated = (accumulated + adjustments[adjustment_index].accumulated_depreciation_delta)
            .max(Decimal::ZERO);
        adjustment_index += 1;
    }
    let mut output = Vec::new();
    let mut month = month_start(period_start);
    while month < period_end_exclusive && month < useful_life_end {
        let next_month = add_month(month, 1);
        let month_start_date = month.max(period_start).max(cursor);
        let month_end_date = next_month.min(period_end_exclusive).min(useful_life_end);
        if month_start_date >= month_end_date {
            month = next_month;
            continue;
        }
        let days_in_month = Decimal::from((next_month - month).num_days());
        let mut day_cursor = month_start_date;
        let mut month_depreciation = Decimal::ZERO;
        while adjustment_index < adjustments.len()
            && adjustments[adjustment_index].effective_date < month_end_date
        {
            let adjustment = &adjustments[adjustment_index];
            let event_date = adjustment.effective_date.max(day_cursor);
            if event_date > day_cursor {
                let remaining_months = ((useful_life_end.year() - month.year()) * 12
                    + useful_life_end.month() as i32
                    - month.month() as i32)
                    .max(1);
                let remaining_basis = (cost - c.residual_value - accumulated).max(Decimal::ZERO);
                let monthly = (remaining_basis / Decimal::from(remaining_months))
                    .round_dp(c.rounding_scale as u32);
                let days = Decimal::from((event_date - day_cursor).num_days());
                let amount = (monthly * days / days_in_month)
                    .round_dp(c.rounding_scale as u32)
                    .min(remaining_basis);
                accumulated += amount;
                month_depreciation += amount;
                period_depreciation_balance += amount;
            }
            if adjustment.event_type == "disposal" || adjustment.event_type == "retirement" {
                let ratio =
                    adjustment.disposal_percent.unwrap_or(Decimal::from(100)) / Decimal::from(100);
                let removed =
                    (period_depreciation_balance * ratio).round_dp(c.rounding_scale as u32);
                accumulated = (accumulated - removed).max(Decimal::ZERO);
                period_depreciation_balance =
                    (period_depreciation_balance - removed).max(Decimal::ZERO);
                removed_period_depreciation.push((adjustment.id, removed));
            } else if adjustment.event_type == "reversal" {
                if let Some(original_id) = adjustment.reversal_of {
                    if let Some((_, removed)) = removed_period_depreciation
                        .iter()
                        .find(|(event_id, _)| *event_id == original_id)
                    {
                        accumulated += *removed;
                        period_depreciation_balance += *removed;
                    }
                }
            }
            cost += adjustment.cost_delta;
            accumulated =
                (accumulated + adjustment.accumulated_depreciation_delta).max(Decimal::ZERO);
            day_cursor = event_date;
            adjustment_index += 1;
        }
        if day_cursor < month_end_date {
            let remaining_months = ((useful_life_end.year() - month.year()) * 12
                + useful_life_end.month() as i32
                - month.month() as i32)
                .max(1);
            let remaining_basis = (cost - c.residual_value - accumulated).max(Decimal::ZERO);
            let monthly = (remaining_basis / Decimal::from(remaining_months))
                .round_dp(c.rounding_scale as u32);
            let days = Decimal::from((month_end_date - day_cursor).num_days());
            let amount = (monthly * days / days_in_month)
                .round_dp(c.rounding_scale as u32)
                .min(remaining_basis);
            accumulated += amount;
            month_depreciation += amount;
            period_depreciation_balance += amount;
        }
        output.push(ScheduleLine {
            period_start: month,
            depreciation: month_depreciation,
            accumulated,
            net_book_value: cost - accumulated,
        });
        cursor = month_end_date;
        month = next_month;
    }
    output
}

#[derive(Deserialize)]
pub struct PreviewInput {
    pub accounting_book_id: Uuid,
    pub accounting_period_id: Uuid,
    pub idempotency_key: String,
}
#[derive(Serialize)]
pub struct PreviewOutput {
    pub run_id: Uuid,
    pub status: String,
    pub asset_count: i32,
    pub total_depreciation: Decimal,
    pub currency: String,
    pub lines: Vec<Value>,
}
pub async fn preview_run(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<PreviewInput>,
) -> Result<Json<PreviewOutput>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("accounting:write")).await?;
    if i.idempotency_key.trim().is_empty() || i.idempotency_key.len() > 120 {
        return Err(ApiError::Validation(
            "idempotency_key is required (max 120)".into(),
        ));
    }
    let mut tx = s.pool.begin().await?;
    let lock_key = format!(
        "{}:{}:{}",
        i.accounting_book_id,
        i.accounting_period_id,
        i.idempotency_key.trim()
    );
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_key)
        .execute(&mut *tx)
        .await?;
    let scope=sqlx::query_as::<_,(Uuid,String,NaiveDate,NaiveDate)>("SELECT b.legal_entity_id,b.currency,p.starts_on,p.ends_on FROM accounting_books b JOIN accounting_periods p ON p.id=$2 AND p.legal_entity_id=b.legal_entity_id JOIN user_legal_entities ue ON ue.legal_entity_id=b.legal_entity_id WHERE b.id=$1 AND ue.user_id=$3 AND b.is_active AND p.status='open'").bind(i.accounting_book_id).bind(i.accounting_period_id).bind(u.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    if let Some((id,status))=sqlx::query_as::<_,(Uuid,String)>("SELECT id,status FROM depreciation_runs WHERE legal_entity_id=$1 AND accounting_book_id=$2 AND accounting_period_id=$3 AND idempotency_key=$4").bind(scope.0).bind(i.accounting_book_id).bind(i.accounting_period_id).bind(i.idempotency_key.trim()).fetch_optional(&mut *tx).await? {let out=load_preview(&mut tx,id,status,scope.1).await?;tx.commit().await?;return Ok(Json(out));}
    let inputs=sqlx::query_as::<_,CalcInput>("SELECT ab.asset_id,ab.policy_id,ab.acquisition_cost,ab.residual_value,ab.useful_life_months,ab.in_service_date,(SELECT MIN(e.effective_date) FROM asset_lifecycle_events e WHERE e.asset_id=ab.asset_id AND e.status='posted' AND (e.event_type='retirement' OR (e.event_type='disposal' AND e.disposal_percent=100)) AND NOT EXISTS(SELECT 1 FROM asset_lifecycle_events reversal WHERE reversal.reversal_of=e.id AND reversal.status='posted')) AS retirement_date,dp.convention,dp.rounding_scale,COALESCE((SELECT l.closing_accumulated_depreciation FROM depreciation_run_lines l JOIN depreciation_runs r ON r.id=l.run_id JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE l.asset_id=ab.asset_id AND l.accounting_book_id=ab.accounting_book_id AND r.status='posted' AND p.ends_on < $2 ORDER BY p.ends_on DESC LIMIT 1),0) AS posted_accumulated,(SELECT MAX(p.ends_on) FROM depreciation_runs r JOIN accounting_periods p ON p.id=r.accounting_period_id JOIN depreciation_run_lines l ON l.run_id=r.id WHERE l.asset_id=ab.asset_id AND l.accounting_book_id=ab.accounting_book_id AND r.status='posted' AND p.ends_on < $2) AS last_posted_end FROM asset_book_balances ab JOIN depreciation_policies dp ON dp.id=ab.policy_id JOIN assets a ON a.id=ab.asset_id WHERE ab.accounting_book_id=$1 AND dp.effective_from<=$2 ORDER BY ab.asset_id").bind(i.accounting_book_id).bind(scope.2).fetch_all(&mut *tx).await?;
    let mut lines = Vec::new();
    let mut total = Decimal::ZERO;
    for c in inputs {
        let prior_entries = sqlx::query_as::<_, (Decimal, Decimal)>(
            "SELECT COALESCE(SUM(le.cost_delta),0),COALESCE(SUM(le.accumulated_depreciation_delta),0) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=$1 AND le.accounting_book_id=$2 AND e.status='posted' AND e.effective_date < $3 AND ($4::date IS NULL OR e.effective_date > $4)",
        )
        .bind(c.asset_id)
        .bind(i.accounting_book_id)
        .bind(scope.2)
        .bind(c.last_posted_end)
        .fetch_one(&mut *tx)
        .await?;
        let cost_before_last_posted_end = sqlx::query_scalar::<_, Decimal>(
            "SELECT COALESCE(SUM(le.cost_delta),0) FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=$1 AND le.accounting_book_id=$2 AND e.status='posted' AND $3::date IS NOT NULL AND e.effective_date <= $3",
        )
        .bind(c.asset_id)
        .bind(i.accounting_book_id)
        .bind(c.last_posted_end)
        .fetch_one(&mut *tx)
        .await?;
        let cost_at_start = c.acquisition_cost + prior_entries.0 + cost_before_last_posted_end;
        let opening = c.posted_accumulated + prior_entries.1;
        let adjustments = sqlx::query_as::<_,LifecycleAdjustment>("SELECT e.id,e.effective_date,e.event_type,e.disposal_percent,e.reversal_of,le.cost_delta,le.accumulated_depreciation_delta FROM asset_lifecycle_book_entries le JOIN asset_lifecycle_events e ON e.id=le.event_id WHERE le.asset_id=$1 AND le.accounting_book_id=$2 AND e.status='posted' AND e.effective_date >= $3 AND e.effective_date <= $4 ORDER BY e.effective_date,e.created_at")
            .bind(c.asset_id).bind(i.accounting_book_id).bind(scope.2).bind(scope.3)
            .fetch_all(&mut *tx).await?;
        let rows = prospective_schedule(&c, scope.2, scope.3, cost_at_start, opening, &adjustments);
        let amount: Decimal = rows.iter().map(|x| x.depreciation).sum();
        if amount > Decimal::ZERO {
            let closing = rows.last().map(|x| x.accumulated).unwrap_or(opening);
            total += amount;
            let snapshot = json!({"asset_id":c.asset_id,"policy_id":c.policy_id,"basis":(cost_at_start-c.residual_value-opening).to_string(),"convention":c.convention,"rounding_scale":c.rounding_scale,"retirement_date":c.retirement_date,"opening_accumulated":opening.to_string(),"closing_accumulated":closing.to_string(),"lifecycle_adjustments":adjustments.iter().map(|event|json!({"event_id":event.id,"effective_date":event.effective_date,"event_type":event.event_type,"disposal_percent":event.disposal_percent.map(|v|v.to_string()),"reversal_of":event.reversal_of,"cost_delta":event.cost_delta.to_string(),"accumulated_depreciation_delta":event.accumulated_depreciation_delta.to_string()})).collect::<Vec<_>>(),"schedule":rows.iter().map(|x|json!({"period_start":x.period_start,"depreciation":x.depreciation.to_string(),"accumulated":x.accumulated.to_string(),"net_book_value":x.net_book_value.to_string()})).collect::<Vec<_>>()});
            lines.push((c.asset_id, c.policy_id, amount, opening, closing, snapshot));
        }
    }
    let snapshot = json!({"period_start":scope.2,"period_end":scope.3,"book_id":i.accounting_book_id,"lines":lines.iter().map(|x|json!({"asset_id":x.0,"policy_id":x.1,"amount":x.2.to_string(),"opening_accumulated":x.3.to_string(),"closing_accumulated":x.4.to_string(),"calculation":x.5})).collect::<Vec<_>>()});
    let run_id:Uuid=sqlx::query_scalar("INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,currency,total_depreciation,asset_count,snapshot,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id").bind(scope.0).bind(i.accounting_book_id).bind(i.accounting_period_id).bind(i.idempotency_key.trim()).bind(&scope.1).bind(total).bind(lines.len() as i32).bind(snapshot).bind(u.id).fetch_one(&mut *tx).await?;
    for (asset_id, policy_id, amount, opening, closing, calc) in lines {
        sqlx::query("INSERT INTO depreciation_run_lines(run_id,accounting_book_id,legal_entity_id,asset_id,policy_id,period_start,period_end,opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation,calculation_snapshot) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)").bind(run_id).bind(i.accounting_book_id).bind(scope.0).bind(asset_id).bind(policy_id).bind(scope.2).bind(scope.3).bind(opening).bind(amount).bind(closing).bind(calc).execute(&mut *tx).await?;
    }
    let out = load_preview(&mut tx, run_id, "previewed".into(), scope.1).await?;
    tx.commit().await?;
    Ok(Json(out))
}
async fn load_preview(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
    status: String,
    currency: String,
) -> Result<PreviewOutput, ApiError> {
    let (count, total): (i32, Decimal) =
        sqlx::query_as("SELECT asset_count,total_depreciation FROM depreciation_runs WHERE id=$1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    let rows=sqlx::query("SELECT asset_id,policy_id,depreciation_amount,calculation_snapshot FROM depreciation_run_lines WHERE run_id=$1 ORDER BY asset_id").bind(id).fetch_all(&mut **tx).await?;
    let lines=rows.into_iter().map(|r|json!({"asset_id":r.get::<Uuid,_>("asset_id"),"policy_id":r.get::<Uuid,_>("policy_id"),"depreciation":r.get::<Decimal,_>("depreciation_amount").to_string(),"calculation":r.get::<Value,_>("calculation_snapshot")})).collect();
    Ok(PreviewOutput {
        run_id: id,
        status,
        asset_count: count,
        total_depreciation: total,
        currency,
        lines,
    })
}
use sqlx::Row;
#[derive(Deserialize)]
pub struct PostInput {
    pub idempotency_key: String,
}
pub async fn post_run(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(run_id): Path<Uuid>,
    Json(i): Json<PostInput>,
) -> Result<Json<Value>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("accounting:write")).await?;
    let mut tx = s.pool.begin().await?;
    let run=sqlx::query_as::<_,(Uuid,Uuid,String,String)>("SELECT r.legal_entity_id,r.accounting_period_id,r.status,r.idempotency_key FROM depreciation_runs r JOIN user_legal_entities ue ON ue.legal_entity_id=r.legal_entity_id WHERE r.id=$1 AND ue.user_id=$2 FOR UPDATE").bind(run_id).bind(u.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    if run.3 != i.idempotency_key {
        return Err(ApiError::Validation(
            "idempotency key does not match preview".into(),
        ));
    }
    if run.2 == "posted" {
        tx.commit().await?;
        return Ok(Json(
            json!({"run_id":run_id,"status":"posted","idempotent":true}),
        ));
    }
    let period_status: String =
        sqlx::query_scalar("SELECT status FROM accounting_periods WHERE id=$1 FOR UPDATE")
            .bind(run.1)
            .fetch_one(&mut *tx)
            .await?;
    if period_status != "open" {
        return Err(ApiError::Validation("accounting period is closed".into()));
    }

    let another_run_posted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM depreciation_runs WHERE accounting_book_id=(SELECT accounting_book_id FROM depreciation_runs WHERE id=$1) AND accounting_period_id=$2 AND status='posted' AND id<>$1)",
    )
    .bind(run_id)
    .bind(run.1)
    .fetch_one(&mut *tx)
    .await?;
    if another_run_posted {
        return Err(ApiError::Validation(
            "depreciation has already been posted for this book and period".into(),
        ));
    }

    let _locked_assets = sqlx::query(
        "SELECT a.id FROM assets a JOIN depreciation_run_lines l ON l.asset_id=a.id WHERE l.run_id=$1 ORDER BY a.id FOR UPDATE OF a",
    )
    .bind(run_id)
    .fetch_all(&mut *tx)
    .await?;

    let stale_lifecycle_evidence: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM depreciation_run_lines l JOIN asset_lifecycle_book_entries le ON le.asset_id=l.asset_id AND le.accounting_book_id=l.accounting_book_id JOIN asset_lifecycle_events e ON e.id=le.event_id AND e.status='posted' JOIN depreciation_runs r ON r.id=l.run_id JOIN accounting_periods p ON p.id=r.accounting_period_id WHERE l.run_id=$1 AND e.posted_at > r.created_at AND e.effective_date <= p.ends_on)",
    )
    .bind(run_id)
    .fetch_one(&mut *tx)
    .await?;
    if stale_lifecycle_evidence {
        return Err(ApiError::Validation(
            "depreciation preview is stale because a cost-affecting lifecycle event was posted after preview creation; create a new preview".into(),
        ));
    }

    sqlx::query("UPDATE depreciation_runs SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1 AND status='previewed'").bind(run_id).bind(u.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"run_id":run_id,"status":"posted","idempotent":false}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(convention: &str) -> CalcInput {
        CalcInput {
            asset_id: Uuid::nil(),
            policy_id: Uuid::nil(),
            acquisition_cost: Decimal::from_str("1200").unwrap(),
            residual_value: Decimal::ZERO,
            useful_life_months: 12,
            in_service_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            retirement_date: None,
            convention: convention.into(),
            rounding_scale: 2,
            posted_accumulated: Decimal::ZERO,
            last_posted_end: None,
        }
    }
    #[test]
    fn straight_line_schedule_is_deterministic_and_fully_depreciates() {
        let s = schedule(&sample("full_month"));
        assert_eq!(s.len(), 12);
        assert_eq!(s[0].depreciation, Decimal::from(100));
        assert_eq!(s.last().unwrap().accumulated, Decimal::from(1200));
    }
    #[test]
    fn next_month_convention_starts_after_in_service_month() {
        let mut c = sample("next_month");
        c.in_service_date = NaiveDate::from_ymd_opt(2025, 1, 18).unwrap();
        assert_eq!(
            schedule(&c)[0].period_start,
            NaiveDate::from_ymd_opt(2025, 2, 1).unwrap()
        );
    }
    #[test]
    fn zero_depreciable_basis_produces_zero_schedule() {
        let mut c = sample("full_month");
        c.residual_value = c.acquisition_cost;
        let s = schedule(&c);
        assert!(s.iter().all(|x| x.depreciation == Decimal::ZERO));
    }
    #[test]
    fn daily_prorata_handles_leap_year_february_without_exceeding_basis() {
        let mut c = sample("daily_prorata");
        c.in_service_date = NaiveDate::from_ymd_opt(2024, 2, 1).unwrap();
        c.useful_life_months = 12;
        let rows = schedule(&c);
        let total: Decimal = rows.iter().map(|x| x.depreciation).sum();
        assert_eq!(
            rows.len(),
            12,
            "an exact 12-month term must not create a zero-value 13th period"
        );
        assert_eq!(total, Decimal::from(1200));
        assert!(rows.iter().all(|x| x.depreciation >= Decimal::ZERO));
        assert!(rows.last().unwrap().net_book_value >= c.residual_value);
    }

    #[test]
    fn final_period_adjustment_absorbs_rounding_residue() {
        let mut c = sample("full_month");
        c.acquisition_cost = Decimal::from_str("1000").unwrap();
        c.residual_value = Decimal::from_str("100").unwrap();
        c.useful_life_months = 7;
        let s = schedule(&c);
        let total: Decimal = s.iter().map(|x| x.depreciation).sum();
        assert_eq!(total, Decimal::from(900));
    }
}

#[cfg(test)]
mod prospective_lifecycle_tests {
    use super::*;

    fn sample() -> CalcInput {
        CalcInput {
            asset_id: Uuid::nil(),
            policy_id: Uuid::nil(),
            acquisition_cost: Decimal::from(1200),
            residual_value: Decimal::ZERO,
            useful_life_months: 12,
            in_service_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            retirement_date: None,
            convention: "full_month".into(),
            rounding_scale: 2,
            posted_accumulated: Decimal::ZERO,
            last_posted_end: None,
        }
    }

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
    }

    fn adjustment_on(
        effective_date: NaiveDate,
        cost: i64,
        accumulated: i64,
    ) -> LifecycleAdjustment {
        LifecycleAdjustment {
            id: Uuid::new_v4(),
            effective_date,
            event_type: "cost_adjustment".into(),
            disposal_percent: None,
            reversal_of: None,
            cost_delta: Decimal::from(cost),
            accumulated_depreciation_delta: Decimal::from(accumulated),
        }
    }

    fn adjustment(day: u32, cost: i64, accumulated: i64) -> LifecycleAdjustment {
        adjustment_on(date(day), cost, accumulated)
    }

    #[test]
    fn mid_period_capitalization_increases_only_prospective_depreciation() {
        let rows = prospective_schedule(
            &sample(),
            date(1),
            date(31),
            Decimal::from(1200),
            Decimal::from(200),
            &[adjustment(16, 250, 0)],
        );
        assert_eq!(rows.len(), 1);
        assert!(rows[0].depreciation > Decimal::from(100));
        assert!(rows[0].depreciation < Decimal::from(120));
        assert_eq!(
            rows[0].accumulated,
            Decimal::from(200) + rows[0].depreciation
        );
    }

    #[test]
    fn partial_disposal_reduces_future_depreciation_and_accumulated_depreciation() {
        let rows = prospective_schedule(
            &sample(),
            date(1),
            date(31),
            Decimal::from(1200),
            Decimal::from(200),
            &[LifecycleAdjustment {
                event_type: "disposal".into(),
                disposal_percent: Some(Decimal::from(25)),
                ..adjustment(16, -300, -50)
            }],
        );
        assert_eq!(rows.len(), 1);
        assert!(rows[0].depreciation < Decimal::from(100));
        assert!(rows[0].depreciation > Decimal::from(70));
        assert!(rows[0].accumulated < Decimal::from(250));
    }

    #[test]
    fn reversal_before_period_start_nets_the_original_lifecycle_entry() {
        let rows = prospective_schedule(
            &sample(),
            NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 3, 31).unwrap(),
            Decimal::from(1200),
            Decimal::from(200),
            &[
                adjustment_on(NaiveDate::from_ymd_opt(2025, 2, 10).unwrap(), 250, 0),
                LifecycleAdjustment {
                    event_type: "reversal".into(),
                    reversal_of: Some(Uuid::nil()),
                    ..adjustment_on(NaiveDate::from_ymd_opt(2025, 2, 20).unwrap(), -250, 0)
                },
            ],
        );
        assert_eq!(rows[0].depreciation, Decimal::from(100));
        assert_eq!(rows[0].accumulated, Decimal::from(300));
    }

    #[test]
    fn same_period_reversal_restores_disposed_current_period_accumulation() {
        let disposal_id = Uuid::new_v4();
        let disposal = LifecycleAdjustment {
            id: disposal_id,
            event_type: "disposal".into(),
            disposal_percent: Some(Decimal::from(25)),
            ..adjustment(10, -300, -50)
        };
        let reversal = LifecycleAdjustment {
            event_type: "reversal".into(),
            reversal_of: Some(disposal_id),
            ..adjustment(20, 300, 50)
        };
        let rows = prospective_schedule(
            &sample(),
            date(1),
            date(31),
            Decimal::from(1200),
            Decimal::from(200),
            &[disposal, reversal],
        );
        assert_eq!(rows.len(), 1);
        assert!(rows[0].depreciation > Decimal::ZERO);
        assert!(rows[0].depreciation < Decimal::from(100));
        assert_eq!(
            rows[0].accumulated,
            Decimal::from(200) + rows[0].depreciation
        );
    }

    #[test]
    fn posted_accumulated_depreciation_is_used_as_the_opening_balance() {
        let rows = prospective_schedule(
            &sample(),
            NaiveDate::from_ymd_opt(2025, 4, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 4, 30).unwrap(),
            Decimal::from(1200),
            Decimal::from(300),
            &[],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].depreciation, Decimal::from(100));
        assert_eq!(rows[0].accumulated, Decimal::from(400));
    }

    #[test]
    fn full_retirement_stops_depreciation_from_its_effective_date() {
        let rows = prospective_schedule(
            &sample(),
            date(1),
            date(31),
            Decimal::from(1200),
            Decimal::from(200),
            &[LifecycleAdjustment {
                event_type: "retirement".into(),
                disposal_percent: Some(Decimal::from(100)),
                ..adjustment(16, -1200, -200)
            }],
        );
        assert_eq!(rows.len(), 1);
        assert!(rows[0].depreciation > Decimal::ZERO);
        assert!(rows[0].depreciation < Decimal::from(100));
        assert_eq!(rows[0].net_book_value, Decimal::ZERO);
    }
}

#[cfg(test)]
mod lifecycle_depreciation_integration_tests {
    use super::*;
    use axum::http::header;
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn preview_applies_mid_period_capitalization_after_posted_opening_balance(pool: PgPool) {
        let user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES('accounting_lifecycle_test','unused') RETURNING id",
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

        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('ACCLIFE1','Accounting Lifecycle Test') RETURNING id",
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
        let branch: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'ACC','Accounting') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let category: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'ACC','Equipment',12) RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let asset: Uuid = sqlx::query_scalar(
            "INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'ACC-LIFE-001','Equipment','2025-01-01','2025-01-01',1200,0,12,$4) RETURNING id",
        )
        .bind(entity)
        .bind(category)
        .bind(branch)
        .bind(user)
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
        .bind(user)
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

        let prior_period: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025-01-02','2025-01-01','2025-02-28') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let current_period: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025-03','2025-03-01','2025-03-31') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let posted_run: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,status,currency,total_depreciation,asset_count,snapshot,created_by,posted_by,posted_at) VALUES($1,$2,$3,'posted-opening','previewed','YER',200,1,'{}',$4,NULL,NULL) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(prior_period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO depreciation_run_lines(run_id,accounting_book_id,legal_entity_id,asset_id,policy_id,period_start,period_end,opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation,calculation_snapshot) VALUES($1,$2,$3,$4,$5,'2025-01-01','2025-02-28',0,200,200,'{}')",
        )
        .bind(posted_run)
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
        .bind(posted_run)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

        let stale_run: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,status,currency,total_depreciation,asset_count,snapshot,created_by) VALUES($1,$2,$3,'stale-before-lifecycle','previewed','YER',100,1,'{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(current_period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO depreciation_run_lines(run_id,accounting_book_id,legal_entity_id,asset_id,policy_id,period_start,period_end,opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation,calculation_snapshot) VALUES($1,$2,$3,$4,$5,'2025-03-01','2025-03-31',200,100,300,'{}')",
        )
        .bind(stale_run)
        .bind(book)
        .bind(entity)
        .bind(asset)
        .bind(policy)
        .execute(&pool)
        .await
        .unwrap();

        let event: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_lifecycle_events(legal_entity_id,asset_id,event_type,accounting_period_id,effective_date,status,idempotency_key,reason,amount,before_snapshot,after_snapshot,created_by,posted_by,posted_at) VALUES($1,$2,'capitalization',$3,'2025-03-16','draft','cap-mid-period','approved component upgrade',250,'{}','{}',$4,NULL,NULL) RETURNING id",
        )
        .bind(entity)
        .bind(asset)
        .bind(current_period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO asset_lifecycle_book_entries(event_id,legal_entity_id,asset_id,accounting_book_id,cost_before,cost_delta,cost_after,accumulated_depreciation_before,accumulated_depreciation_delta,accumulated_depreciation_after,snapshot) VALUES($1,$2,$3,$4,1200,250,1450,200,0,200,'{}')",
        )
        .bind(event)
        .bind(entity)
        .bind(asset)
        .bind(book)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE asset_lifecycle_events SET status='posted',posted_by=$2,posted_at=NOW() WHERE id=$1")
            .bind(event)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();

        let token = "accounting-lifecycle-session";
        let token_hash = Sha256::digest(token.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(user)
            .bind(token_hash)
            .bind(chrono::Utc::now() + chrono::Duration::hours(1))
            .execute(&pool)
            .await
            .unwrap();
        let state = crate::db::AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());

        let stale_post = post_run(
            State(state.clone()),
            headers.clone(),
            Path(stale_run),
            Json(PostInput {
                idempotency_key: "stale-before-lifecycle".into(),
            }),
        )
        .await;
        assert!(
            stale_post.is_err(),
            "a preview must be rejected if a cost-affecting lifecycle event was posted after it was created"
        );

        let preview = preview_run(
            State(state.clone()),
            headers.clone(),
            Json(PreviewInput {
                accounting_book_id: book,
                accounting_period_id: current_period,
                idempotency_key: "march-lifecycle-preview".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(preview.asset_count, 1);
        let line = sqlx::query(
            "SELECT opening_accumulated_depreciation,depreciation_amount,closing_accumulated_depreciation FROM depreciation_run_lines WHERE run_id=$1 AND asset_id=$2",
        )
        .bind(preview.run_id)
        .bind(asset)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        assert_eq!(
            line.get::<Decimal, _>("opening_accumulated_depreciation"),
            Decimal::from(200)
        );
        let depreciation = line.get::<Decimal, _>("depreciation_amount");
        assert!(depreciation > Decimal::from(100));
        assert!(depreciation < Decimal::from(120));
        assert_eq!(
            line.get::<Decimal, _>("closing_accumulated_depreciation"),
            Decimal::from(200) + depreciation
        );

        let posted_fresh_preview = post_run(
            State(state),
            headers,
            Path(preview.run_id),
            Json(PostInput {
                idempotency_key: "march-lifecycle-preview".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(posted_fresh_preview.0["status"], "posted");
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;
    #[test]
    fn daily_prorata_spans_partial_first_and_final_months() {
        let c = CalcInput {
            asset_id: Uuid::nil(),
            policy_id: Uuid::nil(),
            acquisition_cost: Decimal::from(1200),
            residual_value: Decimal::ZERO,
            useful_life_months: 12,
            in_service_date: NaiveDate::from_ymd_opt(2025, 1, 16).unwrap(),
            retirement_date: None,
            convention: "daily_prorata".into(),
            rounding_scale: 2,
            posted_accumulated: Decimal::ZERO,
            last_posted_end: None,
        };
        let rows = schedule(&c);
        let sum: Decimal = rows.iter().map(|x| x.depreciation).sum();
        assert_eq!(rows.len(), 13);
        assert_eq!(
            rows.first().unwrap().depreciation,
            Decimal::from_str("51.61").unwrap()
        );
        assert_eq!(sum, Decimal::from(1200));
    }
}

#[cfg(test)]
mod retirement_tests {
    use super::*;

    fn sample(convention: &str, retirement_date: NaiveDate) -> CalcInput {
        CalcInput {
            asset_id: Uuid::nil(),
            policy_id: Uuid::nil(),
            acquisition_cost: Decimal::from(1200),
            residual_value: Decimal::ZERO,
            useful_life_months: 12,
            in_service_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            retirement_date: Some(retirement_date),
            convention: convention.into(),
            rounding_scale: 2,
            posted_accumulated: Decimal::ZERO,
            last_posted_end: None,
        }
    }

    #[test]
    fn full_month_convention_includes_retirement_month_only() {
        let rows = schedule(&sample(
            "full_month",
            NaiveDate::from_ymd_opt(2025, 6, 15).unwrap(),
        ));
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows.last().unwrap().period_start,
            NaiveDate::from_ymd_opt(2025, 6, 1).unwrap()
        );
    }

    #[test]
    fn next_month_convention_stops_in_retirement_month() {
        let rows = schedule(&sample(
            "next_month",
            NaiveDate::from_ymd_opt(2025, 6, 15).unwrap(),
        ));
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows.last().unwrap().period_start,
            NaiveDate::from_ymd_opt(2025, 5, 1).unwrap()
        );
    }

    #[test]
    fn daily_prorata_convention_prorates_retirement_month_without_accelerating_remaining_basis() {
        let rows = schedule(&sample(
            "daily_prorata",
            NaiveDate::from_ymd_opt(2025, 6, 15).unwrap(),
        ));
        assert_eq!(rows.len(), 6);
        assert_eq!(rows.last().unwrap().depreciation, Decimal::from(50));
        let total: Decimal = rows.iter().map(|row| row.depreciation).sum();
        assert!(total < Decimal::from(1200));
    }
}

#[cfg(test)]
mod posting_database_tests {
    use super::*;
    use axum::http::header;
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;

    async fn posting_fixture(pool: PgPool) -> (AppState, HeaderMap, Uuid, Uuid, Uuid) {
        let user: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES($1,'unused') RETURNING id",
        )
        .bind(format!("depreciation_post_{}", Uuid::new_v4()))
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

        let entity: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES($1,'Depreciation Posting Test') RETURNING id",
        )
        .bind(format!("DPT{}", &Uuid::new_v4().simple().to_string()[..16]))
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
            "INSERT INTO accounting_books(legal_entity_id,code,name,currency) VALUES($1,'FIN','Financial','YER') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();
        let period: Uuid = sqlx::query_scalar(
            "INSERT INTO accounting_periods(legal_entity_id,code,starts_on,ends_on) VALUES($1,'2025','2025-01-01','2025-12-31') RETURNING id",
        )
        .bind(entity)
        .fetch_one(&pool)
        .await
        .unwrap();

        let run_a: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,currency,snapshot,created_by) VALUES($1,$2,$3,'key-A','YER','{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        let run_b: Uuid = sqlx::query_scalar(
            "INSERT INTO depreciation_runs(legal_entity_id,accounting_book_id,accounting_period_id,idempotency_key,currency,snapshot,created_by) VALUES($1,$2,$3,'key-B','YER','{}',$4) RETURNING id",
        )
        .bind(entity)
        .bind(book)
        .bind(period)
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();

        let token = format!("depreciation-post-{}", Uuid::new_v4());
        let token_hash = Sha256::digest(token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        sqlx::query(
            "INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '1 hour')",
        )
        .bind(user)
        .bind(token_hash)
        .execute(&pool)
        .await
        .unwrap();

        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("momken_session={token}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());

        (
            AppState {
                pool,
                cookie_secure: false,
                web_origin: "https://app.example".into(),
            },
            headers,
            run_a,
            run_b,
            period,
        )
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn only_one_distinct_depreciation_run_can_post_for_a_book_period(pool: PgPool) {
        let (state, headers, first, second, _period) = posting_fixture(pool).await;
        let posted = post_run(
            State(state.clone()),
            headers.clone(),
            Path(first),
            Json(PostInput {
                idempotency_key: "key-A".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(posted.0["status"], "posted");

        let replay = post_run(
            State(state.clone()),
            headers.clone(),
            Path(first),
            Json(PostInput {
                idempotency_key: "key-A".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(replay.0["idempotent"], true);

        let duplicate = post_run(
            State(state.clone()),
            headers,
            Path(second),
            Json(PostInput {
                idempotency_key: "key-B".into(),
            }),
        )
        .await;
        assert!(
            duplicate.is_err(),
            "a second distinct run must not post in the same book and period"
        );

        let posted_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM depreciation_runs WHERE accounting_book_id=(SELECT accounting_book_id FROM depreciation_runs WHERE id=$1) AND accounting_period_id=(SELECT accounting_period_id FROM depreciation_runs WHERE id=$1) AND status='posted'",
        )
        .bind(first)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        assert_eq!(posted_count, 1);

        let immutable =
            sqlx::query(r#"UPDATE depreciation_runs SET snapshot='null'::jsonb WHERE id=$1"#)
                .bind(first)
                .execute(&state.pool)
                .await;
        assert!(immutable.is_err(), "posted run evidence must be immutable");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn posting_rejects_a_closed_accounting_period(pool: PgPool) {
        let (state, headers, first, _second, period) = posting_fixture(pool).await;
        sqlx::query("UPDATE accounting_periods SET status='closed' WHERE id=$1")
            .bind(period)
            .execute(&state.pool)
            .await
            .unwrap();

        let result = post_run(
            State(state),
            headers,
            Path(first),
            Json(PostInput {
                idempotency_key: "key-A".into(),
            }),
        )
        .await;
        assert!(
            result.is_err(),
            "closed periods must reject depreciation posting"
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn asset_assignment_and_preview_are_idempotent_for_the_same_key(pool: PgPool) {
        let (state, headers, run_id, _other_run, period_id) = posting_fixture(pool).await;
        let (entity_id, book_id, user_id): (Uuid, Uuid, Uuid) = sqlx::query_as(
            "SELECT r.legal_entity_id,r.accounting_book_id,ue.user_id FROM depreciation_runs r JOIN user_legal_entities ue ON ue.legal_entity_id=r.legal_entity_id WHERE r.id=$1 LIMIT 1",
        )
        .bind(run_id)
        .fetch_one(&state.pool)
        .await
        .unwrap();

        let branch_id: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id",
        )
        .bind(entity_id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        let category_id: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'EQUIP','Equipment',12) RETURNING id",
        )
        .bind(entity_id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
        let asset_id: Uuid = sqlx::query_scalar(
            "INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'DEP-001','Test equipment','2025-01-01','2025-01-01',1200,0,12,$4) RETURNING id",
        )
        .bind(entity_id)
        .bind(category_id)
        .bind(branch_id)
        .bind(user_id)
        .fetch_one(&state.pool)
        .await
        .unwrap();

        let policy = create_policy(
            State(state.clone()),
            headers.clone(),
            Path(book_id),
            Json(PolicyInput {
                version: 1,
                convention: Some("full_month".into()),
                rounding_scale: Some(2),
                effective_from: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            }),
        )
        .await
        .unwrap();
        let assigned = assign_asset(
            State(state.clone()),
            headers.clone(),
            Path(book_id),
            Json(BalanceInput {
                asset_id,
                policy_id: policy.0.id,
                acquisition_cost: "1200".into(),
                residual_value: "0".into(),
                useful_life_months: 12,
                in_service_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(assigned.0.asset_id, asset_id);

        let first = preview_run(
            State(state.clone()),
            headers.clone(),
            Json(PreviewInput {
                accounting_book_id: book_id,
                accounting_period_id: period_id,
                idempotency_key: "preview-2025".into(),
            }),
        )
        .await
        .unwrap();
        let second = preview_run(
            State(state.clone()),
            headers,
            Json(PreviewInput {
                accounting_book_id: book_id,
                accounting_period_id: period_id,
                idempotency_key: "preview-2025".into(),
            }),
        )
        .await
        .unwrap();

        assert_eq!(first.0.run_id, second.0.run_id);
        assert_eq!(first.0.status, "previewed");
        assert_eq!(first.0.asset_count, 1);
        assert_eq!(first.0.total_depreciation, Decimal::from(1200));
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn concurrent_distinct_depreciation_posts_serialize_to_one_success(pool: PgPool) {
        let (state, headers, first, second, _period) = posting_fixture(pool).await;
        let (a, b) = tokio::join!(
            post_run(
                State(state.clone()),
                headers.clone(),
                Path(first),
                Json(PostInput {
                    idempotency_key: "key-A".into(),
                })
            ),
            post_run(
                State(state.clone()),
                headers,
                Path(second),
                Json(PostInput {
                    idempotency_key: "key-B".into(),
                })
            ),
        );

        assert_ne!(a.is_ok(), b.is_ok(), "exactly one distinct run may post");
        let posted_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM depreciation_runs WHERE status='posted'")
                .fetch_one(&state.pool)
                .await
                .unwrap();
        assert_eq!(posted_count, 1);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn policy_listing_is_entity_scoped_and_orders_latest_version_first(pool: PgPool) {
        let (state, headers, run_id, _other_run, _period) = posting_fixture(pool).await;
        let book_id: Uuid =
            sqlx::query_scalar("SELECT accounting_book_id FROM depreciation_runs WHERE id=$1")
                .bind(run_id)
                .fetch_one(&state.pool)
                .await
                .unwrap();

        for version in [1, 2] {
            let policy = create_policy(
                State(state.clone()),
                headers.clone(),
                Path(book_id),
                Json(PolicyInput {
                    version,
                    convention: Some("full_month".into()),
                    rounding_scale: Some(2),
                    effective_from: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
                }),
            )
            .await
            .unwrap();
            assert_eq!(policy.0.version, version);
        }

        let listed = list_policies(State(state), headers, Path(book_id))
            .await
            .unwrap()
            .0;
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].version, 2);
        assert_eq!(listed[1].version, 1);
    }
}
