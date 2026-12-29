use crate::{auth::{ensure_origin, require_permission}, db::AppState, error::ApiError};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::str::FromStr;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct CategoryInput {
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub default_useful_life_months: i32,
}
#[derive(Serialize, FromRow)]
pub struct Category {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub code: String,
    pub name: String,
    pub default_useful_life_months: i32,
}

pub async fn list_categories(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<EntityQuery>,
) -> Result<Json<Vec<Category>>, ApiError> {
    let u = require_permission(&s, &h, Some("assets:read")).await?;
    let rows=sqlx::query_as::<_,Category>("SELECT c.id,c.legal_entity_id,c.code,c.name,c.default_useful_life_months FROM asset_categories c JOIN user_legal_entities a ON a.legal_entity_id=c.legal_entity_id WHERE a.user_id=$1 AND ($2::uuid IS NULL OR c.legal_entity_id=$2) ORDER BY c.code LIMIT 500")
 .bind(u.id).bind(q.legal_entity_id).fetch_all(&s.pool).await?;
    Ok(Json(rows))
}
pub async fn create_category(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<CategoryInput>,
) -> Result<Json<Category>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("assets:write")).await?;
    let code = i.code.trim().to_uppercase();
    let name = i.name.trim();
    if code.is_empty()
        || code.len() > 30
        || name.is_empty()
        || name.len() > 200
        || i.default_useful_life_months <= 0
    {
        return Err(ApiError::Validation(
            "category code, name and positive useful life are required".into(),
        ));
    }
    let row=sqlx::query_as::<_,Category>("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) SELECT $1,$2,$3,$4 WHERE EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$5 AND legal_entity_id=$1) RETURNING id,legal_entity_id,code,name,default_useful_life_months")
 .bind(i.legal_entity_id).bind(code).bind(name).bind(i.default_useful_life_months).bind(u.id).fetch_optional(&s.pool).await?.ok_or(ApiError::Forbidden)?;
    Ok(Json(row))
}
#[derive(Deserialize)]
pub struct EntityQuery {
    pub legal_entity_id: Option<Uuid>,
}
#[derive(Deserialize)]
pub struct AssetInput {
    pub legal_entity_id: Uuid,
    pub category_id: Uuid,
    pub branch_id: Uuid,
    pub location_id: Option<Uuid>,
    pub asset_tag: String,
    pub name: String,
    pub description: Option<String>,
    pub serial_number: Option<String>,
    pub acquisition_date: NaiveDate,
    pub in_service_date: NaiveDate,
    pub acquisition_cost: String,
    pub residual_value: String,
    pub useful_life_months: i32,
    pub status: Option<String>,
}
#[derive(Serialize, FromRow)]
pub struct Asset {
    pub id: Uuid,
    pub legal_entity_id: Uuid,
    pub category_id: Uuid,
    pub category_code: String,
    pub branch_id: Uuid,
    pub location_id: Option<Uuid>,
    pub asset_tag: String,
    pub name: String,
    pub description: String,
    pub serial_number: Option<String>,
    pub acquisition_date: NaiveDate,
    pub in_service_date: NaiveDate,
    pub acquisition_cost: Decimal,
    pub residual_value: Decimal,
    pub useful_life_months: i32,
    pub status: String,
}
fn validate(i: &AssetInput) -> Result<(String, String, Decimal, Decimal, String), ApiError> {
    let tag = i.asset_tag.trim().to_uppercase();
    let name = i.name.trim().to_string();
    let cost = Decimal::from_str(i.acquisition_cost.trim())
        .map_err(|_| ApiError::Validation("acquisition_cost must be a decimal amount".into()))?;
    let residual = Decimal::from_str(i.residual_value.trim())
        .map_err(|_| ApiError::Validation("residual_value must be a decimal amount".into()))?;
    let status = i.status.as_deref().unwrap_or("active").to_string();
    if tag.is_empty()
        || tag.len() > 80
        || name.is_empty()
        || name.len() > 200
        || cost <= Decimal::ZERO
        || residual < Decimal::ZERO
        || residual > cost
        || i.useful_life_months <= 0
        || i.acquisition_date > i.in_service_date
        || !["active", "in_storage", "retired"].contains(&status.as_str())
    {
        return Err(ApiError::Validation(
            "invalid asset tag, name, dates, status, useful life or monetary values".into(),
        ));
    }
    Ok((tag, name, cost, residual, status))
}
const SELECT_ASSET:&str="SELECT a.id,a.legal_entity_id,a.category_id,c.code AS category_code,a.branch_id,a.location_id,a.asset_tag,a.name,a.description,a.serial_number,a.acquisition_date,a.in_service_date,a.acquisition_cost,a.residual_value,a.useful_life_months,a.status FROM assets a JOIN asset_categories c ON c.id=a.category_id";
pub async fn create_asset(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(i): Json<AssetInput>,
) -> Result<Json<Asset>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("assets:write")).await?;
    let (tag, name, cost, residual, status) = validate(&i)?;
    let inserted=sqlx::query_scalar::<_,Uuid>("INSERT INTO assets(legal_entity_id,category_id,branch_id,location_id,asset_tag,name,description,serial_number,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,status,created_by) SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15 WHERE EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$15 AND legal_entity_id=$1) AND EXISTS(SELECT 1 FROM branches WHERE id=$3 AND legal_entity_id=$1) AND EXISTS(SELECT 1 FROM asset_categories WHERE id=$2 AND legal_entity_id=$1) AND ($4::uuid IS NULL OR EXISTS(SELECT 1 FROM locations WHERE id=$4 AND branch_id=$3)) RETURNING id")
 .bind(i.legal_entity_id).bind(i.category_id).bind(i.branch_id).bind(i.location_id).bind(&tag).bind(&name).bind(i.description.as_deref().unwrap_or("")).bind(i.serial_number.as_deref().map(str::trim).filter(|x|!x.is_empty())).bind(i.acquisition_date).bind(i.in_service_date).bind(cost).bind(residual).bind(i.useful_life_months).bind(status).bind(u.id).fetch_optional(&s.pool).await.map_err(map_asset_write_error)?.ok_or(ApiError::Forbidden)?;
    fetch_one(&s, inserted).await.map(Json)
}
pub async fn update_asset(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
    Json(i): Json<AssetInput>,
) -> Result<Json<Asset>, ApiError> {
    ensure_origin(&h, &s.web_origin)?;
    let u = require_permission(&s, &h, Some("assets:write")).await?;
    let (tag, name, cost, residual, status) = validate(&i)?;
    let updated=sqlx::query_scalar::<_,Uuid>("UPDATE assets a SET category_id=$3,branch_id=$4,location_id=$5,asset_tag=$6,name=$7,description=$8,serial_number=$9,acquisition_date=$10,in_service_date=$11,acquisition_cost=$12,residual_value=$13,useful_life_months=$14,status=$15,updated_at=NOW() WHERE a.id=$1 AND a.legal_entity_id=$2 AND EXISTS(SELECT 1 FROM user_legal_entities WHERE user_id=$16 AND legal_entity_id=$2) AND EXISTS(SELECT 1 FROM branches b WHERE b.id=$4 AND b.legal_entity_id=$2) AND EXISTS(SELECT 1 FROM asset_categories c WHERE c.id=$3 AND c.legal_entity_id=$2) AND ($5::uuid IS NULL OR EXISTS(SELECT 1 FROM locations l WHERE l.id=$5 AND l.branch_id=$4)) RETURNING a.id")
 .bind(id).bind(i.legal_entity_id).bind(i.category_id).bind(i.branch_id).bind(i.location_id).bind(tag).bind(name).bind(i.description.as_deref().unwrap_or("")).bind(i.serial_number.as_deref().map(str::trim).filter(|x|!x.is_empty())).bind(i.acquisition_date).bind(i.in_service_date).bind(cost).bind(residual).bind(i.useful_life_months).bind(status).bind(u.id).fetch_optional(&s.pool).await.map_err(map_asset_write_error)?.ok_or(ApiError::NotFound)?;
    fetch_one(&s, updated).await.map(Json)
}
fn map_asset_write_error(error: sqlx::Error) -> ApiError {
    match error {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => {
            ApiError::Validation("asset tag or serial number already exists".into())
        }
        other => ApiError::Database(other),
    }
}
async fn fetch_one(s: &AppState, id: Uuid) -> Result<Asset, ApiError> {
    Ok(
        sqlx::query_as::<_, Asset>(&format!("{SELECT_ASSET} WHERE a.id=$1"))
            .bind(id)
            .fetch_one(&s.pool)
            .await?,
    )
}
#[derive(Deserialize)]
pub struct ListQuery {
    pub legal_entity_id: Option<Uuid>,
    pub search: Option<String>,
    pub category_id: Option<Uuid>,
    pub branch_id: Option<Uuid>,
    pub status: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}
