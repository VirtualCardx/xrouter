/// 数据模型 — DB 行结构 + API 请求/响应结构
use serde::{Deserialize, Serialize};

// ── DB 行结构（对应数据库表） ──────────────────────────────

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Upstream {
    pub id: i64,
    pub name: String,
    pub group_id: i64,
    pub provider: String,
    pub api_key: String,
    pub base_url: String,
    pub enabled: bool,
    pub daily_limit: i64,
    pub request_count: i64,
    pub error_count: i64,
    pub last_used_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
pub struct ApiKey {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub enabled: bool,
    pub daily_limit: i64,
    pub request_count: i64,
    pub last_used_at: Option<String>,
    pub created_at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ApiKeyGroup {
    pub api_key_id: i64,
    pub group_id: i64,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
pub struct UsageLog {
    pub id: i64,
    pub api_key_id: Option<i64>,
    pub upstream_id: Option<i64>,
    pub model: Option<String>,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub latency_ms: Option<i64>,
    pub status: Option<i64>,
    pub error: Option<String>,
    pub created_at: String,
}

// ── API 响应结构（脱敏） ──────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct UpstreamView {
    pub id: i64,
    pub name: String,
    pub group_id: i64,
    pub group_name: Option<String>,
    pub provider: String,
    pub base_url: String,
    pub enabled: bool,
    pub daily_limit: i64,
    pub request_count: i64,
    pub error_count: i64,
    pub last_used_at: Option<String>,
    pub created_at: String,
    /// 脱敏后的 API Key
    pub api_key_masked: String,
}

impl From<Upstream> for UpstreamView {
    fn from(u: Upstream) -> Self {
        let masked = mask_key(&u.api_key);
        Self {
            id: u.id,
            name: u.name,
            group_id: u.group_id,
            group_name: None,
            provider: u.provider,
            base_url: u.base_url,
            enabled: u.enabled,
            daily_limit: u.daily_limit,
            request_count: u.request_count,
            error_count: u.error_count,
            last_used_at: u.last_used_at,
            created_at: u.created_at,
            api_key_masked: masked,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiKeyView {
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub name: String,
    pub enabled: bool,
    pub daily_limit: i64,
    pub request_count: i64,
    pub last_used_at: Option<String>,
    pub created_at: String,
    pub group_ids: Vec<i64>,
    /// 脱敏后的 key
    pub key_masked: String,
}

impl From<ApiKey> for ApiKeyView {
    fn from(k: ApiKey) -> Self {
        let masked = mask_key(&k.key);
        Self {
            id: k.id,
            key: None,
            name: k.name,
            enabled: k.enabled,
            daily_limit: k.daily_limit,
            request_count: k.request_count,
            last_used_at: k.last_used_at,
            created_at: k.created_at,
            group_ids: vec![],
            key_masked: masked,
        }
    }
}

impl ApiKeyView {
    pub fn with_plain_key(mut self, key: String) -> Self {
        self.key = Some(key);
        self
    }
}

fn mask_key(key: &str) -> String {
    if key.len() <= 8 {
        return "***".into();
    }
    let prefix = &key[..4];
    let suffix = &key[key.len() - 4..];
    format!("{}...{}", prefix, suffix)
}

// ── 管理接口请求体 ────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct CreateGroupRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroupRequest {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateUpstreamRequest {
    pub name: String,
    pub group_id: i64,
    pub provider: Option<String>,
    pub api_key: String,
    pub base_url: Option<String>,
    pub daily_limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateUpstreamRequest {
    pub name: Option<String>,
    pub group_id: Option<i64>,
    pub provider: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub enabled: Option<bool>,
    pub daily_limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CreateApiKeyRequest {
    pub name: String,
    pub group_ids: Vec<i64>,
    pub daily_limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateApiKeyRequest {
    pub name: Option<String>,
    pub group_ids: Option<Vec<i64>>,
    pub enabled: Option<bool>,
    pub daily_limit: Option<i64>,
}

// ── 统计结构 ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct StatsSummary {
    pub total_requests: i64,
    pub total_errors: i64,
    pub total_tokens: i64,
    pub active_upstreams: i64,
    pub active_keys: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DailyStat {
    pub date: String,
    pub request_count: i64,
    pub total_tokens: i64,
}
