/// 数据库初始化与所有查询函数
use crate::error::{AppError, AppResult};
use crate::models::*;
use chrono::Utc;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// 运行迁移
pub async fn run_migrations(pool: &SqlitePool) -> AppResult<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("migration failed: {e}")))?;
    Ok(())
}

fn today() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

// ═══════════════════════════════════════════════════════════
//  分组 Groups
// ═══════════════════════════════════════════════════════════

pub async fn create_group(
    pool: &SqlitePool,
    name: &str,
    description: Option<&str>,
) -> AppResult<Group> {
    let group = sqlx::query_as::<_, Group>(
        "INSERT INTO groups (name, description) VALUES (?, ?)
         RETURNING *",
    )
    .bind(name)
    .bind(description)
    .fetch_one(pool)
    .await?;
    Ok(group)
}

pub async fn list_groups(pool: &SqlitePool) -> AppResult<Vec<Group>> {
    let groups = sqlx::query_as::<_, Group>("SELECT * FROM groups ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok(groups)
}

pub async fn count_upstreams_by_group(pool: &SqlitePool) -> AppResult<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT group_id, COUNT(*) AS count
           FROM upstreams
          GROUP BY group_id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn count_api_keys_by_group(pool: &SqlitePool) -> AppResult<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT group_id, COUNT(*) AS count
           FROM api_key_groups
          GROUP BY group_id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn get_group(pool: &SqlitePool, id: i64) -> AppResult<Group> {
    sqlx::query_as::<_, Group>("SELECT * FROM groups WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::RowNotFound => AppError::NotFound(format!("group {id} not found")),
            other => other.into(),
        })
}

pub async fn ensure_groups_exist(pool: &SqlitePool, group_ids: &[i64]) -> AppResult<()> {
    for &gid in group_ids {
        get_group(pool, gid).await?;
    }
    Ok(())
}

pub async fn update_group(
    pool: &SqlitePool,
    id: i64,
    name: Option<&str>,
    description: Option<&str>,
) -> AppResult<Group> {
    sqlx::query_as::<_, Group>(
        "UPDATE groups
            SET name        = COALESCE(?, name),
                description = COALESCE(?, description),
                updated_at  = datetime('now')
          WHERE id = ?
         RETURNING *",
    )
    .bind(name)
    .bind(description)
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => AppError::NotFound(format!("group {id} not found")),
        other => other.into(),
    })
}

pub async fn delete_group(pool: &SqlitePool, id: i64) -> AppResult<()> {
    let result = sqlx::query("DELETE FROM groups WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("group {id} not found")));
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════
//  上游 Upstreams
// ═══════════════════════════════════════════════════════════

pub async fn create_upstream(
    pool: &SqlitePool,
    name: &str,
    group_id: i64,
    provider: &str,
    api_key: &str,
    base_url: &str,
    daily_limit: i64,
) -> AppResult<Upstream> {
    // 先确认分组存在
    get_group(pool, group_id).await?;

    let upstream = sqlx::query_as::<_, Upstream>(
        "INSERT INTO upstreams (name, group_id, provider, api_key, base_url, daily_limit)
         VALUES (?, ?, ?, ?, ?, ?)
         RETURNING *",
    )
    .bind(name)
    .bind(group_id)
    .bind(provider)
    .bind(api_key)
    .bind(base_url)
    .bind(daily_limit)
    .fetch_one(pool)
    .await?;
    Ok(upstream)
}

pub async fn list_upstreams(pool: &SqlitePool) -> AppResult<Vec<Upstream>> {
    let upstreams = sqlx::query_as::<_, Upstream>("SELECT * FROM upstreams ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok(upstreams)
}

#[allow(dead_code)]
pub async fn get_upstream(pool: &SqlitePool, id: i64) -> AppResult<Upstream> {
    sqlx::query_as::<_, Upstream>("SELECT * FROM upstreams WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::RowNotFound => AppError::NotFound(format!("upstream {id} not found")),
            other => other.into(),
        })
}

pub async fn update_upstream(
    pool: &SqlitePool,
    id: i64,
    name: Option<&str>,
    group_id: Option<i64>,
    provider: Option<&str>,
    api_key: Option<&str>,
    base_url: Option<&str>,
    enabled: Option<bool>,
    daily_limit: Option<i64>,
) -> AppResult<Upstream> {
    if let Some(gid) = group_id {
        get_group(pool, gid).await?;
    }
    sqlx::query_as::<_, Upstream>(
        "UPDATE upstreams
            SET name        = COALESCE(?, name),
                group_id    = COALESCE(?, group_id),
                provider    = COALESCE(?, provider),
                api_key     = COALESCE(?, api_key),
                base_url    = COALESCE(?, base_url),
                enabled     = COALESCE(?, enabled),
                daily_limit = COALESCE(?, daily_limit),
                updated_at  = datetime('now')
          WHERE id = ?
         RETURNING *",
    )
    .bind(name)
    .bind(group_id)
    .bind(provider)
    .bind(api_key)
    .bind(base_url)
    .bind(enabled)
    .bind(daily_limit)
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => AppError::NotFound(format!("upstream {id} not found")),
        other => other.into(),
    })
}

