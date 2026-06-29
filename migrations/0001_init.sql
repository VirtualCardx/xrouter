-- xrouter 数据库初始化

-- 分组：上游账号的逻辑集合
CREATE TABLE IF NOT EXISTS groups (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL UNIQUE,
    description TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 上游账号：一个真实的 Gemini API Key + 所属分组
CREATE TABLE IF NOT EXISTS upstreams (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    name          TEXT NOT NULL,
    group_id      INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    api_key       TEXT NOT NULL,
    base_url      TEXT NOT NULL DEFAULT 'https://generativelanguage.googleapis.com',
    enabled       INTEGER NOT NULL DEFAULT 1,
    daily_limit   INTEGER NOT NULL DEFAULT 0,   -- 每日请求上限，0 = 不限
    request_count INTEGER NOT NULL DEFAULT 0,
    error_count   INTEGER NOT NULL DEFAULT 0,
    last_used_at  TEXT,
    created_at    TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 平台 API Key：对外发放的调用凭证
CREATE TABLE IF NOT EXISTS api_keys (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    key           TEXT NOT NULL UNIQUE,
    name          TEXT NOT NULL,
    enabled       INTEGER NOT NULL DEFAULT 1,
    daily_limit   INTEGER NOT NULL DEFAULT 0,   -- 每日请求上限，0 = 不限
    request_count INTEGER NOT NULL DEFAULT 0,
    last_used_at  TEXT,
    created_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

-- API Key ↔ 分组 多对多关联
CREATE TABLE IF NOT EXISTS api_key_groups (
    api_key_id INTEGER NOT NULL REFERENCES api_keys(id) ON DELETE CASCADE,
    group_id   INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    PRIMARY KEY (api_key_id, group_id)
);

-- 调用日志
CREATE TABLE IF NOT EXISTS usage_logs (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    api_key_id        INTEGER,
    upstream_id       INTEGER,
    model             TEXT,
    prompt_tokens     INTEGER DEFAULT 0,
    completion_tokens INTEGER DEFAULT 0,
    total_tokens      INTEGER DEFAULT 0,
    latency_ms        INTEGER,
    status            INTEGER,
    error             TEXT,
    created_at        TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 每日计数器（用于额度控制）
CREATE TABLE IF NOT EXISTS daily_counters (
    date          TEXT NOT NULL,
    entity_type   TEXT NOT NULL,   -- 'upstream' | 'api_key'
    entity_id     INTEGER NOT NULL,
    request_count INTEGER NOT NULL DEFAULT 0,
    total_tokens  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (date, entity_type, entity_id)
);

CREATE INDEX IF NOT EXISTS idx_usage_api_key  ON usage_logs(api_key_id);
CREATE INDEX IF NOT EXISTS idx_usage_upstream ON usage_logs(upstream_id);
CREATE INDEX IF NOT EXISTS idx_usage_created  ON usage_logs(created_at);
