pub mod builder;
pub mod conn_req;
pub mod handler;
pub mod parser;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::cwmp::parser::DataModel;
use crate::presets::PlannedPresetRpc;

#[derive(Debug, Clone)]
pub struct WifiTaskContext {
    pub wlan_index: u32,
    pub ssid: Option<(String, String)>,
    pub password: Option<String>,
    pub current_password_path: Option<String>,
    pub remaining_password_paths: Vec<String>,
    pub retry_count: u32,
}

#[derive(Debug, Clone)]
pub struct RefreshTaskContext {
    pub remaining_groups: VecDeque<Vec<String>>,
    pub accumulated: serde_json::Map<String, serde_json::Value>,
    pub faults: Vec<String>,
    pub include_sensitive: bool,
    pub batch_index: u32,
}

#[derive(Debug, Clone)]
pub enum ActiveRpc {
    PresetAction {
        preset_id: i64,
        preset_name: String,
        mark_preset_done: bool,
        current_variant_idx: usize,
        remaining_attempts: VecDeque<(usize, Vec<(String, String, String)>)>,
    },
    Task {
        task_id: i64,
        wifi_ctx: Option<WifiTaskContext>,
        refresh_ctx: Option<RefreshTaskContext>,
    },
}

#[derive(Debug, Clone)]
pub struct CwmpSession {
    pub serial_number: String,
    pub oui: Option<String>,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub software_version: Option<String>,
    pub cwmp_ns: String,
    pub data_model: DataModel,
    pub pending_presets: VecDeque<PlannedPresetRpc>,
    pub active_rpc: Option<ActiveRpc>,
    pub last_activity: Instant,
}

#[derive(Debug, Default)]
pub struct CwmpSessionStore {
    sessions: DashMap<String, CwmpSession>,
    nonces: DashMap<String, Instant>,
    task_waiters: DashMap<i64, Arc<Notify>>,
}

impl CwmpSessionStore {
    pub fn new() -> Self {
        Self {
            sessions: DashMap::new(),
            nonces: DashMap::new(),
            task_waiters: DashMap::new(),
        }
    }

    pub fn register_task_waiter(&self, task_id: i64) -> Arc<Notify> {
        self.task_waiters
            .entry(task_id)
            .or_insert_with(|| Arc::new(Notify::new()))
            .value()
            .clone()
    }

    pub fn notify_task_done(&self, task_id: i64) {
        if let Some((_, notify)) = self.task_waiters.remove(&task_id) {
            notify.notify_waiters();
        }
    }

    pub fn unregister_task_waiter(&self, task_id: i64) {
        self.task_waiters.remove(&task_id);
    }

    pub fn issue_nonce(&self) -> String {
        if self.nonces.len() >= 100_000 {
            let now = Instant::now();
            self.nonces
                .retain(|_, issued| now.duration_since(*issued) < Duration::from_secs(300));
            if self.nonces.len() >= 100_000 {
                self.nonces.clear();
            }
        }
        let nonce = Uuid::new_v4().simple().to_string();
        self.nonces.insert(nonce.clone(), Instant::now());
        nonce
    }

    pub fn is_valid_nonce(&self, nonce: &str) -> bool {
        self.nonces
            .get(nonce)
            .map(|issued| issued.elapsed() < Duration::from_secs(300))
            .unwrap_or(false)
    }

    pub fn insert(&self, token: String, session: CwmpSession) {
        self.sessions.insert(token, session);
    }

    pub fn get_mut(
        &self,
        token: &str,
    ) -> Option<dashmap::mapref::one::RefMut<'_, String, CwmpSession>> {
        self.sessions.get_mut(token)
    }

    pub fn remove(&self, token: &str) {
        self.sessions.remove(token);
    }

    pub fn spawn_reaper(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(60));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let now = Instant::now();
                self.sessions
                    .retain(|_, s| now.duration_since(s.last_activity) < Duration::from_secs(300));
                self.nonces
                    .retain(|_, issued| now.duration_since(*issued) < Duration::from_secs(300));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn task_waiter_registers_notifies_and_unregisters() {
        let store = CwmpSessionStore::new();
        let notify = store.register_task_waiter(42);
        let notified = notify.notified();
        store.notify_task_done(42);
        notified.await;
        assert!(!store.task_waiters.contains_key(&42));

        let _ = store.register_task_waiter(99);
        assert!(store.task_waiters.contains_key(&99));
        store.unregister_task_waiter(99);
        assert!(!store.task_waiters.contains_key(&99));
    }
}
