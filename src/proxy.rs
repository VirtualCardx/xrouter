/// 代理转发核心 — 鉴权 → 选路 → 转发 → 流式响应 → 记录用量
use std::collections::HashMap;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bytes::Bytes;
use rand::seq::SliceRandom;
use serde_json::json;
use tracing::{debug, info, warn};
use url::form_urlencoded;

use crate::auth::extract_bearer;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::Upstream;
use crate::state::AppState;

/// hop-by-hop 头不应转发
const HOP_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailers",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

/// 响应中需要剥离的头（reqwest gzip 已解压，但 content-encoding 头仍在）
const STRIP_RESPONSE_HEADERS: &[&str] = &["content-length", "content-encoding"];

fn is_hop_header(name: &str) -> bool {
    HOP_HEADERS.iter().any(|h| h.eq_ignore_ascii_case(name))
}

/// 是否应跨上游重试的状态码
fn is_retryable(status: u16) -> bool {
    matches!(status, 401 | 403 | 408 | 429 | 500 | 502 | 503 | 504)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TokenUsage {
    prompt_tokens: i64,
    completion_tokens: i64,
    total_tokens: i64,
}

fn supports_request(upstream: &Upstream, is_openai: bool) -> bool {
    match upstream.provider.as_str() {
        "gemini" => true,
        "zai" => is_openai,
        _ => false,
    }
}

/// 从请求体中提取 model 字段（OpenAI 格式）
fn extract_model_from_body(body: &Bytes) -> Option<String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("model")?.as_str().map(|s| s.to_string()))
}

/// 从 Gemini 原生路径中提取 model（/models/gemini-pro:generateContent → gemini-pro）
fn extract_model_from_path(path: &str) -> Option<String> {
    path.strip_prefix("models/")
        .and_then(|s| s.split(':').next())
        .map(|s| s.to_string())
}

/// 从 Header 或查询参数 key= 中提取平台 API Key
fn extract_platform_key(headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    // 优先 Authorization: Bearer xxx
    if let Some(token) = extract_bearer(headers) {
        return Some(token);
    }
    // 其次 x-goog-api-key（Gemini 原生客户端常用）
    if let Some(v) = headers.get("x-goog-api-key").and_then(|v| v.to_str().ok()) {
        return Some(v.to_string());
    }
    // 最后查询参数 key=
    query.get("key").cloned()
}

/// 从 URI 解析查询参数
fn parse_query(uri: &axum::http::Uri) -> HashMap<String, String> {
    uri.query()
        .map(|q| form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default()
}

/// 从请求路径中剥离前缀，返回剩余路径
fn strip_prefix(path: &str, prefix: &str) -> String {
    path.strip_prefix(prefix)
        .unwrap_or(path)
        .trim_start_matches('/')
        .to_string()
}

// ── OpenAI 兼容入口 /v1/* ─────────────────────────────────

pub async fn proxy_openai(State(state): State<AppState>, req: Request) -> AppResult<Response> {
    let (parts, body) = req.into_parts();
    let headers = parts.headers.clone();
    let method = parts.method.clone();
    let full_path = parts.uri.path().to_string();
    let path = strip_prefix(&full_path, "/v1");
    let query = parse_query(&parts.uri);
    info!(%method, path = %full_path, "openai proxy request");
    let body = axum::body::to_bytes(body, 50 * 1024 * 1024)
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("read body failed: {e}")))?;
    do_proxy(&state, headers, method, &path, query, body, true).await
}

// ── Gemini 原生入口 /v1beta/* ─────────────────────────────

pub async fn proxy_gemini(State(state): State<AppState>, req: Request) -> AppResult<Response> {
    let (parts, body) = req.into_parts();
    let headers = parts.headers.clone();
    let method = parts.method.clone();
    let full_path = parts.uri.path().to_string();
    let path = strip_prefix(&full_path, "/v1beta");
    let query = parse_query(&parts.uri);
    info!(%method, path = %full_path, "gemini proxy request");
    let body = axum::body::to_bytes(body, 50 * 1024 * 1024)
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("read body failed: {e}")))?;
    do_proxy(&state, headers, method, &path, query, body, false).await
}

