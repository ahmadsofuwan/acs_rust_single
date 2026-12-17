use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::config::Config;
use crate::cwmp::parser::{DataModel, InformData};
use crate::profiles::{builtin_capability_fallbacks, DeviceProfile};
use crate::settings::AcsSettings;

const MAX_RPCS_PER_SESSION: usize = 12;
const MAX_RECENT_ERRORS: usize = 5;
const RUN_REAPER_THRESHOLD: usize = 250_000;
const RUN_RETENTION_SECS: u64 = 7 * 86_400;

fn default_xsd_string() -> String {
    "xsd:string".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PresetMatchFilter {
    #[serde(default)]
    pub data_model: Option<String>,
    #[serde(default)]
    pub include_manufacturers: Vec<String>,
    #[serde(default)]
    pub exclude_manufacturers: Vec<String>,
    #[serde(default)]
    pub include_product_classes: Vec<String>,
    #[serde(default)]
    pub exclude_product_classes: Vec<String>,
    #[serde(default)]
    pub include_ouis: Vec<String>,
    #[serde(default)]
    pub exclude_ouis: Vec<String>,
}

impl PresetMatchFilter {
    pub fn matches(
        &self,
        oui: Option<&str>,
        manufacturer: Option<&str>,
        product_class: Option<&str>,
        data_model: DataModel,
    ) -> bool {
        if let Some(dm) = self
            .data_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let upper = dm.to_ascii_uppercase();
            if upper != "ANY" {
                let ok = match data_model {
                    DataModel::Tr098 => upper == "TR-098" || upper == "TR098",
                    DataModel::Tr181 => upper == "TR-181" || upper == "TR181",
                };
                if !ok {
                    return false;
                }
            }
        }

        let mfg_lower = manufacturer.map(|s| s.trim().to_ascii_lowercase());
        if !self.include_manufacturers.is_empty() {
            let matched = mfg_lower.as_deref().is_some_and(|m| {
                self.include_manufacturers
                    .iter()
                    .map(|x| x.trim().to_ascii_lowercase())
                    .filter(|x| !x.is_empty())
                    .any(|pat| m.contains(&pat))
            });
            if !matched {
                return false;
            }
        }
        if !self.exclude_manufacturers.is_empty() {
            let excluded = mfg_lower.as_deref().is_some_and(|m| {
                self.exclude_manufacturers
                    .iter()
                    .map(|x| x.trim().to_ascii_lowercase())
                    .filter(|x| !x.is_empty())
                    .any(|pat| m.contains(&pat))
            });
            if excluded {
                return false;
            }
        }

        let pc_lower = product_class.map(|s| s.trim().to_ascii_lowercase());
        if !self.include_product_classes.is_empty() {
            let matched = pc_lower.as_deref().is_some_and(|p| {
                self.include_product_classes
                    .iter()
                    .map(|x| x.trim().to_ascii_lowercase())
                    .filter(|x| !x.is_empty())
                    .any(|pat| p.contains(&pat))
            });
            if !matched {
                return false;
            }
        }
        if !self.exclude_product_classes.is_empty() {
            let excluded = pc_lower.as_deref().is_some_and(|p| {
                self.exclude_product_classes
                    .iter()
                    .map(|x| x.trim().to_ascii_lowercase())
                    .filter(|x| !x.is_empty())
                    .any(|pat| p.contains(&pat))
            });
            if excluded {
                return false;
            }
        }

        let oui_trimmed = oui.map(str::trim);
        if !self.include_ouis.is_empty() {
            let matched = oui_trimmed.is_some_and(|o| {
                self.include_ouis
                    .iter()
                    .map(|x| x.trim())
                    .filter(|x| !x.is_empty())
                    .any(|pat| o.eq_ignore_ascii_case(pat))
            });
            if !matched {
                return false;
            }
        }
        if !self.exclude_ouis.is_empty() {
            let excluded = oui_trimmed.is_some_and(|o| {
                self.exclude_ouis
                    .iter()
                    .map(|x| x.trim())
                    .filter(|x| !x.is_empty())
                    .any(|pat| o.eq_ignore_ascii_case(pat))
            });
            if excluded {
                return false;
            }
        }

        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PresetParamSpec {
    pub name: String,
    #[serde(default)]
    pub fallback_names: Vec<String>,
    pub value: String,
    #[serde(rename = "type", default = "default_xsd_string")]
    pub xsd_type: String,
    #[serde(default)]
    pub skip_if_empty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PresetAction {
    SetParams {
        parameters: Vec<PresetParamSpec>,
    },
    Refresh {
        #[serde(default)]
        parameters: Vec<String>,
    },
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ProvisioningPresetRow {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub priority: i32,
    pub is_active: bool,
    pub events: serde_json::Value,
    pub match_filter: serde_json::Value,
    pub cooldown_secs: i32,
    pub force_on_bootstrap: bool,
    pub actions: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvisioningPreset {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub priority: i32,
    pub is_active: bool,
    pub events: Vec<String>,
    pub match_filter: PresetMatchFilter,
    pub cooldown_secs: i32,
    pub force_on_bootstrap: bool,
    pub actions: Vec<PresetAction>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<ProvisioningPresetRow> for ProvisioningPreset {
    fn from(row: ProvisioningPresetRow) -> Self {
        let events = serde_json::from_value::<Vec<String>>(row.events).unwrap_or_default();
        let match_filter =
            serde_json::from_value::<PresetMatchFilter>(row.match_filter).unwrap_or_default();
        let actions = serde_json::from_value::<Vec<PresetAction>>(row.actions).unwrap_or_default();
        Self {
            id: row.id,
            name: row.name,
            description: row.description,
            priority: row.priority,
            is_active: row.is_active,
            events,
            match_filter,
            cooldown_secs: row.cooldown_secs,
            force_on_bootstrap: row.force_on_bootstrap,
            actions,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetErrorSample {
    pub serial_number: String,
    pub manufacturer: Option<String>,
    pub product_class: Option<String>,
    pub error: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PresetRuntimeStats {
    pub applied_count: u64,
    pub failed_count: u64,
    pub last_applied_at: Option<DateTime<Utc>>,
    pub recent_errors: Vec<PresetErrorSample>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProvisioningPresetWithStats {
    #[serde(flatten)]
    pub preset: ProvisioningPreset,
    pub stats: PresetRuntimeStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedPresetRpc {
    SetParams {
        preset_id: i64,
        preset_name: String,
        attempts: Vec<(usize, Vec<(String, String, String)>)>,
        mark_preset_done: bool,
    },
    Refresh {
        preset_id: i64,
        preset_name: String,
        custom_params: Vec<String>,
        mark_preset_done: bool,
    },
}

#[derive(Debug, Clone, Default)]
struct PresetRunState {
    last_success: Option<Instant>,
    last_failure: Option<Instant>,
    consecutive_failures: u32,
}

#[derive(Debug, Clone, Default)]
struct PresetStatsInner {
    applied_count: u64,
    failed_count: u64,
    last_applied_at: Option<DateTime<Utc>>,
    recent_errors: VecDeque<PresetErrorSample>,
}

#[derive(Debug, Default)]
pub struct PresetStore {
    presets: RwLock<Vec<ProvisioningPreset>>,
    runs: DashMap<(String, i64), PresetRunState>,
    stats: DashMap<i64, PresetStatsInner>,
    learned_variants: DashMap<(i64, String, String, String), usize>,
}

pub fn normalize_and_validate_events(events: &[String]) -> Result<Vec<String>, String> {
    if events.is_empty() {
        return Err("events minimal berisi 1 event trigger".to_string());
    }
    let mut out = Vec::with_capacity(events.len());
    let mut seen = HashSet::new();
    for raw in events {
        let norm = raw.trim().to_ascii_uppercase();
        let canonical = match norm.as_str() {
            "ON_NEW" => "ON_NEW",
            "0 BOOTSTRAP" => "0 BOOTSTRAP",
            "1 BOOT" => "1 BOOT",
            "2 PERIODIC" => "2 PERIODIC",
            "4 VALUE CHANGE" => "4 VALUE CHANGE",
            "6 CONNECTION REQUEST" => "6 CONNECTION REQUEST",
            "7 TRANSFER COMPLETE" => "7 TRANSFER COMPLETE",
            "*" | "ANY" => "*",
            other => return Err(format!("Event trigger tidak dikenal: {other}")),
        };
        if seen.insert(canonical) {
            out.push(canonical.to_string());
        }
    }
    Ok(out)
}

pub fn validate_actions(actions: &[PresetAction]) -> Result<(), String> {
    if actions.is_empty() {
        return Err("actions minimal berisi 1 aksi (SET_PARAMS atau REFRESH)".to_string());
    }
    for action in actions {
        if let PresetAction::SetParams { parameters } = action {
            if parameters.is_empty() {
                return Err("Aksi SET_PARAMS wajib memiliki minimal 1 parameter".to_string());
            }
            if parameters.iter().any(|p| p.name.trim().is_empty()) {
                return Err("Nama parameter pada SET_PARAMS tidak boleh kosong".to_string());
            }
        }
    }
    Ok(())
}

fn events_match(preset_events: &[String], inform_events: &[String], is_new: bool) -> bool {
    for ev in preset_events {
        let upper = ev.trim().to_ascii_uppercase();
        if upper == "*" || upper == "ANY" {
            return true;
        }
        if upper == "ON_NEW" && is_new {
            return true;
        }
        if inform_events
            .iter()
            .any(|ie| ie.trim().eq_ignore_ascii_case(&upper))
        {
            return true;
        }
    }
    false
}

fn expand_placeholders(
    input: &str,
    inform: &InformData,
    settings: &AcsSettings,
    cfg: &Config,
) -> String {
    let root = match inform.telemetry.data_model {
        DataModel::Tr181 => "Device",
        DataModel::Tr098 => "InternetGatewayDevice",
    };
    let conn_user = if !settings.conn_req_username.trim().is_empty() {
        settings.conn_req_username.trim()
    } else {
        cfg.conn_req_username.trim()
    };
    let conn_pass = if !settings.conn_req_password.is_empty() {
        settings.conn_req_password.as_str()
    } else {
        cfg.conn_req_password.as_str()
    };

    input
        .replace("{root}", root)
        .replace("{inform_interval}", &settings.inform_interval.max(10).to_string())
        .replace("{cwmp_username}", &settings.cwmp_username)
        .replace("{cwmp_password}", &settings.cwmp_password)
        .replace("{conn_req_username}", conn_user)
        .replace("{conn_req_password}", conn_pass)
        .replace("{serial_number}", &inform.serial_number)
        .replace("{oui}", inform.oui.as_deref().unwrap_or(""))
        .replace("{product_class}", inform.product_class.as_deref().unwrap_or(""))
}

fn extract_cap_key(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("{cap:") {
        return rest.strip_suffix('}').map(str::trim).filter(|s| !s.is_empty());
    }
    if let Some(rest) = trimmed.strip_prefix("@cap:") {
        let k = rest.trim();
        if !k.is_empty() {
            return Some(k);
        }
    }
    None
}

fn push_unique_path(out: &mut Vec<String>, candidate: String) {
    let trimmed = candidate.trim().to_string();
    if !trimmed.is_empty() && !out.contains(&trimmed) {
        out.push(trimmed);
    }
}

fn resolve_param_candidates(
    spec: &PresetParamSpec,
    inform: &InformData,
    profile: Option<&DeviceProfile>,
    settings: &AcsSettings,
    cfg: &Config,
) -> Vec<String> {
    let mut out = Vec::new();

    if let Some(cap_key) = extract_cap_key(&spec.name) {
        if let Some(prof) = profile {
            for p in prof.capability_paths(cap_key) {
                push_unique_path(&mut out, expand_placeholders(&p, inform, settings, cfg));
            }
        }
        for fb in &spec.fallback_names {
            if let Some(fb_cap) = extract_cap_key(fb) {
                if let Some(prof) = profile {
                    for p in prof.capability_paths(fb_cap) {
                        push_unique_path(&mut out, expand_placeholders(&p, inform, settings, cfg));
                    }
                }
                for b in builtin_capability_fallbacks(fb_cap, inform.telemetry.data_model) {
                    push_unique_path(&mut out, b.to_string());
                }
            } else {
                push_unique_path(&mut out, expand_placeholders(fb, inform, settings, cfg));
            }
        }
        for b in builtin_capability_fallbacks(cap_key, inform.telemetry.data_model) {
            push_unique_path(&mut out, b.to_string());
        }
    } else {
        push_unique_path(
            &mut out,
            expand_placeholders(&spec.name, inform, settings, cfg),
        );
        for fb in &spec.fallback_names {
            if let Some(fb_cap) = extract_cap_key(fb) {
                if let Some(prof) = profile {
                    for p in prof.capability_paths(fb_cap) {
                        push_unique_path(&mut out, expand_placeholders(&p, inform, settings, cfg));
                    }
                }
                for b in builtin_capability_fallbacks(fb_cap, inform.telemetry.data_model) {
                    push_unique_path(&mut out, b.to_string());
                }
            } else {
                push_unique_path(&mut out, expand_placeholders(fb, inform, settings, cfg));
            }
        }
    }

    out
}

pub fn software_major(sw: Option<&str>) -> String {
    let Some(s) = sw.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let head = s.split('.').next().unwrap_or(s);
    head.chars().take(8).collect::<String>().to_ascii_lowercase()
}

impl PresetStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_learned_variant(
        &self,
        preset_id: i64,
        mfg: Option<&str>,
        pc: Option<&str>,
        sw: Option<&str>,
        variant_idx: usize,
    ) {
        if self.learned_variants.len() >= 50_000 {
            self.learned_variants.clear();
        }
        let key = (
            preset_id,
            mfg.unwrap_or_default().trim().to_ascii_lowercase(),
            pc.unwrap_or_default().trim().to_ascii_lowercase(),
            software_major(sw),
        );
        self.learned_variants.insert(key, variant_idx);
    }

    pub fn invalidate_learned_variants_for_preset(&self, preset_id: i64) {
        self.learned_variants.retain(|k, _| k.0 != preset_id);
    }

    pub fn invalidate_all_learned_variants(&self) {
        self.learned_variants.clear();
    }

    pub async fn load_from_db(&self, pool: &PgPool) -> Result<(), sqlx::Error> {
        let rows = sqlx::query_as::<_, ProvisioningPresetRow>(
            "SELECT id, name, description, priority, is_active, events, match_filter,
                    cooldown_secs, force_on_bootstrap, actions, created_at, updated_at
             FROM provisioning_presets
             WHERE is_active = TRUE
             ORDER BY priority DESC, id ASC",
        )
        .fetch_all(pool)
        .await?;

        let parsed: Vec<ProvisioningPreset> = rows.into_iter().map(ProvisioningPreset::from).collect();
        if let Ok(mut guard) = self.presets.write() {
            *guard = parsed;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn set_presets_for_test(&self, presets: Vec<ProvisioningPreset>) {
        if let Ok(mut guard) = self.presets.write() {
            *guard = presets;
        }
    }

    pub fn plan_session_actions(
        &self,
        inform: &InformData,
        is_new: bool,
        profile: Option<&DeviceProfile>,
        settings: &AcsSettings,
        cfg: &Config,
    ) -> VecDeque<PlannedPresetRpc> {
        let presets = match self.presets.read() {
            Ok(g) => g.clone(),
            Err(_) => return VecDeque::new(),
        };

        let is_bootstrap = is_new || inform.has_event("0 BOOTSTRAP");
        let is_boot = inform.has_event("1 BOOT");
        let mut out = VecDeque::new();

        for preset in presets {
            if !preset.is_active {
                continue;
            }
            if !events_match(&preset.events, &inform.events, is_new) {
                continue;
            }
            if !preset.match_filter.matches(
                inform.oui.as_deref(),
                inform.manufacturer.as_deref(),
                inform.product_class.as_deref(),
                inform.telemetry.data_model,
            ) {
                continue;
            }

            if let Some(run_state) = self.runs.get(&(inform.serial_number.clone(), preset.id)) {
                if run_state.consecutive_failures > 0 && !is_bootstrap {
                    if let Some(last_fail) = run_state.last_failure {
                        let shift = (run_state.consecutive_failures - 1).min(4);
                        let backoff_secs = (3600u64.saturating_mul(1u64 << shift)).min(86_400);
                        if last_fail.elapsed() < Duration::from_secs(backoff_secs) {
                            continue;
                        }
                    }
                }

                if let Some(last_ok) = run_state.last_success {
                    let elapsed = last_ok.elapsed();
                    let should_run = if preset.cooldown_secs == 0 {
                        true
                    } else if preset.cooldown_secs > 0 {
                        let cd = Duration::from_secs(preset.cooldown_secs as u64);
                        elapsed >= cd
                            || (preset.force_on_bootstrap
                                && (is_bootstrap
                                    || (is_boot && elapsed >= Duration::from_secs(30))))
                    } else {
                        // cooldown_secs < 0 => once per ONT
                        preset.force_on_bootstrap && is_bootstrap
                    };
                    if !should_run {
                        continue;
                    }
                }
            }

            let mut preset_rpcs = Vec::new();
            for action in &preset.actions {
                match action {
                    PresetAction::SetParams { parameters } => {
                        struct ResolvedParam {
                            candidates: Vec<String>,
                            value: String,
                            xsd_type: String,
                        }
                        let mut resolved = Vec::new();
                        for p in parameters {
                            let val = expand_placeholders(&p.value, inform, settings, cfg);
                            if p.skip_if_empty && val.trim().is_empty() {
                                continue;
                            }
                            let candidates =
                                resolve_param_candidates(p, inform, profile, settings, cfg);
                            if candidates.is_empty() {
                                continue;
                            }
                            let xsd_type = if p.xsd_type.trim().is_empty() {
                                default_xsd_string()
                            } else {
                                p.xsd_type.trim().to_string()
                            };
                            resolved.push(ResolvedParam {
                                candidates,
                                value: val,
                                xsd_type,
                            });
                        }
                        if !resolved.is_empty() {
                            let max_variants = resolved
                                .iter()
                                .map(|r| r.candidates.len())
                                .max()
                                .unwrap_or(1)
                                .min(6);
                            let mut attempts: Vec<(usize, Vec<(String, String, String)>)> =
                                Vec::with_capacity(max_variants);
                            for v in 0..max_variants {
                                let attempt_params: Vec<(String, String, String)> = resolved
                                    .iter()
                                    .map(|r| {
                                        let path = r
                                            .candidates
                                            .get(v)
                                            .or_else(|| r.candidates.last())
                                            .cloned()
                                            .unwrap_or_default();
                                        (path, r.value.clone(), r.xsd_type.clone())
                                    })
                                    .collect();
                                if !attempts.iter().any(|(_, existing)| existing == &attempt_params) {
                                    attempts.push((v, attempt_params));
                                }
                            }

                            let learned_key = (
                                preset.id,
                                inform
                                    .manufacturer
                                    .as_deref()
                                    .unwrap_or_default()
                                    .trim()
                                    .to_ascii_lowercase(),
                                inform
                                    .product_class
                                    .as_deref()
                                    .unwrap_or_default()
                                    .trim()
                                    .to_ascii_lowercase(),
                                software_major(inform.telemetry.software_version.as_deref()),
                            );
                            if let Some(learned_idx) = self.learned_variants.get(&learned_key).map(|r| *r) {
                                if let Some(pos) = attempts.iter().position(|(idx, _)| *idx == learned_idx) {
                                    if pos > 0 {
                                        let chosen = attempts.remove(pos);
                                        attempts.insert(0, chosen);
                                    }
                                }
                            }

                            if !attempts.is_empty() {
                                preset_rpcs.push(PlannedPresetRpc::SetParams {
                                    preset_id: preset.id,
                                    preset_name: preset.name.clone(),
                                    attempts,
                                    mark_preset_done: false,
                                });
                            }
                        }
                    }
                    PresetAction::Refresh { parameters } => {
                        let custom_params: Vec<String> = parameters
                            .iter()
                            .map(|p| expand_placeholders(p, inform, settings, cfg))
                            .filter(|s| !s.trim().is_empty())
                            .collect();
                        preset_rpcs.push(PlannedPresetRpc::Refresh {
                            preset_id: preset.id,
                            preset_name: preset.name.clone(),
                            custom_params,
                            mark_preset_done: false,
                        });
                    }
                }
            }

            if let Some(last) = preset_rpcs.last_mut() {
                match last {
                    PlannedPresetRpc::SetParams { mark_preset_done, .. }
                    | PlannedPresetRpc::Refresh { mark_preset_done, .. } => {
                        *mark_preset_done = true;
                    }
                }
            }

            for rpc in preset_rpcs {
                if out.len() >= MAX_RPCS_PER_SESSION {
                    break;
                }
                out.push_back(rpc);
            }
            if out.len() >= MAX_RPCS_PER_SESSION {
                break;
            }
        }

        out
    }

    pub fn record_success(&self, sn: &str, preset_id: i64) {
        self.runs
            .entry((sn.to_string(), preset_id))
            .and_modify(|s| {
                s.last_success = Some(Instant::now());
                s.consecutive_failures = 0;
            })
            .or_insert_with(|| PresetRunState {
                last_success: Some(Instant::now()),
                last_failure: None,
                consecutive_failures: 0,
            });

        self.stats
            .entry(preset_id)
            .and_modify(|st| {
                st.applied_count += 1;
                st.last_applied_at = Some(Utc::now());
            })
            .or_insert_with(|| PresetStatsInner {
                applied_count: 1,
                failed_count: 0,
                last_applied_at: Some(Utc::now()),
                recent_errors: VecDeque::new(),
            });
    }

    pub fn record_failure(
        &self,
        sn: &str,
        preset_id: i64,
        manufacturer: Option<&str>,
        product_class: Option<&str>,
        error: &str,
    ) {
        self.runs
            .entry((sn.to_string(), preset_id))
            .and_modify(|s| {
                s.last_failure = Some(Instant::now());
                s.consecutive_failures = s.consecutive_failures.saturating_add(1);
            })
            .or_insert_with(|| PresetRunState {
                last_success: None,
                last_failure: Some(Instant::now()),
                consecutive_failures: 1,
            });

        let sample = PresetErrorSample {
            serial_number: sn.to_string(),
            manufacturer: manufacturer.map(ToString::to_string),
            product_class: product_class.map(ToString::to_string),
            error: error.to_string(),
            at: Utc::now(),
        };

        self.stats
            .entry(preset_id)
            .and_modify(|st| {
                st.failed_count += 1;
                if st.recent_errors.len() >= MAX_RECENT_ERRORS {
                    st.recent_errors.pop_front();
                }
                st.recent_errors.push_back(sample.clone());
            })
            .or_insert_with(|| {
                let mut q = VecDeque::new();
                q.push_back(sample);
                PresetStatsInner {
                    applied_count: 0,
                    failed_count: 1,
                    last_applied_at: None,
                    recent_errors: q,
                }
            });
    }

    pub fn invalidate_preset_runs(&self, preset_id: i64) {
        self.runs.retain(|(_, pid), _| *pid != preset_id);
        self.invalidate_learned_variants_for_preset(preset_id);
    }

    pub fn invalidate_runs_for_placeholder(&self, needle: &str) {
        let matching_ids: Vec<i64> = match self.presets.read() {
            Ok(guard) => guard
                .iter()
                .filter(|p| {
                    p.actions.iter().any(|a| match a {
                        PresetAction::SetParams { parameters } => parameters.iter().any(|sp| {
                            sp.name.contains(needle)
                                || sp.value.contains(needle)
                                || sp.fallback_names.iter().any(|f| f.contains(needle))
                        }),
                        PresetAction::Refresh { parameters } => {
                            parameters.iter().any(|s| s.contains(needle))
                        }
                    })
                })
                .map(|p| p.id)
                .collect(),
            Err(_) => return,
        };

        if matching_ids.is_empty() {
            return;
        }
        self.runs.retain(|(_, pid), _| !matching_ids.contains(pid));
    }

    pub fn forget_device(&self, sn: &str) {
        self.runs.retain(|(dev_sn, _), _| dev_sn != sn);
    }

    pub fn stats_for(&self, preset_id: i64) -> PresetRuntimeStats {
        self.stats
            .get(&preset_id)
            .map(|st| PresetRuntimeStats {
                applied_count: st.applied_count,
                failed_count: st.failed_count,
                last_applied_at: st.last_applied_at,
                recent_errors: st.recent_errors.iter().cloned().collect(),
            })
            .unwrap_or_default()
    }

    pub fn spawn_reaper(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(3600));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if self.runs.len() > RUN_REAPER_THRESHOLD {
                    let cutoff = Duration::from_secs(RUN_RETENTION_SECS);
                    self.runs.retain(|_, st| {
                        let ok_recent = st.last_success.is_some_and(|t| t.elapsed() < cutoff);
                        let fail_recent = st.last_failure.is_some_and(|t| t.elapsed() < cutoff);
                        ok_recent || fail_recent
                    });
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn test_cfg() -> Config {
        Config {
            database_url: String::new(),
            bind_addr: "127.0.0.1:0".to_string(),
            ui_bind_addr: None,
            dashboard_dir: "dashboard".to_string(),
            api_key: "test".to_string(),
            cwmp_username: String::new(),
            cwmp_password: String::new(),
            conn_req_username: "env_cr".to_string(),
            conn_req_password: "env_pw".to_string(),
            inform_interval: 300,
            debug_cwmp: false,
            buffer_flush_interval_secs: 30,
            conn_req_timeout_secs: 10,
            cors_allow_origin: "*".to_string(),
            allow_loopback_conn_req: false,
            db_max_connections: 20,
            task_retention_days: 30,
            openrouter_api_key: None,
            openrouter_base_url: "https://openrouter.ai/api/v1".to_string(),
            openrouter_default_model: "google/gemini-2.5-flash".to_string(),
        }
    }

    fn test_settings(interval: i32, cr_user: &str, cr_pass: &str) -> AcsSettings {
        AcsSettings {
            cwmp_username: "acs".to_string(),
            cwmp_password: "secret".to_string(),
            conn_req_username: cr_user.to_string(),
            conn_req_password: cr_pass.to_string(),
            inform_interval: interval,
            updated_at: Utc::now(),
        }
    }

    fn test_inform(sn: &str, mfg: &str, pc: &str, dm: DataModel, events: &[&str]) -> InformData {
        let mut inf = InformData {
            manufacturer: Some(mfg.to_string()),
            oui: Some("001E73".to_string()),
            product_class: Some(pc.to_string()),
            serial_number: sn.to_string(),
            events: events.iter().map(|s| s.to_string()).collect(),
            max_envelopes: 1,
            current_time: None,
            retry_count: 0,
            parameters: HashMap::new(),
            telemetry: Default::default(),
        };
        inf.telemetry.data_model = dm;
        inf
    }

    #[test]
    fn match_filter_handles_include_exclude_and_data_model() {
        let filter = PresetMatchFilter {
            data_model: Some("TR-098".to_string()),
            exclude_manufacturers: vec![
                "ZIONCOM".to_string(),
                "RAISECOM".to_string(),
                "Huawei".to_string(),
            ],
            ..Default::default()
        };

        assert!(filter.matches(Some("001E73"), Some("ZTE"), Some("F609"), DataModel::Tr098));
        assert!(!filter.matches(Some("00259E"), Some("Huawei Technologies Co., Ltd"), Some("HG8245H"), DataModel::Tr098));
        assert!(!filter.matches(Some("001E73"), Some("ZIONCOM"), Some("EX200"), DataModel::Tr098));
        assert!(!filter.matches(Some("001E73"), Some("ZTE"), Some("F670L"), DataModel::Tr181));
    }

    #[test]
    fn plans_placeholders_and_skip_if_empty() {
        let store = PresetStore::new();
        store.set_presets_for_test(vec![ProvisioningPreset {
            id: 1,
            name: "Inform + ConnReq".to_string(),
            description: String::new(),
            priority: 200,
            is_active: true,
            events: vec!["ON_NEW".to_string(), "0 BOOTSTRAP".to_string()],
            match_filter: PresetMatchFilter::default(),
            cooldown_secs: 86400,
            force_on_bootstrap: true,
            actions: vec![PresetAction::SetParams {
                parameters: vec![
                    PresetParamSpec {
                        name: "{root}.ManagementServer.PeriodicInformInterval".to_string(),
                        fallback_names: Vec::new(),
                        value: "{inform_interval}".to_string(),
                        xsd_type: "xsd:unsignedInt".to_string(),
                        skip_if_empty: false,
                    },
                    PresetParamSpec {
                        name: "{root}.ManagementServer.ConnectionRequestUsername".to_string(),
                        fallback_names: Vec::new(),
                        value: "{conn_req_username}".to_string(),
                        xsd_type: "xsd:string".to_string(),
                        skip_if_empty: true,
                    },
                ],
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }]);

        let cfg = test_cfg();
        let settings = test_settings(600, "bbn", "bbnet");
        let inform = test_inform("ZTEG123", "ZTE", "F609", DataModel::Tr181, &["0 BOOTSTRAP"]);

        let plan = store.plan_session_actions(&inform, false, None, &settings, &cfg);
        assert_eq!(plan.len(), 1);
        match &plan[0] {
            PlannedPresetRpc::SetParams {
                attempts,
                mark_preset_done,
                ..
            } => {
                assert!(*mark_preset_done);
                let params = &attempts[0].1;
                assert_eq!(params[0].0, "Device.ManagementServer.PeriodicInformInterval");
                assert_eq!(params[0].1, "600");
                assert_eq!(params[1].0, "Device.ManagementServer.ConnectionRequestUsername");
                assert_eq!(params[1].1, "bbn");
            }
            _ => panic!("expected SetParams"),
        }

        // If both settings and cfg conn_req_username are empty, skip_if_empty drops it
        let mut empty_cfg = test_cfg();
        empty_cfg.conn_req_username.clear();
        let empty_settings = test_settings(600, "", "");
        let plan2 = store.plan_session_actions(&inform, false, None, &empty_settings, &empty_cfg);
        match &plan2[0] {
            PlannedPresetRpc::SetParams { attempts, .. } => {
                assert_eq!(attempts[0].1.len(), 1);
            }
            _ => panic!("expected SetParams"),
        }
    }

    #[test]
    fn cooldown_and_invalidation_work() {
        let store = PresetStore::new();
        store.set_presets_for_test(vec![ProvisioningPreset {
            id: 10,
            name: "Inform Lock".to_string(),
            description: String::new(),
            priority: 200,
            is_active: true,
            events: vec!["2 PERIODIC".to_string(), "0 BOOTSTRAP".to_string()],
            match_filter: PresetMatchFilter::default(),
            cooldown_secs: 86400,
            force_on_bootstrap: true,
            actions: vec![PresetAction::SetParams {
                parameters: vec![PresetParamSpec {
                    name: "{root}.ManagementServer.PeriodicInformInterval".to_string(),
                    fallback_names: Vec::new(),
                    value: "{inform_interval}".to_string(),
                    xsd_type: "xsd:unsignedInt".to_string(),
                    skip_if_empty: false,
                }],
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }]);

        let cfg = test_cfg();
        let settings = test_settings(300, "bbn", "bbnet");
        let periodic = test_inform("SN1", "ZTE", "F609", DataModel::Tr098, &["2 PERIODIC"]);
        let bootstrap = test_inform("SN1", "ZTE", "F609", DataModel::Tr098, &["0 BOOTSTRAP"]);

        assert_eq!(store.plan_session_actions(&periodic, false, None, &settings, &cfg).len(), 1);
        store.record_success("SN1", 10);

        // Within 86400s cooldown, periodic is skipped
        assert_eq!(store.plan_session_actions(&periodic, false, None, &settings, &cfg).len(), 0);
        // Bootstrap still forces execution
        assert_eq!(store.plan_session_actions(&bootstrap, false, None, &settings, &cfg).len(), 1);

        // Invalidating placeholder clears run history so periodic runs again
        store.invalidate_runs_for_placeholder("{inform_interval}");
        assert_eq!(store.plan_session_actions(&periodic, false, None, &settings, &cfg).len(), 1);
    }

    #[test]
    fn fault_backoff_skips_periodic_until_bootstrap() {
        let store = PresetStore::new();
        store.set_presets_for_test(vec![ProvisioningPreset {
            id: 20,
            name: "UserAdmin".to_string(),
            description: String::new(),
            priority: 100,
            is_active: true,
            events: vec!["2 PERIODIC".to_string(), "0 BOOTSTRAP".to_string()],
            match_filter: PresetMatchFilter::default(),
            cooldown_secs: 0,
            force_on_bootstrap: true,
            actions: vec![PresetAction::Refresh { parameters: vec![] }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }]);

        let cfg = test_cfg();
        let settings = test_settings(300, "", "");
        let periodic = test_inform("SN2", "ZTE", "F609", DataModel::Tr098, &["2 PERIODIC"]);
        let bootstrap = test_inform("SN2", "ZTE", "F609", DataModel::Tr098, &["0 BOOTSTRAP"]);

        store.record_failure("SN2", 20, Some("ZTE"), Some("F609"), "9005: Invalid param");
        assert_eq!(store.plan_session_actions(&periodic, false, None, &settings, &cfg).len(), 0);
        assert_eq!(store.plan_session_actions(&bootstrap, false, None, &settings, &cfg).len(), 1);
        assert_eq!(store.stats_for(20).failed_count, 1);
    }

    #[test]
    fn deserializes_seeded_preset_actions() {
        let raw = r#"[
            {
                "type": "SET_PARAMS",
                "parameters": [
                    {
                        "name": "{root}.ManagementServer.PeriodicInformEnable",
                        "value": "true",
                        "type": "xsd:boolean",
                        "skip_if_empty": false
                    }
                ]
            },
            {
                "type": "REFRESH",
                "parameters": []
            }
        ]"#;
        let actions: Vec<PresetAction> = serde_json::from_str(raw).expect("valid seeded json");
        assert_eq!(actions.len(), 2);
        assert!(validate_actions(&actions).is_ok());
    }

    #[test]
    fn capability_resolution_and_learned_variant_reordering_work() {
        let store = PresetStore::new();
        store.set_presets_for_test(vec![ProvisioningPreset {
            id: 30,
            name: "Universal User".to_string(),
            description: String::new(),
            priority: 100,
            is_active: true,
            events: vec!["0 BOOTSTRAP".to_string()],
            match_filter: PresetMatchFilter::default(),
            cooldown_secs: 86400,
            force_on_bootstrap: true,
            actions: vec![PresetAction::SetParams {
                parameters: vec![PresetParamSpec {
                    name: "{cap:web_user_password}".to_string(),
                    fallback_names: vec!["InternetGatewayDevice.Custom.UserPass".to_string()],
                    value: "user1234".to_string(),
                    xsd_type: "xsd:string".to_string(),
                    skip_if_empty: false,
                }],
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }]);

        let mut prof = DeviceProfile {
            id: 1,
            name: "ZTE".to_string(),
            oui: None,
            manufacturer: Some("ZTE".to_string()),
            product_class: None,
            priority: 50,
            data_model: "TR-098".to_string(),
            param_map: Default::default(),
            refresh_paths: Vec::new(),
            is_active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        prof.param_map.capabilities.insert(
            "web_user_password".to_string(),
            vec!["InternetGatewayDevice.Profile.UserPass".to_string()],
        );

        let cfg = test_cfg();
        let settings = test_settings(300, "", "");
        let mut inf_v7 = test_inform("SN_V7", "ZTE", "F609", DataModel::Tr098, &["0 BOOTSTRAP"]);
        inf_v7.telemetry.software_version = Some("V7.0.10P1T11".to_string());

        let plan = store.plan_session_actions(&inf_v7, false, Some(&prof), &settings, &cfg);
        let attempts = match &plan[0] {
            PlannedPresetRpc::SetParams { attempts, .. } => attempts.clone(),
            _ => panic!("expected SetParams"),
        };
        assert_eq!(attempts[0].1[0].0, "InternetGatewayDevice.Profile.UserPass");
        assert_eq!(attempts[1].1[0].0, "InternetGatewayDevice.Custom.UserPass");
        assert!(attempts.len() >= 3);

        // Learn variant 2 for F609 V7, should reorder to index 0 for V7, but NOT for V9
        store.record_learned_variant(30, Some("ZTE"), Some("F609"), Some("V7.0.10P1T11"), 2);
        let plan_v7 = store.plan_session_actions(&inf_v7, false, Some(&prof), &settings, &cfg);
        match &plan_v7[0] {
            PlannedPresetRpc::SetParams { attempts, .. } => {
                assert_eq!(attempts[0].0, 2);
            }
            _ => panic!("expected SetParams"),
        }

        let mut inf_v9 = test_inform("SN_V9", "ZTE", "F609", DataModel::Tr098, &["0 BOOTSTRAP"]);
        inf_v9.telemetry.software_version = Some("V9.0.11P1N84A".to_string());
        let plan_v9 = store.plan_session_actions(&inf_v9, false, Some(&prof), &settings, &cfg);
        match &plan_v9[0] {
            PlannedPresetRpc::SetParams { attempts, .. } => {
                assert_eq!(attempts[0].0, 0);
            }
            _ => panic!("expected SetParams"),
        }
    }
}
