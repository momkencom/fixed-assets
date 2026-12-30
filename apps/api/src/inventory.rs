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
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, Row};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiscrepancyKind {
    Moved,
    CustodyMismatch,
}
fn classify_observation(
    eb: Option<&str>,
    el: Option<&str>,
    ec: Option<&str>,
    ob: Option<&str>,
    ol: Option<&str>,
    oc: Option<&str>,
) -> Vec<DiscrepancyKind> {
    let mut kinds = Vec::new();
    if eb != ob || el != ol {
        kinds.push(DiscrepancyKind::Moved);
    }
    if ec != oc {
        kinds.push(DiscrepancyKind::CustodyMismatch);
    }
    kinds
}

#[derive(Deserialize)]
pub struct CustodyInput {
    pub legal_entity_id: Uuid,
    pub custodian_user_id: Option<Uuid>,
    pub effective_date: NaiveDate,
    pub reason: String,
    pub evidence_reference: Option<String>,
}
#[derive(Serialize, FromRow)]
pub struct CustodyEvent {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub custodian_user_id: Option<Uuid>,
    pub effective_date: NaiveDate,
    pub reason: String,
    pub evidence_reference: Option<String>,
    pub recorded_by: Uuid,
    pub recorded_at: DateTime<Utc>,
}
pub async fn assign_custody(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset): Path<Uuid>,
    Json(i): Json<CustodyInput>,
) -> Result<Json<CustodyEvent>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("custody:write")).await?;
    let reason = i.reason.trim();
    if reason.is_empty() || reason.len() > 2000 {
        return Err(ApiError::Validation("a custody reason is required".into()));
    }
    let mut tx = s.pool.begin().await?;
    let asset_row=sqlx::query("SELECT id FROM assets WHERE id=$1 AND legal_entity_id=$2 AND EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$3 AND legal_entity_id=$2) FOR UPDATE")
  .bind(asset).bind(i.legal_entity_id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let _ = asset_row;
    if let Some(uid) = i.custodian_user_id {
        let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM user_legal_entities ue JOIN users u ON u.id=ue.user_id AND u.is_active WHERE ue.user_id=$1 AND ue.legal_entity_id=$2)").bind(uid).bind(i.legal_entity_id).fetch_one(&mut *tx).await?;
        if !ok {
            return Err(ApiError::Validation(
                "custodian must belong to the asset legal entity".into(),
            ));
        }
    }
    let latest: Option<NaiveDate> = sqlx::query_scalar(
        "SELECT MAX(effective_date) FROM asset_custody_events WHERE asset_id=$1",
    )
    .bind(asset)
    .fetch_one(&mut *tx)
    .await?;
    if latest.is_some_and(|d| i.effective_date < d) {
        return Err(ApiError::Validation(
            "custody effective date cannot precede the latest custody event".into(),
        ));
    }
    let row=sqlx::query_as::<_,CustodyEvent>("INSERT INTO asset_custody_events(legal_entity_id,asset_id,custodian_user_id,effective_date,reason,evidence_reference,recorded_by) VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id,asset_id,custodian_user_id,effective_date,reason,evidence_reference,recorded_by,recorded_at")
 .bind(i.legal_entity_id).bind(asset).bind(i.custodian_user_id).bind(i.effective_date).bind(reason).bind(i.evidence_reference.as_deref().map(str::trim).filter(|x|!x.is_empty())).bind(actor.id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}
