use crate::{
    auth::{ensure_origin, require_permission},
    db::AppState,
    error::ApiError,
};
use axum::{
    extract::{Multipart, Path, State},
    http::HeaderMap,
    Json,
};
use calamine::{open_workbook_auto_from_rs, Reader};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use std::{collections::HashSet, io::Cursor, str::FromStr};
use uuid::Uuid;

const MAX_UPLOAD: usize = 5 * 1024 * 1024;
#[derive(Serialize)]
struct PreviewRow {
    row_number: i32,
    status: String,
    errors: Vec<String>,
    asset_tag: Option<String>,
    name: Option<String>,
}
#[derive(Serialize)]
struct PreviewResult {
    batch_id: Uuid,
    filename: String,
    total_rows: usize,
    accepted_rows: usize,
    rejected_rows: usize,
    rows: Vec<PreviewRow>,
}

fn parse_file(filename: &str, bytes: &[u8]) -> Result<Vec<Vec<String>>, ApiError> {
    if filename.to_lowercase().ends_with(".csv") {
        let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
        let mut rows = vec![reader
            .headers()
            .map_err(|_| ApiError::Validation("CSV header row is invalid".into()))?
            .iter()
            .map(str::to_owned)
            .collect()];
        for row in reader.records() {
            let record =
                row.map_err(|_| ApiError::Validation("CSV contains an invalid record".into()))?;
            rows.push(record.iter().map(str::to_owned).collect());
        }
        return Ok(rows);
    }
    if filename.to_lowercase().ends_with(".xlsx") || filename.to_lowercase().ends_with(".xls") {
        let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes))
            .map_err(|_| ApiError::Validation("Excel workbook could not be opened".into()))?;
        let range = workbook
            .worksheet_range_at(0)
            .ok_or_else(|| ApiError::Validation("Excel workbook has no worksheet".into()))?
            .map_err(|_| ApiError::Validation("Excel worksheet is invalid".into()))?;
        return Ok(range
            .rows()
            .map(|r| r.iter().map(ToString::to_string).collect())
            .collect());
    }
    Err(ApiError::Validation(
        "upload a .csv, .xlsx or .xls file".into(),
    ))
}
fn field<'a>(row: &'a [String], headers: &[String], name: &str) -> &'a str {
    headers
        .iter()
        .position(|h| h.trim().eq_ignore_ascii_case(name))
        .and_then(|i| row.get(i))
        .map(|s| s.trim())
        .unwrap_or("")
}
pub async fn preview_assets(
    State(s): State<AppState>,
    h: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<PreviewResult>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("imports:write")).await?;
    let mut entity_id = None;
    let mut filename = String::new();
    let mut bytes = Vec::new();
    while let Some(f) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::Validation("invalid multipart upload".into()))?
    {
        match f.name().unwrap_or("").to_string().as_str() {
            "legal_entity_id" => {
                entity_id = Some(
                    f.text()
                        .await
                        .map_err(|_| ApiError::Validation("legal_entity_id is invalid".into()))?
                        .parse::<Uuid>()
                        .map_err(|_| ApiError::Validation("legal_entity_id is invalid".into()))?,
                );
            }
            "file" => {
                filename = f.file_name().unwrap_or("assets.csv").to_string();
                bytes = f
                    .bytes()
                    .await
                    .map_err(|_| ApiError::Validation("file upload failed".into()))?
                    .to_vec();
            }
            _ => {}
        }
    }
    if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
        return Err(ApiError::Validation("file is empty or exceeds 5 MB".into()));
    }
    let entity_id =
        entity_id.ok_or_else(|| ApiError::Validation("legal_entity_id is required".into()))?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(entity_id)
    .fetch_one(&s.pool)
    .await?;
    if !allowed {
        return Err(ApiError::Forbidden);
    }
    let grid = parse_file(&filename, &bytes)?;
    if grid.len() < 2 {
        return Err(ApiError::Validation(
            "file must contain a header and at least one data row".into(),
        ));
    }
    let headers = &grid[0];
    for required in [
        "asset_tag",
        "name",
        "category_code",
        "branch_code",
        "acquisition_date",
        "in_service_date",
        "acquisition_cost",
        "residual_value",
        "useful_life_months",
    ] {
        if !headers
            .iter()
            .any(|h| h.trim().eq_ignore_ascii_case(required))
        {
            return Err(ApiError::Validation(format!(
                "missing required column: {required}"
            )));
        }
    }
    let mut seen_tags = HashSet::new();
    let mut seen_serials = HashSet::new();
    let mut staged = Vec::new();
    let mut preview = Vec::new();
    for (idx, row) in grid.iter().enumerate().skip(1) {
        let row_no = idx as i32 + 1;
        let tag = field(row, headers, "asset_tag").to_uppercase();
        let name = field(row, headers, "name").to_string();
        let serial = field(row, headers, "serial_number").to_string();
        let mut errors = Vec::new();
        if tag.is_empty() {
            errors.push("asset_tag is required".into())
        }
        if name.is_empty() {
            errors.push("name is required".into())
        }
        if !seen_tags.insert(tag.clone()) {
            errors.push("duplicate asset_tag in this file".into())
        }
        if !serial.is_empty() && !seen_serials.insert(serial.clone()) {
            errors.push("duplicate serial_number in this file".into())
        }
        let category_code = field(row, headers, "category_code").to_uppercase();
        let branch_code = field(row, headers, "branch_code").to_uppercase();
        let category: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM asset_categories WHERE legal_entity_id=$1 AND code=$2",
        )
        .bind(entity_id)
        .bind(&category_code)
        .fetch_optional(&s.pool)
        .await?;
        let branch: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM branches WHERE legal_entity_id=$1 AND code=$2")
                .bind(entity_id)
                .bind(&branch_code)
                .fetch_optional(&s.pool)
                .await?;
        if category.is_none() {
            errors.push("category_code does not exist for this legal entity".into())
        }
        if branch.is_none() {
            errors.push("branch_code does not exist for this legal entity".into())
        }
        let acquisition =
            NaiveDate::parse_from_str(field(row, headers, "acquisition_date"), "%Y-%m-%d");
        let in_service =
            NaiveDate::parse_from_str(field(row, headers, "in_service_date"), "%Y-%m-%d");
        if acquisition.is_err() {
            errors.push("acquisition_date must use YYYY-MM-DD".into())
        }
        if in_service.is_err() {
            errors.push("in_service_date must use YYYY-MM-DD".into())
        }
        if let (Ok(a), Ok(b)) = (acquisition, in_service) {
            if a > b {
                errors.push("in_service_date cannot precede acquisition_date".into())
            }
        }
        let cost = Decimal::from_str(field(row, headers, "acquisition_cost"));
        let residual = Decimal::from_str(field(row, headers, "residual_value"));
        if cost.as_ref().map_or(true, |v| *v <= Decimal::ZERO) {
            errors.push("acquisition_cost must be greater than zero".into())
        }
        if residual.as_ref().map_or(true, |v| *v < Decimal::ZERO) {
            errors.push("residual_value must be zero or greater".into())
        }
        if let (Ok(c), Ok(r)) = (&cost, &residual) {
            if r > c {
                errors.push("residual_value cannot exceed acquisition_cost".into())
            }
        }
        let life = field(row, headers, "useful_life_months").parse::<i32>();
        if life.as_ref().map_or(true, |v| *v <= 0) {
            errors.push("useful_life_months must be positive".into())
        }
        let duplicate:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM assets WHERE legal_entity_id=$1 AND (asset_tag=$2 OR ($3<>'' AND serial_number=$3)))").bind(entity_id).bind(&tag).bind(&serial).fetch_one(&s.pool).await?;
        if duplicate {
            errors.push("asset_tag or serial_number already exists".into())
        }
        let payload = json!({"asset_tag":tag,"name":name,"serial_number":serial,"category_id":category,"branch_id":branch,"acquisition_date":field(row,headers,"acquisition_date"),"in_service_date":field(row,headers,"in_service_date"),"acquisition_cost":field(row,headers,"acquisition_cost"),"residual_value":field(row,headers,"residual_value"),"useful_life_months":field(row,headers,"useful_life_months"),"description":field(row,headers,"description")});
        let status = if errors.is_empty() {
            "accepted"
        } else {
            "rejected"
        };
        staged.push((row_no, payload, json!(errors), status.to_string()));
        preview.push(PreviewRow {
            row_number: row_no,
            status: status.into(),
            errors,
            asset_tag: Some(tag),
            name: Some(name),
        });
    }
    let mut tx = s.pool.begin().await?;
    let batch_id:Uuid=sqlx::query_scalar("INSERT INTO asset_import_batches(legal_entity_id,uploaded_by,filename,total_rows) VALUES($1,$2,$3,$4) RETURNING id").bind(entity_id).bind(actor.id).bind(&filename).bind(staged.len() as i32).fetch_one(&mut *tx).await?;
    for (row, payload, errors, status) in staged {
        sqlx::query("INSERT INTO asset_import_rows(batch_id,row_number,payload,errors,status) VALUES($1,$2,$3,$4,$5)").bind(batch_id).bind(row).bind(payload).bind(errors).bind(status).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let accepted = preview.iter().filter(|r| r.status == "accepted").count();
    let rejected = preview.len() - accepted;
    Ok(Json(PreviewResult {
        batch_id,
        filename,
        total_rows: preview.len(),
        accepted_rows: accepted,
        rejected_rows: rejected,
        rows: preview,
    }))
}
#[derive(Serialize)]
struct ImportSummary {
    batch_id: Uuid,
    status: String,
    created_count: i32,
    skipped_count: i32,
    rejected_count: i32,
}
pub async fn confirm_assets(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<ImportSummary>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let actor = require_permission(&s, &h, Some("imports:write")).await?;
    let mut tx = s.pool.begin().await?;
    let batch=sqlx::query("SELECT legal_entity_id,status,created_count,skipped_count,rejected_count FROM asset_import_batches WHERE id=$1 AND uploaded_by=$2 FOR UPDATE").bind(id).bind(actor.id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    let entity: Uuid = batch.get("legal_entity_id");
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$1 AND legal_entity_id=$2)",
    )
    .bind(actor.id)
    .bind(entity)
    .fetch_one(&mut *tx)
    .await?;
    if !allowed {
        return Err(ApiError::Forbidden);
    }
    let status: String = batch.get("status");
    if status == "completed" {
        return Ok(Json(ImportSummary {
            batch_id: id,
            status,
            created_count: batch.get("created_count"),
            skipped_count: batch.get("skipped_count"),
            rejected_count: batch.get("rejected_count"),
        }));
    }
    if status != "previewed" {
        return Err(ApiError::Validation(
            "import batch is not available for confirmation".into(),
        ));
    }
    let rows=sqlx::query("SELECT id,payload FROM asset_import_rows WHERE batch_id=$1 AND status='accepted' ORDER BY row_number FOR UPDATE").bind(id).fetch_all(&mut *tx).await?;
    let mut created = 0;
    let mut skipped = 0;
    for row in rows {
        let row_id: Uuid = row.get("id");
        let p: Value = row.get("payload");
        let result=sqlx::query("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,description,serial_number,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,$4,$5,$6,NULLIF($7,''),$8::date,$9::date,$10::numeric,$11::numeric,$12,$13) ON CONFLICT DO NOTHING")
   .bind(entity).bind(p["category_id"].as_str().and_then(|v|v.parse::<Uuid>().ok()).ok_or(ApiError::Internal)?).bind(p["branch_id"].as_str().and_then(|v|v.parse::<Uuid>().ok()).ok_or(ApiError::Internal)?)
   .bind(p["asset_tag"].as_str().unwrap_or("")).bind(p["name"].as_str().unwrap_or("")).bind(p["description"].as_str().unwrap_or("")).bind(p["serial_number"].as_str().unwrap_or(""))
   .bind(p["acquisition_date"].as_str().unwrap_or("")).bind(p["in_service_date"].as_str().unwrap_or("")).bind(Decimal::from_str(p["acquisition_cost"].as_str().unwrap_or("")).map_err(|_|ApiError::Internal)?).bind(Decimal::from_str(p["residual_value"].as_str().unwrap_or("")).map_err(|_|ApiError::Internal)?)
   .bind(p["useful_life_months"].as_str().and_then(|v|v.parse::<i32>().ok()).ok_or(ApiError::Internal)?).bind(actor.id).execute(&mut *tx).await?;
        if result.rows_affected() == 1 {
            created += 1;
            sqlx::query("UPDATE asset_import_rows SET status='created' WHERE id=$1")
                .bind(row_id)
                .execute(&mut *tx)
                .await?;
        } else {
            skipped += 1;
            sqlx::query("UPDATE asset_import_rows SET status='skipped' WHERE id=$1")
                .bind(row_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    let rejected: i32 = sqlx::query_scalar(
        "SELECT COUNT(*)::int FROM asset_import_rows WHERE batch_id=$1 AND status='rejected'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE asset_import_batches SET status='completed',created_count=$2,skipped_count=$3,rejected_count=$4,completed_at=NOW() WHERE id=$1").bind(id).bind(created).bind(skipped).bind(rejected).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(ImportSummary {
        batch_id: id,
        status: "completed".into(),
        created_count: created,
        skipped_count: skipped,
        rejected_count: rejected,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_csv_headers_and_rows() {
        let bytes = b"asset_tag,name\nFA-1,Generator\n";
        let rows = parse_file("opening.csv", bytes).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "FA-1");
    }
    #[test]
    fn rejects_unsupported_import_extension() {
        assert!(parse_file("opening.txt", b"a\nb").is_err());
    }
    #[test]
    fn retains_short_csv_rows_for_field_level_validation() {
        let bytes = b"asset_tag,name\nFA-1\n";
        let rows = parse_file("opening.csv", bytes).unwrap();
        assert_eq!(rows[1].len(), 1);
    }
}
