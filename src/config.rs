/// 全局配置 — 通过环境变量加载
use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    /// 监听地址
    pub addr: String,
    /// SQLite 数据库连接串
    pub database_url: String,
    /// 管理后台令牌（留空则自动生成）
    pub admin_token: String,
    /// 上游请求超时（秒）
    pub upstream_timeout_secs: u64,
    /// 单次请求最大跨上游重试次数
    pub max_retries: u32,
    /// 是否自动补入 thought_signature dummy 签名（解决客户端不兼容导致 400，保留 thinking）
    pub patch_thought_signature: bool,
    /// 是否自动禁用 Gemini thinking（备选方案，会关闭思考功能）
    pub disable_thinking: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            addr: "0.0.0.0:8000".into(),
            database_url: "sqlite://xrouter.db?mode=rwc".into(),
            admin_token: String::new(),
            upstream_timeout_secs: 300,
            max_retries: 3,
            patch_thought_signature: true,
            disable_thinking: false,
        }
    }
}

impl Config {
    /// 从环境变量加载配置
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = env::var("XROUTER_ADDR") {
            cfg.addr = v;
        }
        if let Ok(v) = env::var("XROUTER_DATABASE_URL") {
            cfg.database_url = v;
        }
        if let Ok(v) = env::var("XROUTER_ADMIN_TOKEN") {
            cfg.admin_token = v;
        }
        if let Ok(v) = env::var("XROUTER_UPSTREAM_TIMEOUT_SECS") {
            if let Ok(n) = v.parse() {
                cfg.upstream_timeout_secs = n;
            }
        }
        if let Ok(v) = env::var("XROUTER_MAX_RETRIES") {
            if let Ok(n) = v.parse() {
                cfg.max_retries = n;
            }
        }
        if let Ok(v) = env::var("XROUTER_DISABLE_THINKING") {
            cfg.disable_thinking = v != "false" && v != "0";
        }
        if let Ok(v) = env::var("XROUTER_PATCH_THOUGHT_SIGNATURE") {
            cfg.patch_thought_signature = v != "false" && v != "0";
        }
        cfg
    }

    /// 如果未配置 admin_token 则自动生成一个
    pub fn ensure_admin_token(&mut self) {
        if self.admin_token.is_empty() {
            self.admin_token = format!("xr-admin-{}", uuid::Uuid::new_v4().simple());
        }
    }
}