pub async fn list_custody(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset): Path<Uuid>,
) -> Result<Json<Vec<CustodyEvent>>, ApiError> {
    let actor = require_permission(&s, &h, Some("custody:read")).await?;
    let rows=sqlx::query_as::<_,CustodyEvent>("SELECT c.id,c.asset_id,c.custodian_user_id,c.effective_date,c.reason,c.evidence_reference,c.recorded_by,c.recorded_at FROM asset_custody_events c JOIN user_legal_entities ue ON ue.legal_entity_id=c.legal_entity_id WHERE c.asset_id=$1 AND ue.user_id=$2 ORDER BY c.effective_date DESC,c.recorded_at DESC").bind(asset).bind(actor.id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct IdentifierInput {
    pub legal_entity_id: Uuid,
    pub identifier_type: String,
}
#[derive(Serialize, FromRow)]
pub struct AssetIdentifier {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub identifier_type: String,
    pub identifier_value: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}
pub async fn create_identifier(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset): Path<Uuid>,
    Json(i): Json<IdentifierInput>,
) -> Result<Json<AssetIdentifier>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:write")).await?;
    if !["qr", "barcode"].contains(&i.identifier_type.as_str()) {
        return Err(ApiError::Validation(
            "identifier_type must be qr or barcode".into(),
        ));
    }
    let value = format!(
        "MOMKEN-{}-{}",
        i.identifier_type.to_uppercase(),
        Uuid::new_v4().simple()
    );
    let row=sqlx::query_as::<_,AssetIdentifier>("INSERT INTO asset_identifiers(legal_entity_id,asset_id,identifier_type,identifier_value,created_by) SELECT $1,$2,$3,$4,$5 WHERE EXISTS(SELECT 1 FROM assets a JOIN user_legal_entities ue ON ue.legal_entity_id=a.legal_entity_id WHERE a.id=$2 AND a.legal_entity_id=$1 AND ue.user_id=$5) RETURNING id,asset_id,identifier_type,identifier_value,is_active,created_at")
 .bind(i.legal_entity_id).bind(asset).bind(i.identifier_type).bind(value).bind(actor.id).fetch_optional(&s.pool).await.map_err(|error| match error {
  sqlx::Error::Database(db) if db.code().as_deref()==Some("23505") => ApiError::Validation("an active identifier of this type already exists for the asset".into()),
  other => ApiError::Database(other),
})?.ok_or(ApiError::NotFound)?;
    Ok(Json(row))
}
pub async fn list_identifiers(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(asset): Path<Uuid>,
) -> Result<Json<Vec<AssetIdentifier>>, ApiError> {
    let actor = require_permission(&s, &h, Some("assets:read")).await?;
    let rows=sqlx::query_as::<_,AssetIdentifier>("SELECT i.id,i.asset_id,i.identifier_type,i.identifier_value,i.is_active,i.created_at FROM asset_identifiers i JOIN user_legal_entities ue ON ue.legal_entity_id=i.legal_entity_id WHERE i.asset_id=$1 AND ue.user_id=$2 ORDER BY i.created_at DESC").bind(asset).bind(actor.id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CampaignInput {
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub branch_id: Uuid,
    pub location_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
}
#[derive(Serialize, FromRow)]
pub struct Campaign {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub branch_id: Uuid,
    pub location_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}
pub async fn create_campaign(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<CampaignInput>,
) -> Result<Json<Campaign>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:write")).await?;
    let code = i.code.trim().to_uppercase();
    let name = i.name.trim();
    if code.is_empty() || code.len() > 40 || name.is_empty() || name.len() > 200 {
        return Err(ApiError::Validation(
            "campaign code and name are required".into(),
        ));
    }
    let row=sqlx::query_as::<_,Campaign>("INSERT INTO inventory_campaigns(legal_entity_id,code,name,branch_id,location_id,category_id,created_by) SELECT $1,$2,$3,$4,$5,$6,$7 WHERE EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$7 AND legal_entity_id=$1) AND EXISTS(SELECT 1 FROM branches WHERE id=$4 AND legal_entity_id=$1) AND ($5::uuid IS NULL OR EXISTS(SELECT 1 FROM locations WHERE id=$5 AND branch_id=$4)) AND ($6::uuid IS NULL OR EXISTS(SELECT 1 FROM asset_categories WHERE id=$6 AND legal_entity_id=$1)) RETURNING id,legal_entity_id,code,name,branch_id,location_id,category_id,status,created_at,started_at,completed_at")
 .bind(i.legal_entity_id).bind(code).bind(name).bind(i.branch_id).bind(i.location_id).bind(i.category_id).bind(actor.id).fetch_optional(&s.pool).await?.ok_or(ApiError::Validation("campaign scope is invalid or outside your entity access".into()))?;
    Ok(Json(row))
}
pub async fn start_campaign(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Campaign>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:write")).await?;
    let mut tx = s.pool.begin().await?;
    let campaign = sqlx::query("SELECT legal_entity_id,branch_id,location_id,category_id FROM inventory_campaigns WHERE id=$1 AND status='draft' AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=inventory_campaigns.legal_entity_id AND ue.user_id=$2) FOR UPDATE")
        .bind(id).bind(actor.id).fetch_optional(&mut *tx).await?
        .ok_or(ApiError::Validation("campaign must be a draft within your access".into()))?;
    let entity: Uuid = campaign.get("legal_entity_id");
    let branch: Uuid = campaign.get("branch_id");
    let location: Option<Uuid> = campaign.get("location_id");
    let category: Option<Uuid> = campaign.get("category_id");
    sqlx::query("INSERT INTO inventory_campaign_expected_assets(campaign_id,legal_entity_id,asset_id,expected_branch_id,expected_location_id,expected_custodian_user_id) SELECT $1,a.legal_entity_id,a.id,a.branch_id,a.location_id,(SELECT ce.custodian_user_id FROM asset_custody_events ce WHERE ce.asset_id=a.id AND ce.effective_date<=CURRENT_DATE ORDER BY ce.effective_date DESC,ce.recorded_at DESC LIMIT 1) FROM assets a WHERE a.legal_entity_id=$2 AND a.branch_id=$3 AND ($4::uuid IS NULL OR a.location_id=$4) AND ($5::uuid IS NULL OR a.category_id=$5)")
        .bind(id).bind(entity).bind(branch).bind(location).bind(category).execute(&mut *tx).await?;
    let row=sqlx::query_as::<_,Campaign>("UPDATE inventory_campaigns SET status='active',started_at=NOW(),started_by=$2 WHERE id=$1 RETURNING id,legal_entity_id,code,name,branch_id,location_id,category_id,status,created_at,started_at,completed_at")
        .bind(id).bind(actor.id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}
pub async fn get_campaign(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Campaign>, ApiError> {
    let actor = require_permission(&s, &h, Some("inventory:read")).await?;
    let row=sqlx::query_as::<_,Campaign>("SELECT c.id,c.legal_entity_id,c.code,c.name,c.branch_id,c.location_id,c.category_id,c.status,c.created_at,c.started_at,c.completed_at FROM inventory_campaigns c JOIN user_legal_entities ue ON ue.legal_entity_id=c.legal_entity_id WHERE c.id=$1 AND ue.user_id=$2").bind(id).bind(actor.id).fetch_optional(&s.pool).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct ScanInput {
    pub client_event_id: String,
    pub raw_identifier: String,
    pub observed_branch_id: Option<Uuid>,
    pub observed_location_id: Option<Uuid>,
    pub observed_custodian_user_id: Option<Uuid>,
    pub note: Option<String>,
}
#[derive(Serialize, FromRow)]
pub struct ScanAttempt {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub client_event_id: String,
    pub raw_identifier: String,
    pub asset_id: Option<Uuid>,
    pub scan_status: String,
    pub observed_branch_id: Option<Uuid>,
    pub observed_location_id: Option<Uuid>,
    pub observed_custodian_user_id: Option<Uuid>,
    pub scanned_at: DateTime<Utc>,
    pub note: String,
}
pub async fn capture_scan(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(campaign): Path<Uuid>,
    Json(i): Json<ScanInput>,
) -> Result<Json<ScanAttempt>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:write")).await?;
    let client = i.client_event_id.trim();
    let raw = i.raw_identifier.trim();
    if client.is_empty() || client.len() > 120 || raw.is_empty() || raw.len() > 160 {
        return Err(ApiError::Validation(
            "client_event_id and raw_identifier are required".into(),
        ));
    }
    let mut tx = s.pool.begin().await?;
    let c=sqlx::query("SELECT legal_entity_id,status FROM inventory_campaigns WHERE id=$1 AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=inventory_campaigns.legal_entity_id AND ue.user_id=$2) FOR UPDATE").bind(campaign).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let entity: Uuid = c.get("legal_entity_id");
    if let Some(existing)=sqlx::query_as::<_,ScanAttempt>("SELECT id,campaign_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,observed_location_id,observed_custodian_user_id,scanned_at,note FROM inventory_scan_attempts WHERE campaign_id=$1 AND client_event_id=$2").bind(campaign).bind(client).fetch_optional(&mut *tx).await?{
  if existing.raw_identifier!=raw || existing.observed_branch_id!=i.observed_branch_id || existing.observed_location_id!=i.observed_location_id || existing.observed_custodian_user_id!=i.observed_custodian_user_id || existing.note!=i.note.as_deref().unwrap_or("") {
    return Err(ApiError::Validation("client_event_id was reused with a different scan payload".into()));
  }
  tx.commit().await?;return Ok(Json(existing));
 }
    if c.get::<String, _>("status") != "active" {
        return Err(ApiError::Validation(
            "scans are accepted only by active campaigns".into(),
        ));
    }
    if let Some(b) = i.observed_branch_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM branches WHERE id=$1 AND legal_entity_id=$2)",
        )
        .bind(b)
        .bind(entity)
        .fetch_one(&mut *tx)
        .await?;
        if !ok {
            return Err(ApiError::Validation(
                "observed branch is outside campaign entity".into(),
            ));
        }
    }
    if i.observed_location_id.is_some() && i.observed_branch_id.is_none() {
        return Err(ApiError::Validation(
            "observed_branch_id is required when an observed location is supplied".into(),
        ));
    }
    if let Some(l) = i.observed_location_id {
        let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM locations l JOIN branches b ON b.id=l.branch_id WHERE l.id=$1 AND b.legal_entity_id=$2 AND ($3::uuid IS NULL OR l.branch_id=$3))").bind(l).bind(entity).bind(i.observed_branch_id).fetch_one(&mut *tx).await?;
        if !ok {
            return Err(ApiError::Validation(
                "observed location is outside observed branch".into(),
            ));
        }
    }
    if let Some(u) = i.observed_custodian_user_id {
        let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)").bind(u).bind(entity).fetch_one(&mut *tx).await?;
        if !ok {
            return Err(ApiError::Validation(
                "observed custodian is outside campaign entity".into(),
            ));
        }
    }
    let asset:Option<Uuid>=sqlx::query_scalar("SELECT a.id FROM assets a WHERE a.legal_entity_id=$1 AND (UPPER(a.asset_tag)=UPPER($2) OR EXISTS(SELECT 1 FROM asset_identifiers i WHERE i.asset_id=a.id AND i.legal_entity_id=$1 AND i.identifier_value=$2 AND i.is_active))").bind(entity).bind(raw).fetch_optional(&mut *tx).await?;
    let scan_status=if asset.is_none(){"unknown"}else if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM inventory_scan_attempts WHERE campaign_id=$1 AND asset_id=$2 AND scan_status='captured')").bind(campaign).bind(asset).fetch_one(&mut *tx).await?{"duplicate"}else{"captured"};
    let row=sqlx::query_as::<_,ScanAttempt>("INSERT INTO inventory_scan_attempts(campaign_id,legal_entity_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,observed_location_id,observed_custodian_user_id,scanned_by,note) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) RETURNING id,campaign_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,observed_location_id,observed_custodian_user_id,scanned_at,note")
 .bind(campaign).bind(entity).bind(client).bind(raw).bind(asset).bind(scan_status).bind(i.observed_branch_id).bind(i.observed_location_id).bind(i.observed_custodian_user_id).bind(actor.id).bind(i.note.as_deref().unwrap_or("")).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}