pub async fn delete_upstream(pool: &SqlitePool, id: i64) -> AppResult<()> {
    let result = sqlx::query("DELETE FROM upstreams WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("upstream {id} not found")));
    }
    Ok(())
}

/// 获取某分组下所有启用且额度未超限的上游
pub async fn get_available_upstreams(pool: &SqlitePool, group_id: i64) -> AppResult<Vec<Upstream>> {
    let upstreams = sqlx::query_as::<_, Upstream>(
        "SELECT * FROM upstreams WHERE group_id = ? AND enabled = 1 ORDER BY request_count ASC",
    )
    .bind(group_id)
    .fetch_all(pool)
    .await?;

    let date = today();
    let mut available = Vec::with_capacity(upstreams.len());
    for up in upstreams {
        if up.daily_limit > 0 {
            let count = get_daily_count(pool, "upstream", up.id, &date).await?;
            if count >= up.daily_limit {
                continue;
            }
        }
        available.push(up);
    }
    Ok(available)
}

// ═══════════════════════════════════════════════════════════
//  API Keys
// ═══════════════════════════════════════════════════════════

pub async fn create_api_key(
    pool: &SqlitePool,
    key: &str,
    name: &str,
    group_ids: &[i64],
    daily_limit: i64,
) -> AppResult<ApiKey> {
    let mut tx = pool.begin().await?;

    let api_key = sqlx::query_as::<_, ApiKey>(
        "INSERT INTO api_keys (key, name, daily_limit) VALUES (?, ?, ?) RETURNING *",
    )
    .bind(key)
    .bind(name)
    .bind(daily_limit)
    .fetch_one(&mut *tx)
    .await?;

    for &gid in group_ids {
        sqlx::query("INSERT INTO api_key_groups (api_key_id, group_id) VALUES (?, ?)")
            .bind(api_key.id)
            .bind(gid)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(api_key)
}

pub async fn list_api_keys(pool: &SqlitePool) -> AppResult<Vec<ApiKey>> {
    let keys = sqlx::query_as::<_, ApiKey>("SELECT * FROM api_keys ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok(keys)
}

pub async fn get_api_key_by_key(pool: &SqlitePool, key: &str) -> AppResult<Option<ApiKey>> {
    let api_key = sqlx::query_as::<_, ApiKey>("SELECT * FROM api_keys WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(api_key)
}

#[allow(dead_code)]
pub async fn get_api_key(pool: &SqlitePool, id: i64) -> AppResult<ApiKey> {
    sqlx::query_as::<_, ApiKey>("SELECT * FROM api_keys WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::RowNotFound => AppError::NotFound(format!("api key {id} not found")),
            other => other.into(),
        })
}

pub async fn update_api_key(
    pool: &SqlitePool,
    id: i64,
    name: Option<&str>,
    group_ids: Option<&[i64]>,
    enabled: Option<bool>,
    daily_limit: Option<i64>,
) -> AppResult<ApiKey> {
    let mut tx = pool.begin().await?;

    let api_key = sqlx::query_as::<_, ApiKey>(
        "UPDATE api_keys
            SET name        = COALESCE(?, name),
                enabled     = COALESCE(?, enabled),
                daily_limit = COALESCE(?, daily_limit)
          WHERE id = ?
         RETURNING *",
    )
    .bind(name)
    .bind(enabled)
    .bind(daily_limit)
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => AppError::NotFound(format!("api key {id} not found")),
        other => other.into(),
    })?;

    if let Some(gids) = group_ids {
        sqlx::query("DELETE FROM api_key_groups WHERE api_key_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for &gid in gids {
            sqlx::query("INSERT INTO api_key_groups (api_key_id, group_id) VALUES (?, ?)")
                .bind(id)
                .bind(gid)
                .execute(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;
    Ok(api_key)
}

pub async fn delete_api_key(pool: &SqlitePool, id: i64) -> AppResult<()> {
    let result = sqlx::query("DELETE FROM api_keys WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("api key {id} not found")));
    }
    Ok(())
}

/// 获取 API Key 关联的分组 ID 列表
pub async fn get_group_ids_for_api_key(pool: &SqlitePool, api_key_id: i64) -> AppResult<Vec<i64>> {
    let rows: Vec<(i64,)> =
        sqlx::query_as("SELECT group_id FROM api_key_groups WHERE api_key_id = ?")
            .bind(api_key_id)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// 获取 API Key 关联的分组列表
pub async fn get_groups_for_api_key(pool: &SqlitePool, api_key_id: i64) -> AppResult<Vec<Group>> {
    let groups = sqlx::query_as::<_, Group>(
        "SELECT g.* FROM groups g
          JOIN api_key_groups a ON a.group_id = g.id
          WHERE a.api_key_id = ?
          ORDER BY g.id",
    )
    .bind(api_key_id)
    .fetch_all(pool)
    .await?;
    Ok(groups)
}

// ═══════════════════════════════════════════════════════════
//  额度与统计
// ═══════════════════════════════════════════════════════════

/// 获取某实体今日请求次数
pub async fn get_daily_count(
    pool: &SqlitePool,
    entity_type: &str,
    entity_id: i64,
    date: &str,
) -> AppResult<i64> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT request_count FROM daily_counters
          WHERE date = ? AND entity_type = ? AND entity_id = ?",
    )
    .bind(date)
    .bind(entity_type)
    .bind(entity_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.0).unwrap_or(0))
}

/// 原子预约一次平台 API Key 请求，用于严格执行每日请求限额。
pub async fn reserve_api_key_request(
    pool: &SqlitePool,
    api_key_id: i64,
    daily_limit: i64,
) -> AppResult<i64> {
    let mut tx = pool.begin().await?;
    let date = today();

    let current = get_daily_count_in_tx(&mut tx, "api_key", api_key_id, &date).await?;
    if daily_limit > 0 && current >= daily_limit {
        return Err(AppError::Forbidden(format!(
            "daily limit exceeded ({current}/{daily_limit})."
        )));
    }

    sqlx::query(
        "INSERT INTO daily_counters (date, entity_type, entity_id, request_count, total_tokens)
         VALUES (?, 'api_key', ?, 1, 0)
         ON CONFLICT(date, entity_type, entity_id)
         DO UPDATE SET request_count = request_count + 1",
    )
    .bind(&date)
    .bind(api_key_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE api_keys SET request_count = request_count + 1, last_used_at = datetime('now') WHERE id = ?",
    )
    .bind(api_key_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(current + 1)
}

pub async fn refund_api_key_request(pool: &SqlitePool, api_key_id: i64) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    let date = today();

    sqlx::query(
        "UPDATE daily_counters
            SET request_count = CASE WHEN request_count > 0 THEN request_count - 1 ELSE 0 END
          WHERE date = ? AND entity_type = 'api_key' AND entity_id = ?",
    )
    .bind(&date)
    .bind(api_key_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE api_keys
            SET request_count = CASE WHEN request_count > 0 THEN request_count - 1 ELSE 0 END
          WHERE id = ?",
    )
    .bind(api_key_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

/// 原子预约一次上游请求，用于严格执行上游每日请求限额。
pub async fn reserve_upstream_request(
    pool: &SqlitePool,
    upstream_id: i64,
    daily_limit: i64,
) -> AppResult<i64> {
    let mut tx = pool.begin().await?;
    let date = today();

    let current = get_daily_count_in_tx(&mut tx, "upstream", upstream_id, &date).await?;
    if daily_limit > 0 && current >= daily_limit {
        return Err(AppError::Forbidden(format!(
            "upstream daily limit exceeded ({current}/{daily_limit})."
        )));
    }

    sqlx::query(
        "INSERT INTO daily_counters (date, entity_type, entity_id, request_count, total_tokens)
         VALUES (?, 'upstream', ?, 1, 0)
         ON CONFLICT(date, entity_type, entity_id)
         DO UPDATE SET request_count = request_count + 1",
    )
    .bind(&date)
    .bind(upstream_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(current + 1)
}

async fn get_daily_count_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    entity_type: &str,
    entity_id: i64,
    date: &str,
) -> AppResult<i64> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT request_count FROM daily_counters
          WHERE date = ? AND entity_type = ? AND entity_id = ?",
    )
    .bind(date)
    .bind(entity_type)
    .bind(entity_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|r| r.0).unwrap_or(0))
}

