use std::collections::HashMap;

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::profiles::{expand_wlan_template, path_matches, DeviceProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataModel {
    #[default]
    Tr098,
    Tr181,
}

#[derive(Debug, Clone, Default)]
pub struct ExtractedTelemetry {
    pub software_version: Option<String>,
    pub connection_request_url: Option<String>,
    pub connection_request_username: Option<String>,
    pub connection_request_password: Option<String>,
    pub ip_address: Option<String>,
    pub rx_power: Option<f32>,
    pub tx_power: Option<f32>,
    pub temperature: Option<f32>,
    pub ssid_1: Option<String>,
    pub pppoe_username: Option<String>,
    pub data_model: DataModel,
    pub extra_params: Map<String, Value>,
}

#[derive(Debug, Clone, Default)]
pub struct InformData {
    pub manufacturer: Option<String>,
    pub oui: Option<String>,
    pub product_class: Option<String>,
    pub serial_number: String,
    pub events: Vec<String>,
    pub max_envelopes: u32,
    pub current_time: Option<String>,
    pub retry_count: u32,
    pub parameters: HashMap<String, String>,
    pub telemetry: ExtractedTelemetry,
}

impl InformData {
    pub fn has_event(&self, code: &str) -> bool {
        self.events.iter().any(|e| e.trim() == code)
    }
}

#[derive(Debug, Clone, Default)]
pub struct CwmpFault {
    pub soap_fault_code: Option<String>,
    pub soap_fault_string: Option<String>,
    pub cwmp_fault_code: Option<String>,
    pub cwmp_fault_string: Option<String>,
    pub param_faults: Vec<(String, String, String)>,
}

impl CwmpFault {
    pub fn summary(&self) -> String {
        let code = self
            .cwmp_fault_code
            .as_deref()
            .or(self.soap_fault_code.as_deref())
            .unwrap_or("UNKNOWN");
        let msg = self
            .cwmp_fault_string
            .as_deref()
            .or(self.soap_fault_string.as_deref())
            .unwrap_or("CWMP Fault");
        if self.param_faults.is_empty() {
            format!("{code}: {msg}")
        } else {
            let details: Vec<String> = self
                .param_faults
                .iter()
                .map(|(p, c, s)| format!("{p} => {c}: {s}"))
                .collect();
            format!("{code}: {msg} [{}]", details.join("; "))
        }
    }

    pub fn is_retryable_param_fault(&self, param_name: &str) -> bool {
        if self.cwmp_fault_code.as_deref() == Some("9005") {
            return true;
        }
        self.param_faults.iter().any(|(p, c, _)| {
            matches!(c.as_str(), "9005" | "9007" | "9008")
                && (p.eq_ignore_ascii_case(param_name) || p.is_empty())
        })
    }

    pub fn is_retryable_preset_fault(&self) -> bool {
        if matches!(
            self.cwmp_fault_code.as_deref(),
            Some("9005" | "9007" | "9008")
        ) {
            return true;
        }
        self.param_faults
            .iter()
            .any(|(_, c, _)| matches!(c.as_str(), "9005" | "9007" | "9008"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterInfo {
    pub name: String,
    pub writable: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum CwmpBody {
    Inform(InformData),
    SetParameterValuesResponse {
        status: i32,
    },
    GetParameterValuesResponse {
        parameters: HashMap<String, String>,
        telemetry: ExtractedTelemetry,
    },
    GetParameterNamesResponse {
        parameters: Vec<ParameterInfo>,
    },
    RebootResponse,
    TransferComplete {
        command_key: String,
    },
    Fault(CwmpFault),
    Unknown(String),
}

#[derive(Debug, Clone)]
pub struct CwmpEnvelope {
    pub cwmp_id: Option<String>,
    pub cwmp_ns: String,
    pub body: CwmpBody,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("XML parse error: {0}")]
    Xml(String),
    #[error("Missing SOAP Body")]
    MissingBody,
    #[error("Missing SerialNumber in Inform")]
    MissingSerialNumber,
}

/// Sanitize raw CPE XML bytes:
/// - Lossy UTF-8 decode + strip UTF-8 BOM
/// - Strip illegal XML 1.0 control characters (0x00..0x08, 0x0B, 0x0C, 0x0E..0x1F, 0x7F)
/// - Escape bare `&` not followed by a valid XML entity
pub fn sanitize_xml(raw: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(raw);
    let trimmed = lossy.strip_prefix('\u{FEFF}').unwrap_or(&lossy);

    let mut clean = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        let code = ch as u32;
        if matches!(code, 0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0x7F) {
            continue;
        }
        clean.push(ch);
    }

    escape_bare_ampersands(&clean)
}

fn escape_bare_ampersands(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut in_cdata = false;
    while i < bytes.len() {
        if !in_cdata && input[i..].starts_with("<![CDATA[") {
            out.push_str("<![CDATA[");
            i += 9;
            in_cdata = true;
            continue;
        }
        if in_cdata {
            if input[i..].starts_with("]]>") {
                out.push_str("]]>");
                i += 3;
                in_cdata = false;
                continue;
            }
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'&' {
            let rest = &input[i..];
            if is_valid_entity_prefix(rest) {
                out.push('&');
            } else {
                out.push_str("&amp;");
            }
            i += 1;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_valid_entity_prefix(s: &str) -> bool {
    if s.starts_with("&amp;")
        || s.starts_with("&lt;")
        || s.starts_with("&gt;")
        || s.starts_with("&quot;")
        || s.starts_with("&apos;")
    {
        return true;
    }
    if let Some(after_hash) = s.strip_prefix("&#") {
        let end = after_hash.find(';');
        if let Some(idx) = end {
            if idx > 0 && idx <= 8 {
                let inner = &after_hash[..idx];
                if let Some(hex) = inner.strip_prefix('x').or_else(|| inner.strip_prefix('X')) {
                    return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
                }
                return inner.chars().all(|c| c.is_ascii_digit());
            }
        }
    }
    false
}

fn local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    match s.rsplit_once(':') {
        Some((_, local)) => local.to_string(),
        None => s.into_owned(),
    }
}

pub fn parse_cwmp_message(raw: &[u8]) -> Result<CwmpEnvelope, ParseError> {
    let xml = sanitize_xml(raw);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    reader.config_mut().check_end_names = false;

    let mut cwmp_id: Option<String> = None;
    let mut cwmp_ns = "urn:dslforum-org:cwmp-1-0".to_string();

    let mut in_header = false;
    let mut in_body = false;
    let mut current_op: Option<String> = None;

    let mut inform = InformData {
        max_envelopes: 1,
        ..Default::default()
    };
    let mut gpv_params: HashMap<String, String> = HashMap::new();
    let mut gpn_params: Vec<ParameterInfo> = Vec::new();
    let mut spv_status: i32 = 0;
    let mut fault = CwmpFault::default();
    let mut transfer_command_key = String::new();

    let mut in_device_id = false;
    let mut in_event_struct = false;
    let mut in_param_struct = false;
    let mut in_param_info_struct = false;
    let mut current_param_name: Option<String> = None;
    let mut current_param_val: Option<String> = None;
    let mut current_info_name: Option<String> = None;
    let mut current_info_writable = false;
    let mut current_tag = String::new();
    let mut current_text = String::new();
    let mut in_spv_fault = false;
    let mut spv_fault_param = String::new();
    let mut spv_fault_code = String::new();
    let mut spv_fault_str = String::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => {
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref());
                    if key.starts_with("xmlns") {
                        let val = String::from_utf8_lossy(&attr.value);
                        if val.contains("urn:dslforum-org:cwmp-") {
                            cwmp_ns = val.into_owned();
                        }
                    }
                }

                let name = local_name(e.name().as_ref());
                current_tag = name.clone();
                current_text.clear();

                if name.eq_ignore_ascii_case("Header") {
                    in_header = true;
                } else if name.eq_ignore_ascii_case("Body") {
                    in_body = true;
                } else if in_body && current_op.is_none() {
                    current_op = Some(name.clone());
                } else if in_body {
                    match current_op.as_deref() {
                        Some("Inform") => match name.as_str() {
                            "DeviceId" => in_device_id = true,
                            "EventStruct" => in_event_struct = true,
                            "ParameterValueStruct" => {
                                in_param_struct = true;
                                current_param_name = None;
                                current_param_val = None;
                            }
                            _ => {}
                        },
                        Some("GetParameterValuesResponse") => {
                            if name == "ParameterValueStruct" {
                                in_param_struct = true;
                                current_param_name = None;
                                current_param_val = None;
                            }
                        }
                        Some("GetParameterNamesResponse") => {
                            if name == "ParameterInfoStruct" {
                                in_param_info_struct = true;
                                current_info_name = None;
                                current_info_writable = false;
                            }
                        }
                        Some("Fault") => {
                            if name == "SetParameterValuesFault" {
                                in_spv_fault = true;
                                spv_fault_param.clear();
                                spv_fault_code.clear();
                                spv_fault_str.clear();
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let name = local_name(e.name().as_ref());
                if in_body && current_op.is_none() {
                    current_op = Some(name);
                } else if in_param_struct && name == "Value" {
                    current_param_val = Some(String::new());
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    current_text.push_str(&t);
                }
            }
            Ok(Event::CData(e)) => {
                let inner = e.into_inner();
                let t = String::from_utf8_lossy(&inner);
                current_text.push_str(&t);
            }
            Ok(Event::End(e)) => {
                let name = local_name(e.name().as_ref());
                let text = current_text.trim().to_string();
                if in_header && current_tag == "ID" && !text.is_empty() {
                    cwmp_id = Some(text.clone());
                } else if in_body {
                    match current_op.as_deref() {
                        Some("Inform") => {
                            if in_device_id {
                                match current_tag.as_str() {
                                    "Manufacturer" => inform.manufacturer = Some(text),
                                    "OUI" => inform.oui = Some(text),
                                    "ProductClass" => inform.product_class = Some(text),
                                    "SerialNumber" => inform.serial_number = text,
                                    _ => {}
                                }
                            } else if in_event_struct && current_tag == "EventCode" {
                                if !text.is_empty() {
                                    inform.events.push(text);
                                }
                            } else if in_param_struct {
                                match current_tag.as_str() {
                                    "Name" => current_param_name = Some(text),
                                    "Value" => current_param_val = Some(text),
                                    _ => {}
                                }
                            } else {
                                match current_tag.as_str() {
                                    "MaxEnvelopes" => {
                                        inform.max_envelopes = text.parse().unwrap_or(1);
                                    }
                                    "CurrentTime" => inform.current_time = Some(text),
                                    "RetryCount" => {
                                        inform.retry_count = text.parse().unwrap_or(0);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Some("SetParameterValuesResponse") if current_tag == "Status" => {
                            spv_status = text.parse().unwrap_or(0);
                        }
                        Some("GetParameterValuesResponse") if in_param_struct => {
                            match current_tag.as_str() {
                                "Name" => current_param_name = Some(text),
                                "Value" => current_param_val = Some(text),
                                _ => {}
                            }
                        }
                        Some("GetParameterNamesResponse") if in_param_info_struct => {
                            match current_tag.as_str() {
                                "Name" => current_info_name = Some(text),
                                "Writable" => {
                                    current_info_writable = text == "1" || text.eq_ignore_ascii_case("true");
                                }
                                _ => {}
                            }
                        }
                        Some("TransferComplete") if current_tag == "CommandKey" => {
                            transfer_command_key = text;
                        }
                        Some("Fault") => {
                            if in_spv_fault {
                                match current_tag.as_str() {
                                    "ParameterName" => spv_fault_param = text,
                                    "FaultCode" => spv_fault_code = text,
                                    "FaultString" => spv_fault_str = text,
                                    _ => {}
                                }
                            } else {
                                match current_tag.as_str() {
                                    "faultcode" => fault.soap_fault_code = Some(text),
                                    "faultstring" => fault.soap_fault_string = Some(text),
                                    "FaultCode" => fault.cwmp_fault_code = Some(text),
                                    "FaultString" => fault.cwmp_fault_string = Some(text),
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }

                if name.eq_ignore_ascii_case("Header") {
                    in_header = false;
                } else if name.eq_ignore_ascii_case("Body") {
                    in_body = false;
                } else if name == "DeviceId" {
                    in_device_id = false;
                } else if name == "EventStruct" {
                    in_event_struct = false;
                } else if name == "SetParameterValuesFault" && in_spv_fault {
                    if !spv_fault_param.is_empty() || !spv_fault_code.is_empty() {
                        fault.param_faults.push((
                            spv_fault_param.clone(),
                            spv_fault_code.clone(),
                            spv_fault_str.clone(),
                        ));
                    }
                    in_spv_fault = false;
                } else if name == "ParameterInfoStruct" && in_param_info_struct {
                    if let Some(k) = current_info_name.take() {
                        gpn_params.push(ParameterInfo {
                            name: k,
                            writable: current_info_writable,
                        });
                    }
                    in_param_info_struct = false;
                } else if name == "ParameterValueStruct" {
                    if let Some(k) = current_param_name.take() {
                        let v = current_param_val.take().unwrap_or_default();
                        match current_op.as_deref() {
                            Some("Inform") => {
                                inform.parameters.insert(k, v);
                            }
                            Some("GetParameterValuesResponse") => {
                                gpv_params.insert(k, v);
                            }
                            _ => {}
                        }
                    }
                    in_param_struct = false;
                }
                current_tag.clear();
                current_text.clear();
            }
            Err(e) => return Err(ParseError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    let op = current_op.ok_or(ParseError::MissingBody)?;
    let body = match op.as_str() {
        "Inform" => {
            if inform.serial_number.trim().is_empty() {
                return Err(ParseError::MissingSerialNumber);
            }
            inform.telemetry = extract_telemetry(&inform.parameters);
            CwmpBody::Inform(inform)
        }
        "SetParameterValuesResponse" => CwmpBody::SetParameterValuesResponse { status: spv_status },
        "GetParameterValuesResponse" => {
            let telemetry = extract_telemetry(&gpv_params);
            CwmpBody::GetParameterValuesResponse {
                parameters: gpv_params,
                telemetry,
            }
        }
        "GetParameterNamesResponse" => CwmpBody::GetParameterNamesResponse {
            parameters: gpn_params,
        },
        "RebootResponse" => CwmpBody::RebootResponse,
        "TransferComplete" => CwmpBody::TransferComplete {
            command_key: transfer_command_key,
        },
        "Fault" => CwmpBody::Fault(fault),
        other => CwmpBody::Unknown(other.to_string()),
    };

    Ok(CwmpEnvelope {
        cwmp_id,
        cwmp_ns,
        body,
    })
}

pub fn is_sensitive_param_name(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("password") || lower.contains("presharedkey") || lower.contains("keypassphrase")
}

pub fn extract_telemetry(params: &HashMap<String, String>) -> ExtractedTelemetry {
    extract_telemetry_with_profile(params, None)
}

pub fn extract_telemetry_with_profile(
    params: &HashMap<String, String>,
    profile: Option<&DeviceProfile>,
) -> ExtractedTelemetry {
    let mut t = ExtractedTelemetry::default();

    if let Some(prof) = profile {
        let pm = &prof.param_map;
        let ssid_pat = pm.ssid_template.as_deref().map(|s| expand_wlan_template(s, 1));

        for (key, val) in params {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                continue;
            }

            if t.rx_power.is_none() && pm.rx_power.iter().any(|p| path_matches(p, key)) {
                t.rx_power = convert_optical_power(
                    trimmed,
                    pm.rx_power_scale,
                    pm.rx_power_formula.as_deref(),
                    true,
                    key,
                );
            }
            if t.tx_power.is_none() && pm.tx_power.iter().any(|p| path_matches(p, key)) {
                t.tx_power = convert_optical_power(
                    trimmed,
                    pm.tx_power_scale,
                    pm.tx_power_formula.as_deref(),
                    false,
                    key,
                );
            }
            if t.temperature.is_none() && pm.temperature.iter().any(|p| path_matches(p, key)) {
                if let Some(raw_f) = trimmed.parse::<f32>().ok() {
                    t.temperature = Some(match pm.temperature_scale {
                        Some(scale) => raw_f * scale,
                        None => parse_temperature(trimmed).unwrap_or(raw_f),
                    });
                }
            }
            if t.ssid_1.is_none() {
                if let Some(ref pat) = ssid_pat {
                    if path_matches(pat, key) {
                        t.ssid_1 = Some(trimmed.to_string());
                    }
                }
            }
            if t.pppoe_username.is_none()
                && pm.pppoe_username.iter().any(|p| path_matches(p, key))
            {
                t.pppoe_username = Some(trimmed.to_string());
            }
            if t.ip_address.is_none()
                && trimmed != "0.0.0.0"
                && pm.external_ip.iter().any(|p| path_matches(p, key))
            {
                t.ip_address = Some(trimmed.to_string());
            }
            if trimmed != "0.0.0.0"
                && (key.contains("WANPPPConnection.") || key.contains("PPP.Interface."))
                && pm.external_ip.iter().any(|p| path_matches(p, key))
                && !t.extra_params.contains_key("pppoe_ip")
            {
                t.extra_params
                    .insert("pppoe_ip".to_string(), Value::String(trimmed.to_string()));
            }
            for (field_name, patterns) in &pm.custom_fields {
                if patterns.iter().any(|p| path_matches(p, key)) {
                    t.extra_params
                        .insert(field_name.clone(), Value::String(trimmed.to_string()));
                }
            }
        }
    }

    for (key, val) in params {
        if key.starts_with("Device.") {
            t.data_model = DataModel::Tr181;
        }

        let trimmed = val.trim();
        if trimmed.is_empty() {
            continue;
        }

        if key.ends_with(".DeviceInfo.SoftwareVersion") {
            if t.software_version.is_none() {
                t.software_version = Some(trimmed.to_string());
            }
        } else if key.ends_with(".DeviceInfo.HardwareVersion") {
            t.extra_params.insert(
                "hardware_version".to_string(),
                Value::String(trimmed.to_string()),
            );
        } else if key.ends_with(".DeviceInfo.UpTime") {
            t.extra_params
                .insert("uptime".to_string(), Value::String(trimmed.to_string()));
        } else if key.ends_with(".ManagementServer.ConnectionRequestURL") {
            if t.connection_request_url.is_none() {
                t.connection_request_url = Some(trimmed.to_string());
            }
            t.extra_params.insert(
                "connection_request_url".to_string(),
                Value::String(trimmed.to_string()),
            );
            if let Ok(parsed) = url::Url::parse(trimmed) {
                if let Some(host) = parsed.host_str() {
                    if !host.is_empty() {
                        t.extra_params
                            .insert("tr069_ip".to_string(), Value::String(host.to_string()));
                    }
                }
            }
        } else if key.ends_with(".ManagementServer.ConnectionRequestUsername") {
            if t.connection_request_username.is_none() {
                t.connection_request_username = Some(trimmed.to_string());
            }
            t.extra_params.insert(
                "connection_request_username".to_string(),
                Value::String(trimmed.to_string()),
            );
        } else if key.ends_with(".ManagementServer.ConnectionRequestPassword") {
            if t.connection_request_password.is_none() {
                t.connection_request_password = Some(trimmed.to_string());
            }
            t.extra_params.insert(
                "connection_request_password".to_string(),
                Value::String(trimmed.to_string()),
            );
        } else if key.ends_with(".ExternalIPAddress")
            || (key.contains("IP.Interface.") && key.ends_with(".IPAddress"))
        {
            if trimmed != "0.0.0.0" {
                if t.ip_address.is_none() {
                    t.ip_address = Some(trimmed.to_string());
                }
                if (key.contains("WANPPPConnection.") || key.contains("PPP.Interface."))
                    && !t.extra_params.contains_key("pppoe_ip")
                {
                    t.extra_params
                        .insert("pppoe_ip".to_string(), Value::String(trimmed.to_string()));
                }
            }
        } else if is_rx_power_path(key) {
            if t.rx_power.is_none() {
                if let Some(dbm) = convert_optical_power(trimmed, None, None, true, key) {
                    t.rx_power = Some(dbm);
                }
            }
        } else if is_tx_power_path(key) {
            if t.tx_power.is_none() {
                if let Some(dbm) = convert_optical_power(trimmed, None, None, false, key) {
                    t.tx_power = Some(dbm);
                }
            }
        } else if is_temperature_path(key) {
            if t.temperature.is_none() {
                if let Some(temp) = parse_temperature(trimmed) {
                    t.temperature = Some(temp);
                }
            }
        } else if key.ends_with(".WLANConfiguration.1.SSID")
            || key.ends_with(".WiFi.SSID.1.SSID")
        {
            if t.ssid_1.is_none() {
                t.ssid_1 = Some(trimmed.to_string());
            }
        } else if (key.contains("WANPPPConnection.") || key.contains("PPP.Interface."))
            && key.ends_with(".Username")
        {
            if t.pppoe_username.is_none() {
                t.pppoe_username = Some(trimmed.to_string());
            }
        }
    }

    if t.ip_address.is_none() {
        if let Some(url_str) = &t.connection_request_url {
            if let Ok(parsed) = url::Url::parse(url_str) {
                if let Some(host) = parsed.host_str() {
                    if !host.is_empty() {
                        t.ip_address = Some(host.to_string());
                    }
                }
            }
        }
    }

    t
}

fn is_rx_power_path(key: &str) -> bool {
    key.ends_with(".X_GponInterafceConfig.RXPower")
        || key.ends_with(".X_GponInterfaceConfig.RXPower")
        || key.ends_with(".X_ZTE-COM_WANPONInterfaceConfig.RXPower")
        || key.ends_with(".X_CT-COM_GponInterfaceConfig.RXPower")
        || key.ends_with(".X_CMCC_GponInterfaceConfig.RXPower")
        || key.ends_with(".X_FH_GponInterfaceConfig.RXPower")
        || key.ends_with(".X_FH_Optical.RXPower")
        || key.ends_with(".RxPower")
        || key.ends_with(".OpticalSignalLevel")
}

fn is_tx_power_path(key: &str) -> bool {
    key.ends_with(".X_GponInterafceConfig.TXPower")
        || key.ends_with(".X_GponInterfaceConfig.TXPower")
        || key.ends_with(".X_ZTE-COM_WANPONInterfaceConfig.TXPower")
        || key.ends_with(".X_CT-COM_GponInterfaceConfig.TXPower")
        || key.ends_with(".X_CMCC_GponInterfaceConfig.TXPower")
        || key.ends_with(".X_FH_GponInterfaceConfig.TXPower")
        || key.ends_with(".X_FH_Optical.TXPower")
        || key.ends_with(".TxPower")
        || key.ends_with(".TransmitOpticalLevel")
}

fn is_temperature_path(key: &str) -> bool {
    key.ends_with(".TransceiverTemperature")
        || key.ends_with(".X_FH_Optical.Temperature")
        || key.ends_with(".Optical.Interface.1.Temperature")
}

fn sff8472_0_1uw_to_dbm(raw: f32) -> f32 {
    if raw <= 0.0 {
        -40.0
    } else {
        ((10.0 * (raw as f64 / 10_000.0).log10()) * 100.0).round() as f32 / 100.0
    }
}

fn convert_optical_power(
    raw: &str,
    scale: Option<f32>,
    formula: Option<&str>,
    is_rx: bool,
    key: &str,
) -> Option<f32> {
    let raw_f = raw.trim().parse::<f32>().ok()?;
    if matches!(formula, Some("sff8472_0_1uw" | "sff8472" | "mw_0_1uw_log10")) {
        return Some(sff8472_0_1uw_to_dbm(raw_f));
    }
    if let Some(s) = scale {
        return Some(raw_f * s);
    }
    if key.contains("X_ZTE-COM_WANPONInterfaceConfig") {
        if is_rx && raw_f > 0.0 {
            return Some(sff8472_0_1uw_to_dbm(raw_f));
        }
        if !is_rx && raw_f > 5000.0 {
            return Some(sff8472_0_1uw_to_dbm(raw_f));
        }
    }
    parse_optical_power(raw)
}

fn parse_optical_power(raw: &str) -> Option<f32> {
    let val = raw.trim().parse::<f32>().ok()?;
    if val.abs() > 5000.0 {
        Some(val / 1000.0)
    } else if val.abs() > 100.0 {
        Some(val / 100.0)
    } else {
        Some(val)
    }
}

fn parse_temperature(raw: &str) -> Option<f32> {
    let val = raw.trim().parse::<f32>().ok()?;
    if val > 9500.0 {
        Some(((val / 256.0) * 10.0).round() / 10.0)
    } else if val > 2000.0 {
        Some(val / 100.0)
    } else if val > 150.0 {
        Some(val / 10.0)
    } else {
        Some(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_huawei_typo_and_sanitizes_control_chars() {
        let raw = b"\xEF\xBB\xBF<SOAP-ENV:Envelope xmlns:SOAP-ENV=\"http://schemas.xmlsoap.org/soap/envelope/\" xmlns:cwmp=\"urn:dslforum-org:cwmp-1-0\">
          <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand=\"1\">42</cwmp:ID></SOAP-ENV:Header>
          <SOAP-ENV:Body>
            <cwmp:Inform>
              <DeviceId>
                <Manufacturer>Huawei</Manufacturer>
                <OUI>00259E</OUI>
                <ProductClass>HG8245H</ProductClass>
                <SerialNumber>4857544312345678</SerialNumber>
              </DeviceId>
              <Event><EventStruct><EventCode>2 PERIODIC</EventCode></EventStruct></Event>
              <ParameterList>
                <ParameterValueStruct>
                  <Name>InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower</Name>
                  <Value>-19.45</Value>
                </ParameterValueStruct>
                <ParameterValueStruct>
                  <Name>InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID</Name>
                  <Value>Home\x00&amp;Office & Cafe</Value>
                </ParameterValueStruct>
              </ParameterList>
            </cwmp:Inform>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>";

        let env = parse_cwmp_message(raw).expect("should parse malformed Huawei Inform");
        assert_eq!(env.cwmp_id.as_deref(), Some("42"));
        match env.body {
            CwmpBody::Inform(inf) => {
                assert_eq!(inf.serial_number, "4857544312345678");
                assert_eq!(inf.telemetry.rx_power, Some(-19.45));
                assert_eq!(inf.telemetry.ssid_1.as_deref(), Some("Home&Office & Cafe"));
            }
            _ => panic!("Expected Inform"),
        }
    }

    #[test]
    fn parses_fault_and_gpv_response() {
        let fault_xml = br#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <soapenv:Body>
            <soapenv:Fault>
              <faultcode>Client</faultcode>
              <faultstring>CWMP fault</faultstring>
              <detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail>
            </soapenv:Fault>
          </soapenv:Body>
        </soapenv:Envelope>"#;
        let env = parse_cwmp_message(fault_xml).expect("should parse Fault");
        match env.body {
            CwmpBody::Fault(f) => assert_eq!(f.summary(), "9005: Invalid parameter name"),
            _ => panic!("Expected Fault"),
        }
    }

    #[test]
    fn parses_zte_fiberhome_tr181_and_spv_fault() {
        let zte_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <SOAP-ENV:Body>
            <cwmp:Inform>
              <DeviceId><Manufacturer>ZTE</Manufacturer><SerialNumber>ZTEGC1234567</SerialNumber></DeviceId>
              <Event><EventStruct><EventCode>2 PERIODIC</EventCode></EventStruct></Event>
              <ParameterList>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower</Name><Value>-2150</Value></ParameterValueStruct>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature</Name><Value>4350</Value></ParameterValueStruct>
                <ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.ConnectionRequestURL</Name><Value>http://10.20.30.40:7547/cr</Value></ParameterValueStruct>
              </ParameterList>
            </cwmp:Inform>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::Inform(inf) = parse_cwmp_message(zte_xml).unwrap().body {
            assert_eq!(inf.telemetry.rx_power, Some(-21.5));
            assert_eq!(inf.telemetry.temperature, Some(43.5));
            assert_eq!(inf.telemetry.ip_address.as_deref(), Some("10.20.30.40"));
            assert_eq!(
                inf.telemetry.extra_params.get("tr069_ip").and_then(|v| v.as_str()),
                Some("10.20.30.40")
            );
        } else {
            panic!("Expected ZTE Inform");
        }

        let fh_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <SOAP-ENV:Body>
            <cwmp:Inform>
              <DeviceId><Manufacturer>Fiberhome</Manufacturer><SerialNumber>FHTT12345678</SerialNumber></DeviceId>
              <ParameterList>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower</Name><Value>-18.2</Value></ParameterValueStruct>
                <ParameterValueStruct><Name>InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID</Name><Value><![CDATA[FH & WiFi]]></Value></ParameterValueStruct>
              </ParameterList>
            </cwmp:Inform>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::Inform(inf) = parse_cwmp_message(fh_xml).unwrap().body {
            assert_eq!(inf.telemetry.rx_power, Some(-18.2));
            assert_eq!(inf.telemetry.ssid_1.as_deref(), Some("FH & WiFi"));
        } else {
            panic!("Expected Fiberhome Inform");
        }

        let tr181_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-2">
          <SOAP-ENV:Body>
            <cwmp:Inform>
              <DeviceId><Manufacturer>Generic</Manufacturer><SerialNumber>TR181SN01</SerialNumber></DeviceId>
              <ParameterList>
                <ParameterValueStruct><Name>Device.Optical.Interface.1.OpticalSignalLevel</Name><Value>-19450</Value></ParameterValueStruct>
              </ParameterList>
            </cwmp:Inform>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::Inform(inf) = parse_cwmp_message(tr181_xml).unwrap().body {
            assert_eq!(inf.telemetry.data_model, DataModel::Tr181);
            assert_eq!(inf.telemetry.rx_power, Some(-19.45));
        } else {
            panic!("Expected TR-181 Inform");
        }

        let spv_fault = br#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <soapenv:Body>
            <soapenv:Fault>
              <detail><cwmp:Fault><FaultCode>9003</FaultCode><FaultString>Invalid arguments</FaultString>
                <SetParameterValuesFault><ParameterName>Device.WiFi.SSID.1.SSID</ParameterName><FaultCode>9007</FaultCode><FaultString>Too long</FaultString></SetParameterValuesFault>
              </cwmp:Fault></detail>
            </soapenv:Fault>
          </soapenv:Body>
        </soapenv:Envelope>"#;
        if let CwmpBody::Fault(f) = parse_cwmp_message(spv_fault).unwrap().body {
            assert_eq!(
                f.summary(),
                "9003: Invalid arguments [Device.WiFi.SSID.1.SSID => 9007: Too long]"
            );
        } else {
            panic!("Expected Fault");
        }
    }

    #[test]
    fn parses_get_parameter_names_and_custom_profile() {
        let gpn_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <SOAP-ENV:Body>
            <cwmp:GetParameterNamesResponse>
              <ParameterList>
                <ParameterInfoStruct><Name>InternetGatewayDevice.WANDevice.1.</Name><Writable>0</Writable></ParameterInfoStruct>
                <ParameterInfoStruct><Name>InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID</Name><Writable>true</Writable></ParameterInfoStruct>
              </ParameterList>
            </cwmp:GetParameterNamesResponse>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::GetParameterNamesResponse { parameters } =
            parse_cwmp_message(gpn_xml).unwrap().body
        {
            assert_eq!(parameters.len(), 2);
            assert!(!parameters[0].writable);
            assert!(parameters[1].writable);
        } else {
            panic!("Expected GetParameterNamesResponse");
        }

        let mut prof_map = crate::profiles::ProfileParamMap::default();
        prof_map.rx_power = vec!["InternetGatewayDevice.WANDevice.1.X_VSOL_PON.RxPower".to_string()];
        prof_map.rx_power_scale = Some(0.1);
        prof_map.custom_fields.insert(
            "pon_mode".to_string(),
            vec!["InternetGatewayDevice.WANDevice.1.X_VSOL_PON.Mode".to_string()],
        );
        let profile = DeviceProfile {
            id: 99,
            name: "V-SOL".to_string(),
            oui: None,
            manufacturer: Some("VSOL".to_string()),
            product_class: None,
            priority: 80,
            data_model: "TR-098".to_string(),
            param_map: prof_map,
            refresh_paths: Vec::new(),
            is_active: true,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };

        let mut params = HashMap::new();
        params.insert(
            "InternetGatewayDevice.WANDevice.1.X_VSOL_PON.RxPower".to_string(),
            "-205".to_string(),
        );
        params.insert(
            "InternetGatewayDevice.WANDevice.1.X_VSOL_PON.Mode".to_string(),
            "GPON".to_string(),
        );
        let tel = extract_telemetry_with_profile(&params, Some(&profile));
        assert_eq!(tel.rx_power, Some(-20.5));
        assert_eq!(
            tel.extra_params.get("pon_mode").and_then(|v| v.as_str()),
            Some("GPON")
        );
    }

    #[test]
    fn zte_f609_fault_retry_and_sff8472_telemetry() {
        let f609_fault_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">1</cwmp:ID></SOAP-ENV:Header>
          <SOAP-ENV:Body>
            <SOAP-ENV:Fault>
              <faultcode>Server</faultcode>
              <faultstring>CWMP fault</faultstring>
              <detail>
                <cwmp:Fault>
                  <FaultCode>9003</FaultCode>
                  <FaultString>Invalid arguments</FaultString>
                  <SetParameterValuesFault>
                    <ParameterName>InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase</ParameterName>
                    <FaultCode>9005</FaultCode>
                    <FaultString>Invalid parameter name</FaultString>
                  </SetParameterValuesFault>
                </cwmp:Fault>
              </detail>
            </SOAP-ENV:Fault>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::Fault(f) = parse_cwmp_message(f609_fault_xml).unwrap().body {
            assert!(f.is_retryable_param_fault(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"
            ));
            assert!(!f.is_retryable_param_fault(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"
            ));
        } else {
            panic!("Expected Fault");
        }

        let mut f9007 = CwmpFault::default();
        f9007.cwmp_fault_code = Some("9003".to_string());
        f9007.param_faults.push((
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase".to_string(),
            "9007".to_string(),
            "Invalid parameter value".to_string(),
        ));
        assert!(f9007.is_retryable_param_fault(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"
        ));

        let mut f9002 = CwmpFault::default();
        f9002.cwmp_fault_code = Some("9003".to_string());
        f9002.param_faults.push((
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase".to_string(),
            "9002".to_string(),
            "Internal error".to_string(),
        ));
        assert!(!f9002.is_retryable_param_fault(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"
        ));

        let f609_gpv_xml = br#"<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
          <SOAP-ENV:Body>
            <cwmp:GetParameterValuesResponse>
              <ParameterList>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower</Name><Value>84</Value></ParameterValueStruct>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower</Name><Value>20831</Value></ParameterValueStruct>
                <ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature</Name><Value>12035</Value></ParameterValueStruct>
              </ParameterList>
            </cwmp:GetParameterValuesResponse>
          </SOAP-ENV:Body>
        </SOAP-ENV:Envelope>"#;
        if let CwmpBody::GetParameterValuesResponse { telemetry, .. } =
            parse_cwmp_message(f609_gpv_xml).unwrap().body
        {
            assert_eq!(telemetry.rx_power, Some(-20.76));
            assert_eq!(telemetry.tx_power, Some(3.19));
            assert_eq!(telemetry.temperature, Some(47.0));
        } else {
            panic!("Expected GetParameterValuesResponse");
        }

        let mut ip_params = HashMap::new();
        ip_params.insert(
            "InternetGatewayDevice.DeviceInfo.UpTime".to_string(),
            "93784".to_string(),
        );
        ip_params.insert(
            "InternetGatewayDevice.ManagementServer.ConnectionRequestURL".to_string(),
            "http://10.99.107.171:58000/cr".to_string(),
        );
        ip_params.insert(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress".to_string(),
            "10.10.10.81".to_string(),
        );
        let ip_tel = extract_telemetry(&ip_params);
        assert_eq!(
            ip_tel.extra_params.get("tr069_ip").and_then(|v| v.as_str()),
            Some("10.99.107.171")
        );
        assert_eq!(
            ip_tel.extra_params.get("pppoe_ip").and_then(|v| v.as_str()),
            Some("10.10.10.81")
        );
        assert_eq!(
            ip_tel.extra_params.get("uptime").and_then(|v| v.as_str()),
            Some("93784")
        );
        assert!(is_sensitive_param_name("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"));
        assert!(!is_sensitive_param_name("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"));
    }
}