/// 兼容入口 — 处理 OpenAI 标准端点（不带 /v1 前缀）
/// 某些客户端把 Base URL 配成 http://host:port，直接请求 /chat/completions
/// 这里自动补上前缀，按 OpenAI 兼容格式转发
pub async fn proxy_openai_compat(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Response> {
    let (parts, body) = req.into_parts();
    let headers = parts.headers.clone();
    let method = parts.method.clone();
    let full_path = parts.uri.path().to_string();
    // 直接使用原始路径（如 chat/completions、models、embeddings）
    let path = full_path.trim_start_matches('/').to_string();
    let query = parse_query(&parts.uri);
    info!(%method, path = %full_path, "openai compat proxy request (no /v1 prefix)");
    let body = axum::body::to_bytes(body, 50 * 1024 * 1024)
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("read body failed: {e}")))?;
    do_proxy(&state, headers, method, &path, query, body, true).await
}

/// 核心转发逻辑
async fn do_proxy(
    state: &AppState,
    headers: HeaderMap,
    method: Method,
    path: &str,
    query: HashMap<String, String>,
    body: Bytes,
    is_openai: bool,
) -> AppResult<Response> {
    // 1. 提取并校验平台 API Key
    let platform_key = extract_platform_key(&headers, &query)
        .ok_or_else(|| AppError::Unauthorized("missing api key".into()))?;

    let api_key = db::get_api_key_by_key(&state.db, &platform_key)
        .await?
        .ok_or_else(|| AppError::Unauthorized("invalid api key".into()))?;

    if !api_key.enabled {
        return Err(AppError::Forbidden("api key is disabled".into()));
    }

    // 2. 获取关联分组中的可用上游
    let groups = db::get_groups_for_api_key(&state.db, api_key.id).await?;
    if groups.is_empty() {
        return Err(AppError::NoUpstream);
    }

    let mut upstreams: Vec<Upstream> = Vec::new();
    for g in &groups {
        let mut ups = db::get_available_upstreams(&state.db, g.id).await?;
        upstreams.append(&mut ups);
    }
    upstreams.retain(|u| supports_request(u, is_openai));
    if upstreams.is_empty() {
        return Err(AppError::NoUpstream);
    }

    // 3. 原子预约一次平台 API Key 请求，避免高并发下突破每日限额。
    db::reserve_api_key_request(&state.db, api_key.id, api_key.daily_limit).await?;

    // 4. 随机打乱做负载均衡
    {
        let mut rng = rand::thread_rng();
        upstreams.shuffle(&mut rng);
    }

    // 5. 提取 model 用于记录
    let model = if is_openai {
        extract_model_from_body(&body)
    } else {
        extract_model_from_path(path)
    };

    // 6. 逐个尝试上游（最多 max_retries 个）
    let max_attempts = state.config.max_retries.max(1) as usize;
    let max_attempts = max_attempts.min(upstreams.len());

    let mut last_error: Option<String> = None;
    let mut attempted_upstream = false;

    for i in 0..max_attempts {
        let upstream = &upstreams[i];
        debug!(
            upstream_id = upstream.id,
            upstream_name = %upstream.name,
            attempt = i + 1,
            "forwarding request"
        );

        if let Err(e) =
            db::reserve_upstream_request(&state.db, upstream.id, upstream.daily_limit).await
        {
            warn!(upstream_id = upstream.id, error = %e, "skip upstream after quota reservation failed");
            last_error = Some(e.to_string());
            continue;
        }
        attempted_upstream = true;

        let upstream_body = prepare_body_for_upstream(state, upstream, &body, is_openai);

        match forward_one(
            state,
            upstream,
            &headers,
            &method,
            path,
            &query,
            &upstream_body,
            is_openai,
        )
        .await
        {
            Ok(ForwardResult::PassThrough {
                response,
                status,
                latency_ms,
                usage,
            }) => {
                // 记录成功
                let _ = db::record_usage(
                    &state.db,
                    api_key.id,
                    upstream.id,
                    model.as_deref(),
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.total_tokens,
                    Some(latency_ms),
                    Some(status as i64),
                    None,
                )
                .await;
                return Ok(response);
            }
            Ok(ForwardResult::Retryable {
                msg,
                status,
                latency_ms,
            }) => {
                warn!(upstream_id = upstream.id, %msg, "upstream returned retryable error");
                let _ = db::record_usage(
                    &state.db,
                    api_key.id,
                    upstream.id,
                    model.as_deref(),
                    0,
                    0,
                    0,
                    Some(latency_ms),
                    Some(status.map(|s| s as i64).unwrap_or(0)),
                    Some(&msg),
                )
                .await;
                last_error = Some(msg);
                continue;
            }
            Err(e) => {
                warn!(upstream_id = upstream.id, error = %e, "forward failed");
                let msg = e.to_string();
                let _ = db::record_usage(
                    &state.db,
                    api_key.id,
                    upstream.id,
                    model.as_deref(),
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(&msg),
                )
                .await;
                last_error = Some(msg);
                continue;
            }
        }
    }

    if !attempted_upstream {
        let _ = db::refund_api_key_request(&state.db, api_key.id).await;
    }

    Err(AppError::UpstreamError(
        last_error.unwrap_or_else(|| "all upstreams exhausted".into()),
    ))
}