/// 记录一次上游调用 — 写日志 + 更新上游统计
pub async fn record_usage(
    pool: &SqlitePool,
    api_key_id: i64,
    upstream_id: i64,
    model: Option<&str>,
    prompt_tokens: i64,
    completion_tokens: i64,
    total_tokens: i64,
    latency_ms: Option<i64>,
    status: Option<i64>,
    error: Option<&str>,
) -> AppResult<()> {
    let mut tx = pool.begin().await?;

    // 写日志
    sqlx::query(
        "INSERT INTO usage_logs
            (api_key_id, upstream_id, model, prompt_tokens, completion_tokens,
             total_tokens, latency_ms, status, error)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(api_key_id)
    .bind(upstream_id)
    .bind(model)
    .bind(prompt_tokens)
    .bind(completion_tokens)
    .bind(total_tokens)
    .bind(latency_ms)
    .bind(status)
    .bind(error)
    .execute(&mut *tx)
    .await?;

    let date = today();
    let is_error = error.is_some() || status.map(|s| s >= 400).unwrap_or(false);

    // 更新上游统计
    sqlx::query(
        "UPDATE upstreams
            SET request_count = request_count + 1,
                error_count   = error_count + ?,
                last_used_at  = datetime('now')
          WHERE id = ?",
    )
    .bind(if is_error { 1 } else { 0 })
    .bind(upstream_id)
    .execute(&mut *tx)
    .await?;

    if total_tokens > 0 {
        sqlx::query(
            "UPDATE daily_counters
                SET total_tokens = total_tokens + ?
              WHERE date = ? AND entity_type = 'upstream' AND entity_id = ?",
        )
        .bind(total_tokens)
        .bind(&date)
        .bind(upstream_id)
        .execute(&mut *tx)
        .await?;
    }

    if total_tokens > 0 {
        sqlx::query(
            "UPDATE daily_counters
                SET total_tokens = total_tokens + ?
              WHERE date = ? AND entity_type = 'api_key' AND entity_id = ?",
        )
        .bind(total_tokens)
        .bind(&date)
        .bind(api_key_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

/// 总览统计
pub async fn get_stats_summary(pool: &SqlitePool) -> AppResult<StatsSummary> {
    let summary = sqlx::query_as::<_, StatsSummary>(
        "SELECT
            (SELECT COALESCE(SUM(request_count), 0) FROM daily_counters WHERE entity_type = 'api_key') AS total_requests,
            (SELECT COUNT(*) FROM usage_logs WHERE error IS NOT NULL OR status >= 400) AS total_errors,
            (SELECT COALESCE(SUM(total_tokens), 0) FROM daily_counters WHERE entity_type = 'api_key') AS total_tokens,
            (SELECT COUNT(*) FROM upstreams WHERE enabled = 1)  AS active_upstreams,
            (SELECT COUNT(*) FROM api_keys WHERE enabled = 1)   AS active_keys",
    )
    .fetch_one(pool)
    .await?;
    Ok(summary)
}

/// 最近 N 天每日统计
pub async fn get_daily_stats(pool: &SqlitePool, days: i64) -> AppResult<Vec<DailyStat>> {
    let stats = sqlx::query_as::<_, DailyStat>(
        "SELECT date, SUM(request_count) AS request_count, SUM(total_tokens) AS total_tokens
           FROM daily_counters
          WHERE date >= date('now', ?) AND entity_type = 'api_key'
          GROUP BY date
          ORDER BY date DESC",
    )
    .bind(format!("-{days} days"))
    .fetch_all(pool)
    .await?;
    Ok(stats)
}

/// 某上游最近调用日志
pub async fn get_usage_logs(pool: &SqlitePool, limit: i64) -> AppResult<Vec<UsageLog>> {
    let logs = sqlx::query_as::<_, UsageLog>("SELECT * FROM usage_logs ORDER BY id DESC LIMIT ?")
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(logs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("connect in-memory sqlite");
        run_migrations(&pool).await.expect("run migrations");
        pool
    }

    #[tokio::test]
    async fn reserve_api_key_request_enforces_daily_limit() {
        let pool = test_pool().await;
        let group = create_group(&pool, "test", None)
            .await
            .expect("create group");
        let api_key = create_api_key(&pool, "xr-test", "test-key", &[group.id], 1)
            .await
            .expect("create api key");

        let first = reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect("first reservation");
        assert_eq!(first, 1);

        let err = reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect_err("second reservation should exceed limit");
        assert!(matches!(err, AppError::Forbidden(_)));

        let today = today();
        let count = get_daily_count(&pool, "api_key", api_key.id, &today)
            .await
            .expect("daily count");
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn reserve_upstream_request_enforces_daily_limit_without_record_double_count() {
        let pool = test_pool().await;
        let group = create_group(&pool, "test", None)
            .await
            .expect("create group");
        let upstream = create_upstream(
            &pool,
            "upstream",
            group.id,
            "gemini",
            "upstream-key",
            "https://generativelanguage.googleapis.com",
            1,
        )
        .await
        .expect("create upstream");
        let api_key = create_api_key(&pool, "xr-test", "test-key", &[group.id], 0)
            .await
            .expect("create api key");

        reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect("api key reservation");
        let first = reserve_upstream_request(&pool, upstream.id, upstream.daily_limit)
            .await
            .expect("first upstream reservation");
        assert_eq!(first, 1);

        record_usage(
            &pool,
            api_key.id,
            upstream.id,
            Some("gemini-test"),
            2,
            3,
            5,
            Some(10),
            Some(200),
            None,
        )
        .await
        .expect("record usage");

        let today = today();
        let upstream_count = get_daily_count(&pool, "upstream", upstream.id, &today)
            .await
            .expect("upstream daily count");
        assert_eq!(upstream_count, 1);

        let err = reserve_upstream_request(&pool, upstream.id, upstream.daily_limit)
            .await
            .expect_err("second upstream reservation should exceed limit");
        assert!(matches!(err, AppError::Forbidden(_)));
    }

    #[tokio::test]
    async fn refund_api_key_request_reverts_reserved_request() {
        let pool = test_pool().await;
        let group = create_group(&pool, "test", None)
            .await
            .expect("create group");
        let api_key = create_api_key(&pool, "xr-test", "test-key", &[group.id], 1)
            .await
            .expect("create api key");

        reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect("reservation");
        refund_api_key_request(&pool, api_key.id)
            .await
            .expect("refund reservation");

        let today = today();
        let count = get_daily_count(&pool, "api_key", api_key.id, &today)
            .await
            .expect("daily count");
        assert_eq!(count, 0);

        reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect("reservation after refund");
    }

    #[tokio::test]
    async fn daily_stats_use_api_key_counters_only() {
        let pool = test_pool().await;
        let group = create_group(&pool, "test", None)
            .await
            .expect("create group");
        let upstream = create_upstream(
            &pool,
            "upstream",
            group.id,
            "gemini",
            "upstream-key",
            "https://generativelanguage.googleapis.com",
            0,
        )
        .await
        .expect("create upstream");
        let api_key = create_api_key(&pool, "xr-test", "test-key", &[group.id], 0)
            .await
            .expect("create api key");

        reserve_api_key_request(&pool, api_key.id, api_key.daily_limit)
            .await
            .expect("api key reservation");
        reserve_upstream_request(&pool, upstream.id, upstream.daily_limit)
            .await
            .expect("upstream reservation");
        record_usage(
            &pool,
            api_key.id,
            upstream.id,
            Some("gemini-test"),
            2,
            3,
            5,
            Some(10),
            Some(200),
            None,
        )
        .await
        .expect("record usage");

        let stats = get_daily_stats(&pool, 1).await.expect("daily stats");
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].request_count, 1);
        assert_eq!(stats[0].total_tokens, 5);

        let summary = get_stats_summary(&pool).await.expect("summary");
        assert_eq!(summary.total_requests, 1);
        assert_eq!(summary.total_tokens, 5);
    }
}
