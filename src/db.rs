use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Device {
    pub id: i64,
    pub serial_number: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub software_version: Option<String>,
    pub ip_address: Option<String>,
    pub connection_request_url: Option<String>,
    pub rx_power: Option<f32>,
    pub tx_power: Option<f32>,
    pub temperature: Option<f32>,
    pub ssid_1: Option<String>,
    pub pppoe_username: Option<String>,
    pub extra_params: serde_json::Value,
    pub status: String,
    pub last_inform_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Task {
    pub id: i64,
    pub device_id: i64,
    pub task_type: String,
    pub payload: serde_json::Value,
    pub status: String,
    pub error_message: Option<String>,
    pub created_at: DateTime<Utc>,
    pub executed_at: Option<DateTime<Utc>>,
}

#[allow(dead_code)]
pub async fn init_pool(database_url: &str) -> Result<PgPool, sqlx::Error> {
    init_pool_with_max(database_url, 20).await
}

pub async fn init_pool_with_max(
    database_url: &str,
    max_connections: u32,
) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections.clamp(2, 100))
        .connect(database_url)
        .await
}

pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

pub async fn get_device_by_sn(pool: &PgPool, sn: &str) -> Result<Option<Device>, sqlx::Error> {
    sqlx::query_as::<_, Device>(
        "SELECT id, serial_number, oui, manufacturer, product_class, software_version,
                ip_address, connection_request_url, rx_power, tx_power, temperature, ssid_1,
                pppoe_username, extra_params, status, last_inform_at, created_at
         FROM devices WHERE serial_number = $1",
    )
    .bind(sn)
    .fetch_optional(pool)
    .await
}

pub async fn delete_device_by_sn(pool: &PgPool, sn: &str) -> Result<bool, sqlx::Error> {
    let res = sqlx::query("DELETE FROM devices WHERE serial_number = $1")
        .bind(sn)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn insert_pending_task(
    pool: &PgPool,
    device_id: i64,
    task_type: &str,
    payload: serde_json::Value,
) -> Result<Task, sqlx::Error> {
    sqlx::query_as::<_, Task>(
        "INSERT INTO tasks (device_id, task_type, payload, status)
         VALUES ($1, $2, $3, 'PENDING')
         RETURNING id, device_id, task_type, payload, status, error_message, created_at, executed_at",
    )
    .bind(device_id)
    .bind(task_type)
    .bind(payload)
    .fetch_one(pool)
    .await
}

pub async fn delete_pending_task(pool: &PgPool, task_id: i64) -> Result<bool, sqlx::Error> {
    let res = sqlx::query("DELETE FROM tasks WHERE id = $1 AND status = 'PENDING'")
        .bind(task_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn pop_next_pending_task(
    pool: &PgPool,
    serial_number: &str,
) -> Result<Option<Task>, sqlx::Error> {
    sqlx::query_as::<_, Task>(
        "WITH next_task AS (
            SELECT t.id
            FROM tasks t
            JOIN devices d ON d.id = t.device_id
            WHERE d.serial_number = $1
              AND t.status = 'PENDING'
            ORDER BY t.created_at ASC
            LIMIT 1
            FOR UPDATE OF t SKIP LOCKED
        )
        UPDATE tasks
        SET status = 'IN_PROGRESS'
        FROM next_task
        WHERE tasks.id = next_task.id
        RETURNING tasks.id, tasks.device_id, tasks.task_type, tasks.payload,
                  tasks.status, tasks.error_message, tasks.created_at, tasks.executed_at",
    )
    .bind(serial_number)
    .fetch_optional(pool)
    .await
}

pub async fn complete_task(pool: &PgPool, task_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET status = 'DONE', executed_at = NOW(), error_message = NULL WHERE id = $1",
    )
    .bind(task_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn complete_task_with_result(
    pool: &PgPool,
    task_id: i64,
    result: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks
         SET status = 'DONE',
             executed_at = NOW(),
             error_message = NULL,
             payload = payload || jsonb_build_object('result', $2)
         WHERE id = $1",
    )
    .bind(task_id)
    .bind(result)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn fail_task(pool: &PgPool, task_id: i64, error_message: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET status = 'FAILED', executed_at = NOW(), error_message = $2 WHERE id = $1",
    )
    .bind(task_id)
    .bind(error_message)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_device_tasks(
    pool: &PgPool,
    sn: &str,
    limit: i64,
) -> Result<Vec<Task>, sqlx::Error> {
    sqlx::query_as::<_, Task>(
        "SELECT t.id, t.device_id, t.task_type, t.payload, t.status, t.error_message, t.created_at, t.executed_at
         FROM tasks t
         JOIN devices d ON d.id = t.device_id
         WHERE d.serial_number = $1
         ORDER BY t.created_at DESC
         LIMIT $2",
    )
    .bind(sn)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn get_task_by_id(pool: &PgPool, task_id: i64) -> Result<Option<Task>, sqlx::Error> {
    sqlx::query_as::<_, Task>(
        "SELECT id, device_id, task_type, payload, status, error_message, created_at, executed_at
         FROM tasks WHERE id = $1",
    )
    .bind(task_id)
    .fetch_optional(pool)
    .await
}

pub async fn mark_offline_devices(pool: &PgPool, inform_interval: i32) -> Result<u64, sqlx::Error> {
    let threshold_secs = ((inform_interval.max(10) as i64) * 2 + 60).max(180) as f64;
    let res = sqlx::query(
        "WITH stale AS (
            SELECT id
            FROM devices
            WHERE status = 'ONLINE'
              AND last_inform_at IS NOT NULL
              AND last_inform_at < NOW() - MAKE_INTERVAL(secs => $1)
            ORDER BY serial_number ASC
            LIMIT 5000
            FOR UPDATE SKIP LOCKED
        )
        UPDATE devices
        SET status = 'OFFLINE'
        FROM stale
        WHERE devices.id = stale.id",
    )
    .bind(threshold_secs)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn prune_old_tasks(
    pool: &PgPool,
    retention_days: u64,
    batch_limit: i64,
) -> Result<u64, sqlx::Error> {
    if retention_days == 0 {
        return Ok(0);
    }
    let days = retention_days.min(3650) as i32;
    let limit = batch_limit.clamp(1, 10_000);
    let res = sqlx::query(
        "WITH doomed AS (
            SELECT id
            FROM tasks
            WHERE status IN ('DONE', 'FAILED')
              AND COALESCE(executed_at, created_at) < NOW() - MAKE_INTERVAL(days => $1)
            LIMIT $2
        )
        DELETE FROM tasks
        USING doomed
        WHERE tasks.id = doomed.id",
    )
    .bind(days)
    .bind(limit)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn timeout_stale_tasks(pool: &PgPool, timeout_secs: i64) -> Result<u64, sqlx::Error> {
    let res = sqlx::query(
        "UPDATE tasks
         SET status = 'FAILED',
             executed_at = NOW(),
             error_message = 'Session timed out before CPE response'
         WHERE status = 'IN_PROGRESS'
           AND created_at < NOW() - MAKE_INTERVAL(secs => ($1)::double precision)",
    )
    .bind(timeout_secs as f64)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}