/// 单次上游转发结果
enum ForwardResult {
    /// 直接透传给客户端（2xx 或 4xx 客户端错误）
    PassThrough {
        response: Response,
        status: u16,
        latency_ms: i64,
        usage: TokenUsage,
    },
    /// 可重试的错误（429/5xx/401/403 等）— 需尝试下一个上游
    Retryable {
        msg: String,
        status: Option<u16>,
        latency_ms: i64,
    },
}

/// 向单个上游发起请求
async fn forward_one(
    state: &AppState,
    upstream: &Upstream,
    client_headers: &HeaderMap,
    method: &Method,
    path: &str,
    query: &HashMap<String, String>,
    body: &Bytes,
    is_openai: bool,
) -> AppResult<ForwardResult> {
    let start = Instant::now();

    // 构建目标 URL
    let base = upstream.base_url.trim_end_matches('/');
    let url = if is_openai {
        match upstream.provider.as_str() {
            "zai" => format!("{base}/{path}"),
            _ => format!("{base}/v1beta/openai/{path}"),
        }
    } else {
        format!("{base}/v1beta/{path}")
    };

    info!(upstream_id = upstream.id, %url, "forwarding to upstream");

    let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("invalid method: {e}")))?;

    let mut req = state.http.request(req_method, &url);

    // 透传请求头（排除 hop-by-hop 和认证头）
    for (name, value) in client_headers.iter() {
        let name_str = name.as_str();
        if is_hop_header(name_str) {
            continue;
        }
        if name_str.eq_ignore_ascii_case("authorization")
            || name_str.eq_ignore_ascii_case("x-goog-api-key")
        {
            continue;
        }
        req = req.header(name_str, value);
    }

    // 设置上游认证
    if is_openai {
        req = req.header("authorization", format!("Bearer {}", upstream.api_key));
    } else {
        req = req.header("x-goog-api-key", &upstream.api_key);
    }

    // 透传查询参数（排除 key= ）
    let mut has_query = false;
    let mut req_builder = req;
    for (k, v) in query.iter() {
        if k == "key" {
            continue;
        }
        req_builder = req_builder.query(&[(k.as_str(), v.as_str())]);
        has_query = true;
    }
    let _ = has_query;

    // 设置请求体
    if !body.is_empty() {
        req_builder = req_builder.body(body.clone());
    }

    // 发送请求
    let resp = req_builder
        .send()
        .await
        .map_err(|e| AppError::UpstreamError(format!("request to upstream failed: {e}")))?;

    let latency_ms = start.elapsed().as_millis() as i64;
    let status = resp.status();

    // 可重试的状态码 → 返回 Retryable
    if is_retryable(status.as_u16()) {
        let body_text = resp.text().await.unwrap_or_default();
        return Ok(ForwardResult::Retryable {
            msg: format!(
                "upstream returned {}: {}",
                status,
                truncate(&body_text, 500)
            ),
            status: Some(status.as_u16()),
            latency_ms,
        });
    }

    // 2xx 或不可重试 4xx → 透传响应
    let resp_headers = resp.headers().clone();

    info!(status = status.as_u16(), "upstream response");

    let mut builder = Response::builder().status(status);
    if let Some(h) = builder.headers_mut() {
        for (name, value) in resp_headers.iter() {
            let name_lower = name.as_str().to_lowercase();
            if is_hop_header(name.as_str()) {
                continue;
            }
            // 剥离 content-length 和 content-encoding
            // content-length: 流式传输长度可能不同
            // content-encoding: reqwest gzip feature 已自动解压，头需移除
            if STRIP_RESPONSE_HEADERS.iter().any(|s| *s == name_lower) {
                continue;
            }
            h.insert(name, value.clone());
        }
    }

    let content_type = resp_headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();

    let (response, usage) = if content_type.starts_with("text/event-stream") {
        let stream = resp.bytes_stream();
        let response = builder
            .body(Body::from_stream(stream))
            .map_err(|e| AppError::Internal(anyhow::anyhow!("failed to build response: {e}")))?;
        (response, TokenUsage::default())
    } else {
        let body_bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::UpstreamError(format!("read upstream response failed: {e}")))?;
        let usage = extract_usage_from_response_body(&body_bytes);
        let response = builder
            .body(Body::from(body_bytes))
            .map_err(|e| AppError::Internal(anyhow::anyhow!("failed to build response: {e}")))?;
        (response, usage)
    };

    Ok(ForwardResult::PassThrough {
        response,
        status: status.as_u16(),
        latency_ms,
        usage,
    })
}

