use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use dashmap::{DashMap, DashSet};
use serde_json::{Map, Value};
use sqlx::PgPool;

#[derive(Debug, Clone)]
pub struct BufferedDeviceUpdate {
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
    pub extra_params: Map<String, Value>,
    pub status: String,
    pub last_inform_at: DateTime<Utc>,
}

impl BufferedDeviceUpdate {
    pub fn merge_from(&mut self, incoming: BufferedDeviceUpdate) {
        if incoming.oui.is_some() {
            self.oui = incoming.oui;
        }
        if incoming.manufacturer.is_some() {
            self.manufacturer = incoming.manufacturer;
        }
        if incoming.product_class.is_some() {
            self.product_class = incoming.product_class;
        }
        if incoming.software_version.is_some() {
            self.software_version = incoming.software_version;
        }
        if incoming.ip_address.is_some() {
            self.ip_address = incoming.ip_address;
        }
        if incoming.connection_request_url.is_some() {
            self.connection_request_url = incoming.connection_request_url;
        }
        if incoming.rx_power.is_some() {
            self.rx_power = incoming.rx_power;
        }
        if incoming.tx_power.is_some() {
            self.tx_power = incoming.tx_power;
        }
        if incoming.temperature.is_some() {
            self.temperature = incoming.temperature;
        }
        if incoming.ssid_1.is_some() {
            self.ssid_1 = incoming.ssid_1;
        }
        if incoming.pppoe_username.is_some() {
            self.pppoe_username = incoming.pppoe_username;
        }
        for (k, v) in incoming.extra_params {
            self.extra_params.insert(k, v);
        }
        self.status = incoming.status;
        if incoming.last_inform_at > self.last_inform_at {
            self.last_inform_at = incoming.last_inform_at;
        }
    }
}

#[derive(Debug)]
pub struct InformWriteBuffer {
    entries: DashMap<String, BufferedDeviceUpdate>,
    known_sns: DashSet<String>,
    pending_tasks: DashMap<String, u64>,
    flush_lock: tokio::sync::Mutex<()>,
}

impl Default for InformWriteBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl InformWriteBuffer {
    pub fn new() -> Self {
        Self {
            entries: DashMap::new(),
            known_sns: DashSet::new(),
            pending_tasks: DashMap::new(),
            flush_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn load_known_sns(&self, pool: &PgPool) -> Result<usize, sqlx::Error> {
        let sns = sqlx::query_scalar::<_, String>("SELECT serial_number FROM devices")
            .fetch_all(pool)
            .await?;
        let count = sns.len();
        self.known_sns.clear();
        for sn in sns {
            self.known_sns.insert(sn);
        }
        Ok(count)
    }

    pub async fn sync_pending_task_sns(&self, pool: &PgPool) -> Result<usize, sqlx::Error> {
        let sns = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT d.serial_number
             FROM tasks t
             JOIN devices d ON d.id = t.device_id
             WHERE t.status = 'PENDING'",
        )
        .fetch_all(pool)
        .await?;
        let count = sns.len();
        for sn in sns {
            self.mark_pending_task(&sn);
        }
        Ok(count)
    }

    pub fn mark_pending_task(&self, sn: &str) {
        self.pending_tasks
            .entry(sn.to_string())
            .and_modify(|g| *g = g.wrapping_add(1))
            .or_insert(1);
    }

    pub fn pending_task_gen(&self, sn: &str) -> Option<u64> {
        self.pending_tasks.get(sn).map(|r| *r)
    }

    pub fn clear_pending_task_if_gen(&self, sn: &str, expected_gen: u64) {
        self.pending_tasks.remove_if(sn, |_, g| *g == expected_gen);
    }

    /// Returns `true` if this serial number was not yet known (newly admitted).
    pub fn mark_known(&self, sn: &str) -> bool {
        self.known_sns.insert(sn.to_string())
    }

    pub fn forget_sn(&self, sn: &str) -> bool {
        self.pending_tasks.remove(sn);
        self.known_sns.remove(sn).is_some()
    }

    pub fn record(&self, update: BufferedDeviceUpdate) {
        let key = update.serial_number.clone();
        self.entries
            .entry(key)
            .and_modify(|existing| existing.merge_from(update.clone()))
            .or_insert(update);
    }

    pub fn remove(&self, sn: &str) {
        self.entries.remove(sn);
    }

    pub fn get(&self, sn: &str) -> Option<BufferedDeviceUpdate> {
        self.entries.get(sn).map(|r| r.value().clone())
    }

    pub async fn flush(&self, pool: &PgPool) -> Result<usize, sqlx::Error> {
        let _guard = self.flush_lock.lock().await;
        let keys: Vec<String> = self.entries.iter().map(|r| r.key().clone()).collect();
        if keys.is_empty() {
            return Ok(0);
        }

        let mut drained = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some((_, val)) = self.entries.remove(&key) {
                drained.push(val);
            }
        }

        if drained.is_empty() {
            return Ok(0);
        }

        drained.sort_by(|a, b| a.serial_number.cmp(&b.serial_number));

        let total = drained.len();
        let mut offset = 0;
        while offset < drained.len() {
            let end = (offset + 500).min(drained.len());
            if let Err(err) = flush_chunk(pool, &drained[offset..end]).await {
                for item in &drained[offset..] {
                    self.record(item.clone());
                }
                return Err(err);
            }
            offset = end;
        }

        Ok(total)
    }

