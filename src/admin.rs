/// 管理后台 API — 分组/上游/密钥/统计的 CRUD
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::state::AppState;

fn normalize_provider(provider: Option<&str>) -> AppResult<&'static str> {
    match provider
        .unwrap_or("gemini")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "gemini" => Ok("gemini"),
        "zai" | "z.ai" | "glm" => Ok("zai"),
        other => Err(AppError::BadRequest(format!(
            "unsupported provider: {other}"
        ))),
    }
}

fn default_base_url(provider: &str) -> &'static str {
    match provider {
        "zai" => "https://api.z.ai/api/paas/v4",
        _ => "https://generativelanguage.googleapis.com",
    }
}

fn validate_daily_limit(daily_limit: i64) -> AppResult<i64> {
    if daily_limit < 0 {
        return Err(AppError::BadRequest(
            "daily_limit must be greater than or equal to 0".into(),
        ));
    }
    Ok(daily_limit)
}

// ──────────────────────── 分组 ────────────────────────

pub async fn create_group(
    State(state): State<AppState>,
    Json(req): Json<CreateGroupRequest>,
) -> AppResult<impl IntoResponse> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    let group = db::create_group(&state.db, req.name.trim(), req.description.as_deref()).await?;
    Ok((StatusCode::CREATED, Json(json!(group))))
}

pub async fn list_groups(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let groups = db::list_groups(&state.db).await?;
    let upstream_counts = db::count_upstreams_by_group(&state.db).await?;
    let key_counts = db::count_api_keys_by_group(&state.db).await?;

    // 附带每个分组下的上游数量和 API Key 数量
    let mut result = Vec::new();
    for g in groups {
        result.push(json!({
            "id": g.id,
            "name": g.name,
            "description": g.description,
            "upstream_count": upstream_counts.get(&g.id).copied().unwrap_or(0),
            "api_key_count": key_counts.get(&g.id).copied().unwrap_or(0),
            "created_at": g.created_at,
            "updated_at": g.updated_at,
        }));
    }
    Ok(Json(json!(result)))
}

pub async fn update_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateGroupRequest>,
) -> AppResult<Json<Value>> {
    let group = db::update_group(
        &state.db,
        id,
        req.name.as_deref(),
        req.description.as_deref(),
    )
    .await?;
    Ok(Json(json!(group)))
}

pub async fn delete_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    db::delete_group(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ──────────────────────── 上游 ────────────────────────

pub async fn create_upstream(
    State(state): State<AppState>,
    Json(req): Json<CreateUpstreamRequest>,
) -> AppResult<impl IntoResponse> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    if req.api_key.trim().is_empty() {
        return Err(AppError::BadRequest("api_key is required".into()));
    }
    let provider = normalize_provider(req.provider.as_deref())?;
    let base_url = req
        .base_url
        .unwrap_or_else(|| default_base_url(provider).into());
    let daily_limit = validate_daily_limit(req.daily_limit.unwrap_or(0))?;

    let upstream = db::create_upstream(
        &state.db,
        req.name.trim(),
        req.group_id,
        provider,
        req.api_key.trim(),
        &base_url,
        daily_limit,
    )
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!(UpstreamView::from(upstream))),
    ))
}

pub async fn list_upstreams(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let upstreams = db::list_upstreams(&state.db).await?;
    let groups = db::list_groups(&state.db).await?;
    let group_map: HashMap<i64, String> = groups.iter().map(|g| (g.id, g.name.clone())).collect();

    let views: Vec<Value> = upstreams
        .into_iter()
        .map(|u| {
            let mut view = UpstreamView::from(u);
            view.group_name = group_map.get(&view.group_id).cloned();
            json!(view)
        })
        .collect();

    Ok(Json(json!(views)))
}

pub async fn update_upstream(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateUpstreamRequest>,
) -> AppResult<Json<Value>> {
    let upstream = db::update_upstream(
        &state.db,
        id,
        req.name.as_deref(),
        req.group_id,
        req.provider
            .as_deref()
            .map(|p| normalize_provider(Some(p)))
            .transpose()?,
        req.api_key.as_deref(),
        req.base_url.as_deref(),
        req.enabled,
        req.daily_limit.map(validate_daily_limit).transpose()?,
    )
    .await?;
    Ok(Json(json!(UpstreamView::from(upstream))))
}

pub async fn delete_upstream(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    db::delete_upstream(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ──────────────────────── API Key ────────────────────────

pub async fn create_api_key(
    State(state): State<AppState>,
    Json(req): Json<CreateApiKeyRequest>,
) -> AppResult<impl IntoResponse> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    if req.group_ids.is_empty() {
        return Err(AppError::BadRequest(
            "at least one group_id is required".into(),
        ));
    }

    // 生成密钥 xr-<uuid_simple>
    let key = format!("xr-{}", Uuid::new_v4().simple());
    db::ensure_groups_exist(&state.db, &req.group_ids).await?;
    let daily_limit = validate_daily_limit(req.daily_limit.unwrap_or(0))?;

    let api_key = db::create_api_key(
        &state.db,
        &key,
        req.name.trim(),
        &req.group_ids,
        daily_limit,
    )
    .await?;

    let mut view = ApiKeyView::from(api_key).with_plain_key(key);
    view.group_ids = req.group_ids.clone();

    Ok((StatusCode::CREATED, Json(json!(view))))
}

pub async fn list_api_keys(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let keys = db::list_api_keys(&state.db).await?;
    let mut views = Vec::new();
    for k in keys {
        let group_ids = db::get_group_ids_for_api_key(&state.db, k.id).await?;
        let mut view = ApiKeyView::from(k);
        view.group_ids = group_ids;
        views.push(json!(view));
    }
    Ok(Json(json!(views)))
}

pub async fn update_api_key(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateApiKeyRequest>,
) -> AppResult<Json<Value>> {
    if let Some(group_ids) = req.group_ids.as_deref() {
        if group_ids.is_empty() {
            return Err(AppError::BadRequest(
                "at least one group_id is required".into(),
            ));
        }
        db::ensure_groups_exist(&state.db, group_ids).await?;
    }

    let api_key = db::update_api_key(
        &state.db,
        id,
        req.name.as_deref(),
        req.group_ids.as_deref(),
        req.enabled,
        req.daily_limit.map(validate_daily_limit).transpose()?,
    )
    .await?;

    let group_ids = db::get_group_ids_for_api_key(&state.db, api_key.id).await?;
    let mut view = ApiKeyView::from(api_key);
    view.group_ids = group_ids;

    Ok(Json(json!(view)))
}

pub async fn delete_api_key(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    db::delete_api_key(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ──────────────────────── 统计 ────────────────────────

#[derive(Debug, Deserialize)]
pub struct StatsQuery {
    pub days: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn get_stats(
    State(state): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> AppResult<Json<Value>> {
    let summary = db::get_stats_summary(&state.db).await?;
    let days = q.days.unwrap_or(7);
    let daily = db::get_daily_stats(&state.db, days).await?;
    let limit = q.limit.unwrap_or(50);
    let logs = db::get_usage_logs(&state.db, limit).await?;

    Ok(Json(json!({
        "summary": summary,
        "daily": daily,
        "recent_logs": logs,
    })))
}