fn extract_usage_from_response_body(body: &Bytes) -> TokenUsage {
    let Ok(json_val) = serde_json::from_slice::<serde_json::Value>(body) else {
        return TokenUsage::default();
    };

    let openai_usage = json_val.get("usage");
    let gemini_usage = json_val.get("usageMetadata");

    let prompt_tokens = openai_usage
        .and_then(|u| u.get("prompt_tokens"))
        .or_else(|| gemini_usage.and_then(|u| u.get("promptTokenCount")))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let completion_tokens = openai_usage
        .and_then(|u| u.get("completion_tokens"))
        .or_else(|| gemini_usage.and_then(|u| u.get("candidatesTokenCount")))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let total_tokens = openai_usage
        .and_then(|u| u.get("total_tokens"))
        .or_else(|| gemini_usage.and_then(|u| u.get("totalTokenCount")))
        .and_then(|v| v.as_i64())
        .unwrap_or(prompt_tokens + completion_tokens);

    TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
    }
}

/// 为缺失 thought_signature 的函数调用补入官方免校验签名
///
/// 解决问题：Gemini 2.5/3 系列模型开启 thinking 后，函数调用响应会携带 `thought_signature`，
/// 客户端需在后续请求中原样回传。但多数客户端（ChatBox、Open WebUI 等）不保留该字段，
/// 导致 Gemini API 返回 400。
///
/// 方案：在转发前扫描请求体，为历史消息中缺失 `thought_signature` 的函数调用节点
/// 补入官方免校验签名值 `skip_thought_signature_validator`，绕过校验同时保留 thinking 能力。
///
/// 两种格式的签名位置：
/// - Gemini 原生格式：`contents[i].parts[j].functionCall.thought_signature`
///   （按用户提供的伪代码，补在 functionCall 对象内部）
/// - OpenAI 兼容格式：`messages[i].tool_calls[j].extra_content.google.thought_signature`
///   （Google OpenAI 兼容端点在响应中用此结构传递签名，请求中回传也用同样结构）
fn patch_thought_signature(body: &Bytes, is_openai: bool) -> Bytes {
    let Ok(mut json_val) = serde_json::from_slice::<serde_json::Value>(body) else {
        return body.clone();
    };

    let patched_count = if is_openai {
        patch_openai_thought_signature(&mut json_val)
    } else {
        patch_gemini_thought_signature(&mut json_val)
    };

    if patched_count > 0 {
        match serde_json::to_vec(&json_val) {
            Ok(new_body) => {
                debug!(patched_count, "patched thought_signature in request body");
                Bytes::from(new_body)
            }
            Err(_) => body.clone(),
        }
    } else {
        body.clone()
    }
}