    pub fn spawn_flush_task(
        self: Arc<Self>,
        pool: PgPool,
        interval_secs: u64,
    ) -> tokio::task::JoinHandle<()> {
        let interval = Duration::from_secs(interval_secs.max(1));
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.tick().await;
            loop {
                ticker.tick().await;
                match self.flush(&pool).await {
                    Ok(0) => {}
                    Ok(n) => tracing::debug!(flushed = n, "Flushed Inform write-buffer to PostgreSQL"),
                    Err(e) => tracing::error!(error = %e, "Failed to flush Inform write-buffer"),
                }
            }
        })
    }
}

async fn flush_chunk(pool: &PgPool, chunk: &[BufferedDeviceUpdate]) -> Result<(), sqlx::Error> {
    let mut serial_numbers = Vec::with_capacity(chunk.len());
    let mut ouis = Vec::with_capacity(chunk.len());
    let mut manufacturers = Vec::with_capacity(chunk.len());
    let mut product_classes = Vec::with_capacity(chunk.len());
    let mut software_versions = Vec::with_capacity(chunk.len());
    let mut ip_addresses = Vec::with_capacity(chunk.len());
    let mut conn_req_urls = Vec::with_capacity(chunk.len());
    let mut rx_powers = Vec::with_capacity(chunk.len());
    let mut tx_powers = Vec::with_capacity(chunk.len());
    let mut temperatures = Vec::with_capacity(chunk.len());
    let mut ssids = Vec::with_capacity(chunk.len());
    let mut pppoe_usernames = Vec::with_capacity(chunk.len());
    let mut extra_params_list = Vec::with_capacity(chunk.len());
    let mut statuses = Vec::with_capacity(chunk.len());
    let mut last_informs = Vec::with_capacity(chunk.len());

    for item in chunk {
        serial_numbers.push(item.serial_number.clone());
        ouis.push(item.oui.clone());
        manufacturers.push(item.manufacturer.clone());
        product_classes.push(item.product_class.clone());
        software_versions.push(item.software_version.clone());
        ip_addresses.push(item.ip_address.clone());
        conn_req_urls.push(item.connection_request_url.clone());
        rx_powers.push(item.rx_power);
        tx_powers.push(item.tx_power);
        temperatures.push(item.temperature);
        ssids.push(item.ssid_1.clone());
        pppoe_usernames.push(item.pppoe_username.clone());
        extra_params_list.push(Value::Object(item.extra_params.clone()));
        statuses.push(item.status.clone());
        last_informs.push(item.last_inform_at);
    }

    sqlx::query(
        "INSERT INTO devices (
            serial_number, oui, manufacturer, product_class, software_version,
            ip_address, connection_request_url, rx_power, tx_power, temperature, ssid_1,
            pppoe_username, extra_params, status, last_inform_at
         )
         SELECT * FROM UNNEST(
            $1::text[], $2::text[], $3::text[], $4::text[], $5::text[],
            $6::text[], $7::text[], $8::real[], $9::real[], $10::real[], $11::text[],
            $12::text[], $13::jsonb[], $14::text[], $15::timestamptz[]
         )
         ON CONFLICT (serial_number) DO UPDATE SET
            oui = COALESCE(EXCLUDED.oui, devices.oui),
            manufacturer = COALESCE(EXCLUDED.manufacturer, devices.manufacturer),
            product_class = COALESCE(EXCLUDED.product_class, devices.product_class),
            software_version = COALESCE(EXCLUDED.software_version, devices.software_version),
            ip_address = COALESCE(EXCLUDED.ip_address, devices.ip_address),
            connection_request_url = COALESCE(EXCLUDED.connection_request_url, devices.connection_request_url),
            rx_power = COALESCE(EXCLUDED.rx_power, devices.rx_power),
            tx_power = COALESCE(EXCLUDED.tx_power, devices.tx_power),
            temperature = COALESCE(EXCLUDED.temperature, devices.temperature),
            ssid_1 = COALESCE(EXCLUDED.ssid_1, devices.ssid_1),
            pppoe_username = COALESCE(EXCLUDED.pppoe_username, devices.pppoe_username),
            extra_params = devices.extra_params || EXCLUDED.extra_params,
            status = EXCLUDED.status,
            last_inform_at = GREATEST(devices.last_inform_at, EXCLUDED.last_inform_at)",
    )
    .bind(&serial_numbers)
    .bind(&ouis)
    .bind(&manufacturers)
    .bind(&product_classes)
    .bind(&software_versions)
    .bind(&ip_addresses)
    .bind(&conn_req_urls)
    .bind(&rx_powers)
    .bind(&tx_powers)
    .bind(&temperatures)
    .bind(&ssids)
    .bind(&pppoe_usernames)
    .bind(&extra_params_list)
    .bind(&statuses)
    .bind(&last_informs)
    .execute(pool)
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_update(sn: &str, rx: Option<f32>, ssid: Option<&str>) -> BufferedDeviceUpdate {
        BufferedDeviceUpdate {
            serial_number: sn.to_string(),
            oui: Some("00259E".to_string()),
            manufacturer: Some("Huawei".to_string()),
            product_class: None,
            software_version: None,
            ip_address: Some("10.0.0.2".to_string()),
            connection_request_url: None,
            rx_power: rx,
            tx_power: None,
            temperature: None,
            ssid_1: ssid.map(|s| s.to_string()),
            pppoe_username: None,
            extra_params: Map::new(),
            status: "ONLINE".to_string(),
            last_inform_at: Utc::now(),
        }
    }

    #[test]
    fn merges_updates_and_respects_remove_and_known_sns() {
        let buf = InformWriteBuffer::new();
        assert!(buf.mark_known("SN100"));
        assert!(!buf.mark_known("SN100"));

        buf.record(sample_update("SN100", Some(-19.5), None));
        buf.record(sample_update("SN100", None, Some("MyWiFi")));

        let merged = buf.get("SN100").expect("should exist in buffer");
        assert_eq!(merged.rx_power, Some(-19.5));
        assert_eq!(merged.ssid_1.as_deref(), Some("MyWiFi"));

        buf.remove("SN100");
        assert!(buf.get("SN100").is_none());

        assert!(buf.forget_sn("SN100"));
        assert!(!buf.forget_sn("SN100"));
        assert!(buf.mark_known("SN100"));
    }

    #[test]
    fn pending_task_generation_prevents_clear_race() {
        let buf = InformWriteBuffer::new();
        assert_eq!(buf.pending_task_gen("SN1"), None);

        buf.mark_pending_task("SN1");
        let gen1 = buf.pending_task_gen("SN1");
        assert_eq!(gen1, Some(1));

        buf.mark_pending_task("SN1");
        assert_eq!(buf.pending_task_gen("SN1"), Some(2));

        buf.clear_pending_task_if_gen("SN1", 1);
        assert_eq!(buf.pending_task_gen("SN1"), Some(2));

        buf.clear_pending_task_if_gen("SN1", 2);
        assert_eq!(buf.pending_task_gen("SN1"), None);
    }
}
