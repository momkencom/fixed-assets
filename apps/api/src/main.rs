mod accounting;
mod assets;
mod auth;
mod config;
mod db;
mod error;
mod gl;
mod imports;
mod inventory;
mod lifecycle;
pub mod opening_balances;
mod organization;
mod users;
use axum::{
    extract::DefaultBodyLimit,
    routing::{get, post},
    Router,
};
use config::Config;
use tower_http::{cors::CorsLayer, trace::TraceLayer};
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();
    let config = Config::from_env()?;
    let state = db::connect(&config).await?;
    let app = Router::new()
        .route(
            "/health",
            get(|| async { axum::Json(serde_json::json!({"status":"ok"})) }),
        )
        .route("/api/auth/login", post(auth::login))
        .route(
            "/api/accounting/books",
            get(accounting::list_books).post(accounting::create_book),
        )
        .route(
            "/api/accounting/books/{id}/policies",
            get(accounting::list_policies).post(accounting::create_policy),
        )
        .route(
            "/api/accounting/books/{id}/assets",
            post(accounting::assign_asset),
        )
        .route(
            "/api/depreciation/runs/preview",
            post(accounting::preview_run),
        )
        .route(
            "/api/depreciation/runs/{id}/post",
            post(accounting::post_run),
        )
        .route(
            "/api/assets",
            get(assets::list_assets).post(assets::create_asset),
        )
        .route("/api/assets/{id}", axum::routing::put(assets::update_asset))
        .route(
            "/api/assets/{id}/lifecycle-events",
            get(lifecycle::list_asset_events).post(lifecycle::create_event),
        )
        .route(
            "/api/assets/{id}/custody",
            get(inventory::list_custody).post(inventory::assign_custody),
        )
        .route(
            "/api/assets/{id}/identifiers",
            get(inventory::list_identifiers).post(inventory::create_identifier),
        )
        .route("/api/inventory-campaigns", post(inventory::create_campaign))
        .route(
            "/api/inventory-campaigns/{id}",
            get(inventory::get_campaign),
        )
        .route(
            "/api/inventory-campaigns/{id}/start",
            post(inventory::start_campaign),
        )
        .route(
            "/api/inventory-campaigns/{id}/scans",
            get(inventory::list_scans).post(inventory::capture_scan),
        )
        .route(
            "/api/inventory-campaigns/{id}/complete",
            post(inventory::complete_campaign),
        )
        .route(
            "/api/inventory-campaigns/{id}/discrepancies",
            get(inventory::list_discrepancies),
        )
        .route(
            "/api/inventory-discrepancies/{id}/resolve",
            post(inventory::resolve_discrepancy),
        )
        .route(
            "/api/gl/accounts",
            get(gl::list_accounts).post(gl::create_account),
        )
        .route(
            "/api/gl/mappings",
            get(gl::list_mappings).post(gl::create_mapping),
        )
        .route("/api/gl/journals/preview", post(gl::preview_journal))
        .route("/api/gl/journals/{id}", get(gl::get_journal))
        .route("/api/gl/journals/{id}/export", post(gl::export_journal))
        .route("/api/gl/balances/import", post(gl::import_gl_balances))
        .route("/api/gl/reconciliation", post(gl::reconcile_gl))
        .route(
            "/api/gl/reconciliation/opening-aware",
            post(opening_balances::reconcile_opening_aware),
        )
        .route(
            "/api/gl/opening-balances",
            post(opening_balances::create_opening_balance_import),
        )
        .route(
            "/api/gl/balances/import/closing",
            post(opening_balances::import_closing_trial_balance),
        )
        .route(
            "/api/gl/opening-balances/{id}/approve",
            post(opening_balances::approve_opening_balance_import),
        )
        .route(
            "/api/gl/opening-balances/{id}/conflicts",
            get(opening_balances::list_opening_balance_evidence_conflicts)
                .post(opening_balances::create_opening_balance_evidence_conflict),
        )
        .route(
            "/api/gl/opening-balances/conflicts/{conflict_id}/resolve",
            post(opening_balances::resolve_opening_balance_evidence_conflict),
        )
        .route("/api/reports/{report_type}", get(gl::run_report))
        .route("/api/audit-events", get(gl::list_audit_events))
        .route(
            "/api/lifecycle-events/{id}/post",
            post(lifecycle::post_event),
        )
        .route(
            "/api/asset-categories",
            get(assets::list_categories).post(assets::create_category),
        )
        .route("/api/imports/assets/preview", post(imports::preview_assets))
        .route(
            "/api/imports/assets/{id}/confirm",
            post(imports::confirm_assets),
        )
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route(
            "/api/admin/users",
            post(users::create_user).get(users::list_users),
        )
        .route(
            "/api/admin/legal-entities",
            post(organization::create_legal_entity).get(organization::list_legal_entities),
        )
        .route(
            "/api/admin/branches",
            post(organization::create_branch).get(organization::list_branches),
        )
        .route(
            "/api/admin/accounting-periods",
            post(organization::create_period).get(organization::list_periods),
        )
        .route(
            "/api/admin/accounting-periods/{id}/close",
            post(organization::close_period),
        )
        .layer(DefaultBodyLimit::max(5 * 1024 * 1024))
        .with_state(state)
        .layer(
            CorsLayer::new()
                .allow_origin(config.web_origin.parse::<http::HeaderValue>()?)
                .allow_credentials(true)
                .allow_methods([
                    http::Method::GET,
                    http::Method::POST,
                    http::Method::PUT,
                    http::Method::OPTIONS,
                ])
                .allow_headers([http::header::CONTENT_TYPE]),
        )
        .layer(TraceLayer::new_for_http());
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port)).await?;
    tracing::info!(port = config.port, "fixed-assets API listening");
    axum::serve(listener, app).await?;
    Ok(())
}