/// Google 官方提供的免校验硬编码 dummy 签名值
const DUMMY_SIGNATURE: &str = "skip_thought_signature_validator";

/// Gemini 原生格式：遍历 contents 数组，为 model 角色中缺失签名的 functionCall 补值
fn patch_gemini_thought_signature(json_val: &mut serde_json::Value) -> usize {
    let mut count = 0;
    let Some(contents) = json_val
        .pointer_mut("/contents")
        .and_then(|c| c.as_array_mut())
    else {
        return 0;
    };

    for content in contents.iter_mut() {
        // 寻找模型（model）输出的历史记录
        if content.get("role").and_then(|r| r.as_str()) != Some("model") {
            continue;
        }
        let Some(parts) = content.get_mut("parts").and_then(|p| p.as_array_mut()) else {
            continue;
        };
        // 遍历这一轮响应的所有 parts
        for part in parts.iter_mut() {
            let Some(function_call) = part.get_mut("functionCall") else {
                continue;
            };
            // 如果缺失 thought_signature，手动补上官方的免校验签名
            if function_call.get("thought_signature").is_none() {
                if let Some(obj) = function_call.as_object_mut() {
                    obj.insert(
                        "thought_signature".to_string(),
                        serde_json::Value::String(DUMMY_SIGNATURE.into()),
                    );
                    count += 1;
                }
            }
        }
    }
    count
}