#[derive(Serialize)]
pub struct AssetPage {
    pub items: Vec<Asset>,
    pub page: i64,
    pub page_size: i64,
    pub total: i64,
}
pub async fn list_assets(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Json<AssetPage>, ApiError> {
    let u = require_permission(&s, &h, Some("assets:read")).await?;
    let page = q.page.unwrap_or(1).max(1);
    let size = q.page_size.unwrap_or(25).clamp(1, 100);
    let offset = (page - 1) * size;
    let search = q
        .search
        .as_deref()
        .map(|x| format!("%{}%", x.trim()))
        .filter(|x| x != "%%");
    let where_sql=" WHERE EXISTS(SELECT 1 FROM user_legal_entities x WHERE x.user_id=$1 AND x.legal_entity_id=a.legal_entity_id) AND ($2::uuid IS NULL OR a.legal_entity_id=$2) AND ($3::uuid IS NULL OR a.category_id=$3) AND ($4::uuid IS NULL OR a.branch_id=$4) AND ($5::text IS NULL OR a.status=$5) AND ($6::text IS NULL OR a.asset_tag ILIKE $6 OR a.name ILIKE $6 OR COALESCE(a.serial_number,'') ILIKE $6 OR c.name ILIKE $6 OR c.code ILIKE $6)";
    let count = sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(*) FROM assets a JOIN asset_categories c ON c.id=a.category_id{where_sql}"
    ))
    .bind(u.id)
    .bind(q.legal_entity_id)
    .bind(q.category_id)
    .bind(q.branch_id)
    .bind(q.status.as_deref())
    .bind(search.as_deref())
    .fetch_one(&s.pool)
    .await?;
    let items = sqlx::query_as::<_, Asset>(&format!(
        "{SELECT_ASSET}{where_sql} ORDER BY a.created_at DESC,a.id DESC LIMIT $7 OFFSET $8"
    ))
    .bind(u.id)
    .bind(q.legal_entity_id)
    .bind(q.category_id)
    .bind(q.branch_id)
    .bind(q.status.as_deref())
    .bind(search.as_deref())
    .bind(size)
    .bind(offset)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(AssetPage {
        items,
        page,
        page_size: size,
        total: count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> AssetInput {
        AssetInput {
            legal_entity_id: Uuid::nil(),
            category_id: Uuid::nil(),
            branch_id: Uuid::nil(),
            location_id: None,
            asset_tag: " FA-001 ".into(),
            name: " Laptop ".into(),
            description: None,
            serial_number: None,
            acquisition_date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            in_service_date: NaiveDate::from_ymd_opt(2025, 1, 2).unwrap(),
            acquisition_cost: "1200.1250".into(),
            residual_value: "100.1250".into(),
            useful_life_months: 48,
            status: None,
        }
    }
    #[test]
    fn validates_decimal_asset_values_without_float_rounding() {
        let (vtag, vname, cost, residual, status) = validate(&sample()).unwrap();
        assert_eq!(vtag, "FA-001");
        assert_eq!(vname, "Laptop");
        assert_eq!(cost, Decimal::from_str("1200.1250").unwrap());
        assert_eq!(residual, Decimal::from_str("100.1250").unwrap());
        assert_eq!(status, "active");
    }
    #[tokio::test]
    async fn asset_mutations_reject_missing_and_untrusted_origins_before_auth_or_database_access() {
        use axum::extract::Path;
        use axum::Json;
        use sqlx::postgres::PgPoolOptions;

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1/unused")
            .unwrap();
        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };

        for origin in [None, Some("https://evil.example")] {
            let mut headers = HeaderMap::new();
            if let Some(origin) = origin {
                headers.insert(header::ORIGIN, origin.parse().unwrap());
            }

            let category = create_category(
                State(state.clone()),
                headers.clone(),
                Json(CategoryInput {
                    legal_entity_id: Uuid::new_v4(),
                    code: "IT".into(),
                    name: "IT Equipment".into(),
                    default_useful_life_months: 48,
                }),
            )
            .await;
            assert!(matches!(category, Err(ApiError::Forbidden)));

            let asset = create_asset(
                State(state.clone()),
                headers.clone(),
                Json(sample()),
            )
            .await;
            assert!(matches!(asset, Err(ApiError::Forbidden)));

            let updated = update_asset(
                State(state.clone()),
                headers,
                Path(Uuid::new_v4()),
                Json(sample()),
            )
            .await;
            assert!(matches!(updated, Err(ApiError::Forbidden)));
        }
    }

    #[test]
    fn rejects_residual_value_greater_than_cost() {
        let mut input = sample();
        input.residual_value = "1200.13".into();
        assert!(validate(&input).is_err());
    }
    #[test]
    fn rejects_in_service_date_before_acquisition() {
        let mut input = sample();
        input.in_service_date = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
        assert!(validate(&input).is_err());
    }
    #[test]
    fn rejects_non_positive_useful_life() {
        let mut input = sample();
        input.useful_life_months = 0;
        assert!(validate(&input).is_err());
    }
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use axum::{
        extract::Query,
        http::{header, HeaderMap},
    };
    use chrono::Utc;
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;
    #[sqlx::test(migrations = "./migrations")]
    async fn asset_register_never_leaks_assets_across_legal_entities(pool: PgPool) {
        let user:Uuid=sqlx::query_scalar("INSERT INTO users(username,password_hash) VALUES('asset_scope_test','unused') RETURNING id").fetch_one(&pool).await.unwrap();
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
        let entity1: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('SCOPE1','Scope One') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let entity2: Uuid = sqlx::query_scalar(
            "INSERT INTO legal_entities(code,name) VALUES('SCOPE2','Scope Two') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_legal_entities(user_id,legal_entity_id) VALUES($1,$2)")
            .bind(user)
            .bind(entity1)
            .execute(&pool)
            .await
            .unwrap();
        let branch1:Uuid=sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id").bind(entity1).fetch_one(&pool).await.unwrap();
        let branch2:Uuid=sqlx::query_scalar("INSERT INTO branches(legal_entity_id,code,name) VALUES($1,'HQ','Head Office') RETURNING id").bind(entity2).fetch_one(&pool).await.unwrap();
        let cat1:Uuid=sqlx::query_scalar("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Equipment',48) RETURNING id").bind(entity1).fetch_one(&pool).await.unwrap();
        let cat2:Uuid=sqlx::query_scalar("INSERT INTO asset_categories(legal_entity_id,code,name,default_useful_life_months) VALUES($1,'IT','IT Equipment',48) RETURNING id").bind(entity2).fetch_one(&pool).await.unwrap();
        for (entity, branch, category, tag) in [
            (entity1, branch1, cat1, "OWN-1"),
            (entity2, branch2, cat2, "OTHER-1"),
        ] {
            sqlx::query("INSERT INTO assets(legal_entity_id,category_id,branch_id,asset_tag,name,acquisition_date,in_service_date,acquisition_cost,residual_value,useful_life_months,created_by) VALUES($1,$2,$3,$4,'Laptop','2025-01-01','2025-01-01',1000,0,48,$5)")
    .bind(entity).bind(category).bind(branch).bind(tag).bind(user).execute(&pool).await.unwrap();
        }
        let token = "asset-scope-session";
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
        let state = AppState {
            pool,
            cookie_secure: false,
            web_origin: "https://app.example".into(),
        };
        let result = list_assets(
            State(state),
            headers,
            Query(ListQuery {
                legal_entity_id: None,
                search: None,
                category_id: None,
                branch_id: None,
                status: None,
                page: None,
                page_size: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(result.0.total, 1);
        assert_eq!(result.0.items[0].asset_tag, "OWN-1");
    }
}
