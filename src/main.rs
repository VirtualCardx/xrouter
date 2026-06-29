/// xrouter — 开源 AI API 网关
mod admin;
mod auth;
mod config;
mod db;
mod error;
mod models;
mod proxy;
mod state;
mod ui;

use std::time::Duration;

use axum::routing::{any, get, post, put};
use axum::Router;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::info;

use crate::config::Config;
use crate::state::AppState;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 初始化日志
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "xrouter=info,tower_http=info".into()),
        )
        .init();

    // 加载配置
    let mut config = Config::from_env();
    config.ensure_admin_token();

    info!("xrouter starting...");
    info!("  listen:        {}", config.addr);
    info!("  database:      {}", config.database_url);
    info!("  max_retries:   {}", config.max_retries);
    info!("  patch_thought_signature: {}", config.patch_thought_signature);
    info!("  disable_thinking: {}", config.disable_thinking);
    info!("  upstream_timeout: {}s", config.upstream_timeout_secs);

    // 初始化数据库
    let db_pool = init_db(&config.database_url).await?;
    db::run_migrations(&db_pool).await?;

    // 构建 HTTP 客户端
    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(config.upstream_timeout_secs))
        .pool_idle_timeout(Duration::from_secs(90))
        .build()?;

    let state = AppState {
        db: db_pool,
        http: http_client,
        config: config.clone(),
    };

    let app = build_router(state.clone());

    let listener = tokio::net::TcpListener::bind(&config.addr).await?;
    info!("xrouter listening on http://{}", config.addr);
    info!("  admin panel:  http://{}/", config.addr);
    info!("  admin token:  {}", config.admin_token);
    info!("  proxy (OpenAI compat): http://{}/v1/chat/completions", config.addr);
    info!("  proxy (Gemini native): http://{}/v1beta/models", config.addr);

    axum::serve(listener, app).await?;
    Ok(())
}

/// 初始化 SQLite 连接池
async fn init_db(database_url: &str) -> anyhow::Result<SqlitePool> {
    let options: SqliteConnectOptions = database_url.parse()?;
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;
    Ok(pool)
}

/// 组装路由
fn build_router(state: AppState) -> Router {
    // 管理后台路由（需 admin_token 鉴权）
    let admin_routes = Router::new()
        .route("/groups", post(admin::create_group).get(admin::list_groups))
        .route("/groups/:id", put(admin::update_group).delete(admin::delete_group))
        .route("/upstreams", post(admin::create_upstream).get(admin::list_upstreams))
        .route(
            "/upstreams/:id",
            put(admin::update_upstream).delete(admin::delete_upstream),
        )
        .route("/keys", post(admin::create_api_key).get(admin::list_api_keys))
        .route(
            "/keys/:id",
            put(admin::update_api_key).delete(admin::delete_api_key),
        )
        .route("/stats", get(admin::get_stats))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ));

    Router::new()
        // 内置管理面板
        .route("/", get(ui::index_html))
        .route("/ui", get(ui::index_html))
        // 健康检查
        .route("/health", get(proxy::health))
        // 管理后台 API
        .nest("/admin", admin_routes)
        // OpenAI 兼容入口 /v1/*（标准路径）
        .route("/v1/*path", any(proxy::proxy_openai))
        // Gemini 原生入口 /v1beta/*
        .route("/v1beta/*path", any(proxy::proxy_gemini))
        // 兼容入口：OpenAI 标准端点（不带 /v1 前缀）
        // 某些客户端 Base URL 配成 http://host:port 时会直接请求 /chat/completions
        .route("/chat/completions", any(proxy::proxy_openai_compat))
        .route("/completions", any(proxy::proxy_openai_compat))
        .route("/embeddings", any(proxy::proxy_openai_compat))
        .route("/models", any(proxy::proxy_openai_compat))
        .route("/images/generations", any(proxy::proxy_openai_compat))
        // 兜底：未匹配路由时返回 JSON 错误而非空 404
        .fallback(proxy::fallback_handler)
        .layer(CorsLayer::very_permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