/// OpenAI 兼容格式：遍历 messages 数组，为 assistant 角色 tool_calls 中缺失签名的项补值
/// Google OpenAI 兼容端点在响应中用 extra_content.google.thought_signature 传递签名
fn patch_openai_thought_signature(json_val: &mut serde_json::Value) -> usize {
    let mut count = 0;
    let Some(messages) = json_val
        .pointer_mut("/messages")
        .and_then(|m| m.as_array_mut())
    else {
        return 0;
    };

    for msg in messages.iter_mut() {
        // 仅处理 assistant 角色且带 tool_calls 的消息
        if msg.get("role").and_then(|r| r.as_str()) != Some("assistant") {
            continue;
        }
        let Some(tool_calls) = msg.get_mut("tool_calls").and_then(|t| t.as_array_mut()) else {
            continue;
        };
        for tc in tool_calls.iter_mut() {
            // 检查 extra_content.google.thought_signature 是否存在
            let has_sig = tc
                .get("extra_content")
                .and_then(|e| e.get("google"))
                .and_then(|g| g.get("thought_signature"))
                .is_some();
            if has_sig {
                continue;
            }
            // 补入 extra_content.google.thought_signature
            if let Some(obj) = tc.as_object_mut() {
                // 确保 extra_content 是对象
                if obj.get("extra_content").is_none() {
                    obj.insert("extra_content".into(), serde_json::json!({}));
                }
                if let Some(extra_obj) =
                    obj.get_mut("extra_content").and_then(|e| e.as_object_mut())
                {
                    // 确保 google 是对象
                    if extra_obj.get("google").is_none() {
                        extra_obj.insert("google".into(), serde_json::json!({}));
                    }
                    if let Some(google_obj) =
                        extra_obj.get_mut("google").and_then(|g| g.as_object_mut())
                    {
                        google_obj.insert(
                            "thought_signature".to_string(),
                            serde_json::Value::String(DUMMY_SIGNATURE.into()),
                        );
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

/// 禁用 Gemini thinking — 改写请求体以关闭思考功能（备选方案）
///
/// 解决问题：Gemini 2.5 系列模型默认开启 thinking，函数调用时会返回 `thought_signature`，
/// 但多数客户端（ChatBox、Open WebUI 等）不保留该字段，导致后续请求返回 400。
/// 禁用 thinking 后不再要求 `thought_signature`，代价是模型不展示思考过程。
fn disable_thinking_in_body(body: &Bytes, is_openai: bool) -> Bytes {
    let Ok(mut json_val) = serde_json::from_slice::<serde_json::Value>(body) else {
        return body.clone();
    };

    let modified = if is_openai {
        // OpenAI 兼容格式：注入 reasoning_effort = "none"
        // Google 的 OpenAI 兼容端点支持此参数来关闭 thinking
        if let Some(obj) = json_val.as_object_mut() {
            if !obj.contains_key("reasoning_effort") {
                obj.insert(
                    "reasoning_effort".into(),
                    serde_json::Value::String("none".into()),
                );
            }
            true
        } else {
            false
        }
    } else {
        // Gemini 原生格式：在 generationConfig.thinkingConfig 中设置 thinkingBudget = 0
        if let Some(obj) = json_val.as_object_mut() {
            let gen_cfg = obj
                .entry("generationConfig")
                .or_insert_with(|| serde_json::json!({}));
            if let Some(gen_obj) = gen_cfg.as_object_mut() {
                let think_cfg = gen_obj
                    .entry("thinkingConfig")
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(think_obj) = think_cfg.as_object_mut() {
                    think_obj.insert("thinkingBudget".into(), serde_json::json!(0));
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        }
    };

    if modified {
        match serde_json::to_vec(&json_val) {
            Ok(new_body) => {
                debug!("disabled thinking in request body");
                Bytes::from(new_body)
            }
            Err(_) => body.clone(),
        }
    } else {
        body.clone()
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}...", &s[..max])
    }
}

fn prepare_body_for_upstream(
    state: &AppState,
    upstream: &Upstream,
    body: &Bytes,
    is_openai: bool,
) -> Bytes {
    if upstream.provider != "gemini" {
        return body.clone();
    }

    // Gemini-specific compatibility helpers. Other OpenAI-compatible providers
    // may reject provider-specific fields, so keep their payload untouched.
    if state.config.patch_thought_signature {
        patch_thought_signature(body, is_openai)
    } else if state.config.disable_thinking {
        disable_thinking_in_body(body, is_openai)
    } else {
        body.clone()
    }
}

/// 健康检查 / 健康端点
pub async fn health() -> impl IntoResponse {
    (StatusCode::OK, "ok")
}

/// 兜底处理 — 未匹配任何路由的请求返回 JSON 404（而非 axum 默认空体 404）
pub async fn fallback_handler(req: Request) -> impl IntoResponse {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    warn!(%method, %path, "no route matched");
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "message": format!(
                    "xrouter: no route found for {method} {path}. \
                     Use /v1/* for OpenAI-compatible API or /v1beta/* for Gemini native API."
                ),
                "code": 404,
                "type": "route_not_found",
            }
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_openai_usage_tokens() {
        let body = Bytes::from_static(
            br#"{"usage":{"prompt_tokens":12,"completion_tokens":7,"total_tokens":19}}"#,
        );

        assert_eq!(
            extract_usage_from_response_body(&body),
            TokenUsage {
                prompt_tokens: 12,
                completion_tokens: 7,
                total_tokens: 19,
            }
        );
    }

    #[test]
    fn extracts_gemini_usage_metadata_tokens() {
        let body = Bytes::from_static(
            br#"{"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":8,"totalTokenCount":13}}"#,
        );

        assert_eq!(
            extract_usage_from_response_body(&body),
            TokenUsage {
                prompt_tokens: 5,
                completion_tokens: 8,
                total_tokens: 13,
            }
        );
    }

    #[test]
    fn derives_total_tokens_when_missing() {
        let body = Bytes::from_static(br#"{"usage":{"prompt_tokens":5,"completion_tokens":8}}"#);

        assert_eq!(
            extract_usage_from_response_body(&body),
            TokenUsage {
                prompt_tokens: 5,
                completion_tokens: 8,
                total_tokens: 13,
            }
        );
    }
}