pub async fn list_scans(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ScanAttempt>>, ApiError> {
    let actor = require_permission(&s, &h, Some("inventory:read")).await?;
    let rows=sqlx::query_as::<_,ScanAttempt>("SELECT x.id,x.campaign_id,x.client_event_id,x.raw_identifier,x.asset_id,x.scan_status,x.observed_branch_id,x.observed_location_id,x.observed_custodian_user_id,x.scanned_at,x.note FROM inventory_scan_attempts x JOIN inventory_campaigns c ON c.id=x.campaign_id JOIN user_legal_entities ue ON ue.legal_entity_id=c.legal_entity_id WHERE c.id=$1 AND ue.user_id=$2 ORDER BY x.scanned_at,x.id").bind(id).bind(actor.id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}

pub async fn complete_campaign(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Campaign>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:write")).await?;
    let mut tx = s.pool.begin().await?;
    let c=sqlx::query("SELECT * FROM inventory_campaigns WHERE id=$1 AND status='active' AND EXISTS(SELECT 1 FROM user_legal_entities ue WHERE ue.legal_entity_id=inventory_campaigns.legal_entity_id AND ue.user_id=$2) FOR UPDATE").bind(id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::Validation("only an active campaign within your access can be completed".into()))?;
    let entity: Uuid = c.get("legal_entity_id");
    let branch: Uuid = c.get("branch_id");
    let expected=sqlx::query("SELECT asset_id AS id,expected_branch_id AS branch_id,expected_location_id AS location_id,expected_custodian_user_id AS custodian FROM inventory_campaign_expected_assets WHERE campaign_id=$1 AND legal_entity_id=$2 ORDER BY asset_id").bind(id).bind(entity).fetch_all(&mut *tx).await?;
    let scans=sqlx::query("SELECT asset_id,observed_branch_id,observed_location_id,observed_custodian_user_id FROM inventory_scan_attempts WHERE campaign_id=$1 AND scan_status='captured' AND asset_id IS NOT NULL").bind(id).fetch_all(&mut *tx).await?;
    let mut expected_ids = HashSet::new();
    for a in &expected {
        let aid: Uuid = a.get("id");
        expected_ids.insert(aid);
        if let Some(scan) = scans
            .iter()
            .find(|r| r.get::<Option<Uuid>, _>("asset_id") == Some(aid))
        {
            let eb = Some(a.get::<Uuid, _>("branch_id").to_string());
            let el = a
                .get::<Option<Uuid>, _>("location_id")
                .map(|v| v.to_string());
            let ec = a.get::<Option<Uuid>, _>("custodian").map(|v| v.to_string());
            let ob = scan
                .get::<Option<Uuid>, _>("observed_branch_id")
                .map(|v| v.to_string())
                .or_else(|| Some(branch.to_string()));
            let ol = scan
                .get::<Option<Uuid>, _>("observed_location_id")
                .map(|v| v.to_string());
            let oc = scan
                .get::<Option<Uuid>, _>("observed_custodian_user_id")
                .map(|v| v.to_string());
            for kind in classify_observation(
                eb.as_deref(),
                el.as_deref(),
                ec.as_deref(),
                ob.as_deref(),
                ol.as_deref(),
                oc.as_deref(),
            ) {
                let label = match kind {
                    DiscrepancyKind::Moved => "moved",
                    DiscrepancyKind::CustodyMismatch => "custody_mismatch",
                };
                sqlx::query("INSERT INTO inventory_discrepancies(campaign_id,legal_entity_id,asset_id,discrepancy_type,expected_snapshot,observed_snapshot) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(campaign_id,asset_id,discrepancy_type) DO NOTHING")
                    .bind(id).bind(entity).bind(aid).bind(label)
                    .bind(json!({"branch_id":eb,"location_id":el,"custodian_user_id":ec}))
                    .bind(json!({"branch_id":ob,"location_id":ol,"custodian_user_id":oc}))
                    .execute(&mut *tx).await?;
            }
        } else {
            sqlx::query("INSERT INTO inventory_discrepancies(campaign_id,legal_entity_id,asset_id,discrepancy_type,expected_snapshot) VALUES($1,$2,$3,'missing',$4) ON CONFLICT(campaign_id,asset_id,discrepancy_type) DO NOTHING").bind(id).bind(entity).bind(aid).bind(json!({"branch_id":branch,"location_id":a.get::<Option<Uuid>,_>("location_id"),"custodian_user_id":a.get::<Option<Uuid>,_>("custodian")})).execute(&mut *tx).await?;
        }
    }
    for scan in &scans {
        if let Some(aid) = scan.get::<Option<Uuid>, _>("asset_id") {
            if !expected_ids.contains(&aid) {
                sqlx::query("INSERT INTO inventory_discrepancies(campaign_id,legal_entity_id,asset_id,discrepancy_type,observed_snapshot) VALUES($1,$2,$3,'unexpected',$4) ON CONFLICT(campaign_id,asset_id,discrepancy_type) DO NOTHING").bind(id).bind(entity).bind(aid).bind(json!({"branch_id":scan.get::<Option<Uuid>,_>("observed_branch_id"),"location_id":scan.get::<Option<Uuid>,_>("observed_location_id"),"custodian_user_id":scan.get::<Option<Uuid>,_>("observed_custodian_user_id")})).execute(&mut *tx).await?;
            }
        }
    }
    let row=sqlx::query_as::<_,Campaign>("UPDATE inventory_campaigns SET status='completed',completed_at=NOW(),completed_by=$2 WHERE id=$1 RETURNING id,legal_entity_id,code,name,branch_id,location_id,category_id,status,created_at,started_at,completed_at").bind(id).bind(actor.id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row))
}
#[derive(Serialize, FromRow)]
pub struct Discrepancy {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub asset_id: Option<Uuid>,
    pub discrepancy_type: String,
    pub expected_snapshot: Value,
    pub observed_snapshot: Value,
    pub status: String,
    pub created_at: DateTime<Utc>,
}
pub async fn list_discrepancies(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Discrepancy>>, ApiError> {
    let actor = require_permission(&s, &h, Some("inventory:read")).await?;
    let rows=sqlx::query_as::<_,Discrepancy>("SELECT d.id,d.campaign_id,d.asset_id,d.discrepancy_type,d.expected_snapshot,d.observed_snapshot,d.status,d.created_at FROM inventory_discrepancies d JOIN inventory_campaigns c ON c.id=d.campaign_id JOIN user_legal_entities ue ON ue.legal_entity_id=c.legal_entity_id WHERE c.id=$1 AND ue.user_id=$2 ORDER BY d.discrepancy_type,d.asset_id").bind(id).bind(actor.id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}
#[derive(Deserialize)]
pub struct ResolutionInput {
    pub resolution: String,
    pub reason: String,
    pub evidence_reference: Option<String>,
}
#[derive(Serialize, FromRow)]
pub struct Resolution {
    pub id: Uuid,
    pub discrepancy_id: Uuid,
    pub resolution: String,
    pub reason: String,
    pub evidence_reference: Option<String>,
    pub resolved_by: Uuid,
    pub resolved_at: DateTime<Utc>,
}
pub async fn resolve_discrepancy(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
    Json(i): Json<ResolutionInput>,
) -> Result<Json<Resolution>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("inventory:resolve")).await?;
    let reason = i.reason.trim();
    let resolution = i.resolution.trim();
    if reason.is_empty() || reason.len() > 2000 || resolution.is_empty() || resolution.len() > 24 {
        return Err(ApiError::Validation(
            "resolution and reason are required".into(),
        ));
    }
    let mut tx = s.pool.begin().await?;
    let discrepancy = sqlx::query("SELECT d.id,d.legal_entity_id FROM inventory_discrepancies d JOIN inventory_campaigns c ON c.id=d.campaign_id JOIN user_legal_entities ue ON ue.legal_entity_id=c.legal_entity_id WHERE d.id=$1 AND d.status='open' AND ue.user_id=$2 FOR UPDATE OF d")
        .bind(id)
        .bind(actor.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let entity: Uuid = discrepancy.get("legal_entity_id");
    let row=sqlx::query_as::<_,Resolution>("INSERT INTO inventory_discrepancy_resolutions(discrepancy_id,legal_entity_id,resolution,reason,evidence_reference,resolved_by) VALUES($1,$2,$3,$4,$5,$6) RETURNING id,discrepancy_id,resolution,reason,evidence_reference,resolved_by,resolved_at")
        .bind(id)
        .bind(entity)
        .bind(resolution)
        .bind(reason)
        .bind(i.evidence_reference.as_deref().map(str::trim).filter(|x|!x.is_empty()))
        .bind(actor.id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE inventory_discrepancies SET status='resolved' WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(row))
}

#[cfg(test)]
mod reconciliation_tests {
    use super::*;
    #[test]
    fn identifies_moved_assets() {
        assert_eq!(
            classify_observation(Some("b"), Some("r1"), None, Some("b"), Some("r2"), None),
            vec![DiscrepancyKind::Moved]
        );
    }
    #[test]
    fn identifies_custody_mismatch() {
        assert_eq!(
            classify_observation(
                Some("b"),
                Some("r1"),
                Some("u1"),
                Some("b"),
                Some("r1"),
                Some("u2")
            ),
            vec![DiscrepancyKind::CustodyMismatch]
        );
    }
    #[test]
    fn records_location_and_custody_mismatches_independently() {
        assert_eq!(
            classify_observation(
                Some("b"),
                Some("r1"),
                Some("u1"),
                Some("b"),
                Some("r2"),
                Some("u2")
            ),
            vec![DiscrepancyKind::Moved, DiscrepancyKind::CustodyMismatch]
        );
    }
    #[test]
    fn matching_observation_has_no_discrepancy() {
        assert_eq!(
            classify_observation(
                Some("b"),
                Some("r1"),
                Some("u1"),
                Some("b"),
                Some("r1"),
                Some("u1")
            ),
            Vec::<DiscrepancyKind>::new()
        );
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
    async fn custody_identifiers_and_campaign_scans_are_auditable_and_idempotent(pool: PgPool) {
        let user: Uuid = sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('inventory_flow_test','unused') RETURNING id")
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
            "INSERT INTO legal_entities(code,name) VALUES('INV1','Inventory Entity') RETURNING id",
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
        let branch: Uuid = sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let category: Uuid = sqlx::query_scalar("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Equipment',48) RETURNING id")
            .bind(entity).fetch_one(&pool).await.unwrap();
        let asset: Uuid = sqlx::query_scalar("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'INV-001','Laptop','2025-01-01','2025-01-01',1000,0,48,$4) RETURNING id")
            .bind(entity).bind(category).bind(branch).bind(user).fetch_one(&pool).await.unwrap();
        let _missing_asset: Uuid = sqlx::query_scalar("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'INV-002','Monitor','2025-01-01','2025-01-01',300,0,48,$4) RETURNING id")
            .bind(entity).bind(category).bind(branch).bind(user).fetch_one(&pool).await.unwrap();

        let token = "inventory-flow-session";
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
        let auditor: Uuid = sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('inventory_readonly_test','unused') RETURNING id")
            .fetch_one(&state.pool).await.unwrap();
        let auditor_role: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name='auditor'")
            .fetch_one(&state.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_roles(user_id,role_id) VALUES($1,$2)")
            .bind(auditor)
            .bind(auditor_role)
            .execute(&state.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(auditor)
            .bind(entity)
            .execute(&state.pool)
            .await
            .unwrap();
        let auditor_token = "inventory-auditor-session";
        let auditor_hash = Sha256::digest(auditor_token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        sqlx::query("INSERT INTO sessions(user_id,token_hash,expires_at) VALUES($1,$2,$3)")
            .bind(auditor)
            .bind(auditor_hash)
            .bind(Utc::now() + chrono::Duration::hours(1))
            .execute(&state.pool)
            .await
            .unwrap();
        let mut auditor_headers = HeaderMap::new();
        auditor_headers.insert(
            header::COOKIE,
            format!("momken_session={auditor_token}").parse().unwrap(),
        );
        auditor_headers.insert(header::ORIGIN, "https://app.example".parse().unwrap());
        assert!(assign_custody(
            State(state.clone()),
            auditor_headers.clone(),
            Path(asset),
            Json(CustodyInput {
                legal_entity_id: entity,
                custodian_user_id: Some(user),
                effective_date: NaiveDate::from_ymd_opt(2025, 2, 1).unwrap(),
                reason: "Unauthorized attempt".into(),
                evidence_reference: None
            })
        )
        .await
        .is_err());
        assert!(create_campaign(
            State(state.clone()),
            auditor_headers,
            Json(CampaignInput {
                legal_entity_id: entity,
                code: "READONLY".into(),
                name: "Must be denied".into(),
                branch_id: branch,
                location_id: None,
                category_id: None
            })
        )
        .await
        .is_err());

        let custody = assign_custody(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(CustodyInput {
                legal_entity_id: entity,
                custodian_user_id: Some(user),
                effective_date: NaiveDate::from_ymd_opt(2025, 2, 1).unwrap(),
                reason: "Initial custody".into(),
                evidence_reference: Some("HANDOVER-1".into()),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(custody.custodian_user_id, Some(user));
        let history = list_custody(State(state.clone()), headers.clone(), Path(asset))
            .await
            .unwrap()
            .0;
        assert_eq!(history.len(), 1);

        let identifier = create_identifier(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(IdentifierInput {
                legal_entity_id: entity,
                identifier_type: "qr".into(),
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(create_identifier(
            State(state.clone()),
            headers.clone(),
            Path(asset),
            Json(IdentifierInput {
                legal_entity_id: entity,
                identifier_type: "qr".into()
            })
        )
        .await
        .is_err());

        let campaign = create_campaign(
            State(state.clone()),
            headers.clone(),
            Json(CampaignInput {
                legal_entity_id: entity,
                code: "FY25-HQ".into(),
                name: "HQ physical count".into(),
                branch_id: branch,
                location_id: None,
                category_id: None,
            }),
        )
        .await
        .unwrap()
        .0;
        let before_start = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(ScanInput {
                client_event_id: "offline-1".into(),
                raw_identifier: identifier.identifier_value.clone(),
                observed_branch_id: Some(branch),
                observed_location_id: None,
                observed_custodian_user_id: Some(user),
                note: None,
            }),
        )
        .await;
        assert!(before_start.is_err());
        let active = start_campaign(State(state.clone()), headers.clone(), Path(campaign.id))
            .await
            .unwrap()
            .0;
        assert_eq!(active.status, "active");
        let moved_branch: Uuid = sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'REMOTE','Remote Office') RETURNING id")
            .bind(entity).fetch_one(&state.pool).await.unwrap();
        sqlx::query("UPDATE assets SET branch_id=$1 WHERE id=$2")
            .bind(moved_branch)
            .bind(asset)
            .execute(&state.pool)
            .await
            .unwrap();

        let unknown = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(ScanInput {
                client_event_id: "offline-unknown".into(),
                raw_identifier: "NO-SUCH-TAG".into(),
                observed_branch_id: Some(branch),
                observed_location_id: None,
                observed_custodian_user_id: None,
                note: Some("Unrecognized label".into()),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(unknown.scan_status, "unknown");
        let valid_input = || ScanInput {
            client_event_id: "offline-valid".into(),
            raw_identifier: identifier.identifier_value.clone(),
            observed_branch_id: Some(moved_branch),
            observed_location_id: None,
            observed_custodian_user_id: Some(user),
            note: None,
        };
        let valid = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(valid_input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(valid.scan_status, "captured");
        let replay = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(valid_input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replay.id, valid.id);
        let duplicate = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(ScanInput {
                client_event_id: "offline-duplicate".into(),
                raw_identifier: identifier.identifier_value.clone(),
                observed_branch_id: Some(branch),
                observed_location_id: None,
                observed_custodian_user_id: Some(user),
                note: None,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(duplicate.scan_status, "duplicate");
        let scans = list_scans(State(state.clone()), headers.clone(), Path(campaign.id))
            .await
            .unwrap()
            .0;
        assert_eq!(scans.len(), 3);

        let completed = complete_campaign(State(state.clone()), headers.clone(), Path(campaign.id))
            .await
            .unwrap()
            .0;
        assert_eq!(completed.status, "completed");
        let campaign_audit_actors: Vec<Uuid> = sqlx::query_scalar(
            "SELECT actor_id FROM audit_events WHERE object_type='inventory_campaigns' AND object_id=$1 AND action='status_changed' ORDER BY occurred_at",
        )
        .bind(campaign.id)
        .fetch_all(&state.pool)
        .await
        .unwrap();
        assert_eq!(campaign_audit_actors, vec![user, user]);
        let replay_after_completion = capture_scan(
            State(state.clone()),
            headers.clone(),
            Path(campaign.id),
            Json(valid_input()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replay_after_completion.id, valid.id);
        let discrepancies =
            list_discrepancies(State(state.clone()), headers.clone(), Path(campaign.id))
                .await
                .unwrap()
                .0;
        assert_eq!(discrepancies.len(), 2);
        assert!(discrepancies
            .iter()
            .any(|d| d.discrepancy_type == "missing"));
        assert!(discrepancies.iter().any(|d| d.discrepancy_type == "moved"));
        let missing = discrepancies
            .iter()
            .find(|d| d.discrepancy_type == "missing")
            .unwrap();
        let resolved = resolve_discrepancy(
            State(state.clone()),
            headers.clone(),
            Path(missing.id),
            Json(ResolutionInput {
                resolution: "asset_not_located".into(),
                reason: "Confirmed not found during recount".into(),
                evidence_reference: Some("COUNT-REPORT-1".into()),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(resolved.resolved_by, user);
        let after = list_discrepancies(State(state), headers, Path(campaign.id))
            .await
            .unwrap()
            .0;
        assert!(after
            .iter()
            .any(|d| d.id == missing.id && d.status == "resolved"));
    }
}

#[cfg(test)]
mod entity_integrity_tests {
    use super::*;
    use sqlx::PgPool;

    #[sqlx::test(migrations = "./migrations")]
    async fn custody_and_inventory_references_cannot_cross_legal_entities(pool: PgPool) {
        let user_a: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES($1,'unused') RETURNING id",
        )
        .bind(format!("scope_a_{}", Uuid::new_v4()))
        .fetch_one(&pool)
        .await
        .unwrap();
        let user_b: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,password_hash) VALUES($1,'unused') RETURNING id",
        )
        .bind(format!("scope_b_{}", Uuid::new_v4()))
        .fetch_one(&pool)
        .await
        .unwrap();
        let entity_a: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES($1,'Scope A') RETURNING id",
        )
        .bind(format!(
            "SCOPEA{}",
            &Uuid::new_v4().simple().to_string()[..14]
        ))
        .fetch_one(&pool)
        .await
        .unwrap();
        let entity_b: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES($1,'Scope B') RETURNING id",
        )
        .bind(format!(
            "SCOPEB{}",
            &Uuid::new_v4().simple().to_string()[..14]
        ))
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2),($3,$4)",
        )
            .bind(user_a)
            .bind(entity_a)
            .bind(user_b)
            .bind(entity_b)
            .execute(&pool)
            .await
            .unwrap();

        let branch_a: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id",
        )
        .bind(entity_a)
        .fetch_one(&pool)
        .await
        .unwrap();
        let branch_b: Uuid = sqlx::query_scalar(
            "INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id",
        )
        .bind(entity_b)
        .fetch_one(&pool)
        .await
        .unwrap();
        let location_b: Uuid = sqlx::query_scalar(
            "INSERT INTO locations(branch_id,code,name) VALUES($1,'REMOTE','Remote Location') RETURNING id",
        )
        .bind(branch_b)
        .fetch_one(&pool)
        .await
        .unwrap();
        let category_a: Uuid = sqlx::query_scalar(
            "INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'EQUIP','Equipment',36) RETURNING id",
        )
        .bind(entity_a)
        .fetch_one(&pool)
        .await
        .unwrap();
        let asset_a: Uuid = sqlx::query_scalar(
            "INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,'SCOPE-001','Scoped asset','2025-01-01','2025-01-01',1000,0,36,$4) RETURNING id",
        )
        .bind(entity_a)
        .bind(category_a)
        .bind(branch_a)
        .bind(user_a)
        .fetch_one(&pool)
        .await
        .unwrap();
        let campaign_a: Uuid = sqlx::query_scalar(
            "INSERT INTO inventory_campaigns(legal_entity_id,code,name,branch_id,created_by) VALUES($1,'SCOPE-COUNT','Scope count',$2,$3) RETURNING id",
        )
        .bind(entity_a)
        .bind(branch_a)
        .bind(user_a)
        .fetch_one(&pool)
        .await
        .unwrap();

        let cross_entity_custodian = sqlx::query(
            "INSERT INTO asset_custody_events(legal_entity_id,asset_id,custodian_user_id,effective_date,reason,recorded_by) VALUES($1,$2,$3,'2025-02-01','Cross entity custodian',$4)",
        )
        .bind(entity_a)
        .bind(asset_a)
        .bind(user_b)
        .bind(user_a)
        .execute(&pool)
        .await;
        assert!(cross_entity_custodian.is_err());

        let cross_entity_recorder = sqlx::query(
            "INSERT INTO asset_custody_events(legal_entity_id,asset_id,custodian_user_id,effective_date,reason,recorded_by) VALUES($1,$2,$3,'2025-02-02','Cross entity recorder',$4)",
        )
        .bind(entity_a)
        .bind(asset_a)
        .bind(user_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_recorder.is_err());

        let cross_entity_identifier = sqlx::query(
            "INSERT INTO asset_identifiers(legal_entity_id,asset_id,identifier_type,identifier_value,created_by) VALUES($1,$2,'qr','SCOPE-CROSS-IDENTIFIER',$3)",
        )
        .bind(entity_a)
        .bind(asset_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_identifier.is_err());

        let cross_entity_campaign = sqlx::query(
            "INSERT INTO inventory_campaigns(legal_entity_id,code,name,branch_id,created_by) VALUES($1,'BAD-CREATOR','Bad creator',$2,$3)",
        )
        .bind(entity_a)
        .bind(branch_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_campaign.is_err());

        let cross_entity_expected_custodian = sqlx::query(
            "INSERT INTO inventory_campaign_expected_assets(campaign_id,legal_entity_id,asset_id,expected_branch_id,expected_custodian_user_id) VALUES($1,$2,$3,$4,$5)",
        )
        .bind(campaign_a)
        .bind(entity_a)
        .bind(asset_a)
        .bind(branch_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_expected_custodian.is_err());

        let cross_entity_scanner = sqlx::query(
            "INSERT INTO inventory_scan_attempts(campaign_id,legal_entity_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,scanned_by) VALUES($1,$2,'bad-scanner','SCOPE-001',$3,'captured',$4,$5)",
        )
        .bind(campaign_a)
        .bind(entity_a)
        .bind(asset_a)
        .bind(branch_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_scanner.is_err());

        let cross_entity_observed_custodian = sqlx::query(
            "INSERT INTO inventory_scan_attempts(campaign_id,legal_entity_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,observed_custodian_user_id,scanned_by) VALUES($1,$2,'bad-custodian','SCOPE-001',$3,'captured',$4,$5,$6)",
        )
        .bind(campaign_a)
        .bind(entity_a)
        .bind(asset_a)
        .bind(branch_a)
        .bind(user_b)
        .bind(user_a)
        .execute(&pool)
        .await;
        assert!(cross_entity_observed_custodian.is_err());

        let mismatched_location = sqlx::query(
            "INSERT INTO inventory_scan_attempts(campaign_id,legal_entity_id,client_event_id,raw_identifier,asset_id,scan_status,observed_branch_id,observed_location_id,scanned_by) VALUES($1,$2,'bad-location','SCOPE-001',$3,'captured',$4,$5,$6)",
        )
        .bind(campaign_a)
        .bind(entity_a)
        .bind(asset_a)
        .bind(branch_a)
        .bind(location_b)
        .bind(user_a)
        .execute(&pool)
        .await;
        assert!(mismatched_location.is_err());

        let discrepancy: Uuid = sqlx::query_scalar(
            "INSERT INTO inventory_discrepancies(campaign_id,legal_entity_id,asset_id,discrepancy_type) VALUES($1,$2,$3,'missing') RETURNING id",
        )
        .bind(campaign_a)
        .bind(entity_a)
        .bind(asset_a)
        .fetch_one(&pool)
        .await
        .unwrap();
        let cross_entity_resolver = sqlx::query(
            "INSERT INTO inventory_discrepancy_resolutions(discrepancy_id,legal_entity_id,resolution,reason,resolved_by) VALUES($1,$2,'confirmed','Cross entity resolver',$3)",
        )
        .bind(discrepancy)
        .bind(entity_a)
        .bind(user_b)
        .execute(&pool)
        .await;
        assert!(cross_entity_resolver.is_err());
    }
}


#[cfg(test)]
mod origin_security_tests {
    use super::*;
    use axum::http::header;

    fn assert_forbidden<T>(result: Result<T, ApiError>) {
        assert!(matches!(result, Err(ApiError::Forbidden)));
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn all_inventory_mutations_reject_missing_and_untrusted_origins(pool: sqlx::PgPool) {
        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let missing = HeaderMap::new();

        assert_forbidden(
            assign_custody(
                State(state.clone()),
                missing.clone(),
                Path(Uuid::nil()),
                Json(CustodyInput {
                    legal_entity_id: Uuid::nil(),
                    custodian_user_id: None,
                    effective_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
                    reason: "Origin security test".into(),
                    evidence_reference: None,
                }),
            )
            .await,
        );
        assert_forbidden(
            create_identifier(
                State(state.clone()),
                missing.clone(),
                Path(Uuid::nil()),
                Json(IdentifierInput {
                    legal_entity_id: Uuid::nil(),
                    identifier_type: "qr".into(),
                }),
            )
            .await,
        );
        assert_forbidden(
            create_campaign(
                State(state.clone()),
                missing.clone(),
                Json(CampaignInput {
                    legal_entity_id: Uuid::nil(),
                    code: "ORIGIN".into(),
                    name: "Origin security test".into(),
                    branch_id: Uuid::nil(),
                    location_id: None,
                    category_id: None,
                }),
            )
            .await,
        );
        assert_forbidden(
            start_campaign(State(state.clone()), missing.clone(), Path(Uuid::nil())).await,
        );
        assert_forbidden(
            capture_scan(
                State(state.clone()),
                missing.clone(),
                Path(Uuid::nil()),
                Json(ScanInput {
                    client_event_id: "origin-test".into(),
                    raw_identifier: "ORIGIN-TEST".into(),
                    observed_branch_id: None,
                    observed_location_id: None,
                    observed_custodian_user_id: None,
                    note: None,
                }),
            )
            .await,
        );
        assert_forbidden(
            complete_campaign(State(state.clone()), missing.clone(), Path(Uuid::nil())).await,
        );
        assert_forbidden(
            resolve_discrepancy(
                State(state.clone()),
                missing,
                Path(Uuid::nil()),
                Json(ResolutionInput {
                    resolution: "verified".into(),
                    reason: "Origin security test".into(),
                    evidence_reference: None,
                }),
            )
            .await,
        );

        let mut untrusted = HeaderMap::new();
        untrusted.insert(header::ORIGIN, "https://attacker.example".parse().unwrap());
        assert_forbidden(
            assign_custody(
                State(state),
                untrusted,
                Path(Uuid::nil()),
                Json(CustodyInput {
                    legal_entity_id: Uuid::nil(),
                    custodian_user_id: None,
                    effective_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
                    reason: "Untrusted origin test".into(),
                    evidence_reference: None,
                }),
            )
            .await,
        );
    }
}
