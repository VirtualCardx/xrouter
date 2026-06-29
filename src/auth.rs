/// 鉴权中间件 — 校验管理后台令牌
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// 从 Authorization 头提取 Bearer token
pub fn extract_bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_string())
}

/// 管理后台鉴权中间件
pub async fn admin_auth_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> AppResult<Response> {
    let token = extract_bearer(req.headers()).unwrap_or_default();
    if token.is_empty() || token != state.config.admin_token {
        return Err(AppError::Forbidden("invalid admin token".into()));
    }
    Ok(next.run(req).await)
}
