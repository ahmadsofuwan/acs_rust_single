use crate::cwmp::parser::DataModel;
use crate::profiles::{expand_wlan_template, DeviceProfile};

pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn soap_envelope(cwmp_id: Option<&str>, cwmp_ns: &str, body_inner: &str) -> String {
    let header = match cwmp_id {
        Some(id) if !id.is_empty() => format!(
            "<SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand=\"1\">{}</cwmp:ID></SOAP-ENV:Header>",
            escape_xml(id)
        ),
        _ => "<SOAP-ENV:Header/>".to_string(),
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<SOAP-ENV:Envelope xmlns:SOAP-ENV=\"http://schemas.xmlsoap.org/soap/envelope/\" \
xmlns:SOAP-ENC=\"http://schemas.xmlsoap.org/soap/encoding/\" \
xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
xmlns:cwmp=\"{}\">\
{}\
<SOAP-ENV:Body>{}</SOAP-ENV:Body>\
</SOAP-ENV:Envelope>",
        escape_xml(cwmp_ns),
        header,
        body_inner
    )
}

pub fn build_inform_response(cwmp_id: Option<&str>, cwmp_ns: &str) -> String {
    soap_envelope(
        cwmp_id,
        cwmp_ns,
        "<cwmp:InformResponse><MaxEnvelopes>1</MaxEnvelopes></cwmp:InformResponse>",
    )
}

pub fn build_transfer_complete_response(cwmp_id: Option<&str>, cwmp_ns: &str) -> String {
    soap_envelope(
        cwmp_id,
        cwmp_ns,
        "<cwmp:TransferCompleteResponse/>",
    )
}

pub fn build_set_parameter_values(
    cwmp_id: &str,
    cwmp_ns: &str,
    params: &[(&str, &str, &str)],
    parameter_key: &str,
) -> String {
    let mut items = String::new();
    for (name, val, xsd_type) in params {
        items.push_str(&format!(
            "<ParameterValueStruct>\
<Name>{}</Name>\
<Value xsi:type=\"{}\">{}</Value>\
</ParameterValueStruct>",
            escape_xml(name),
            escape_xml(xsd_type),
            escape_xml(val)
        ));
    }

    let body = format!(
        "<cwmp:SetParameterValues>\
<ParameterList SOAP-ENC:arrayType=\"cwmp:ParameterValueStruct[{}]\">{}</ParameterList>\
<ParameterKey>{}</ParameterKey>\
</cwmp:SetParameterValues>",
        params.len(),
        items,
        escape_xml(parameter_key)
    );
    soap_envelope(Some(cwmp_id), cwmp_ns, &body)
}

pub fn build_get_parameter_values(cwmp_id: &str, cwmp_ns: &str, names: &[String]) -> String {
    let mut items = String::new();
    for name in names {
        items.push_str(&format!("<string>{}</string>", escape_xml(name)));
    }
    let body = format!(
        "<cwmp:GetParameterValues>\
<ParameterNames SOAP-ENC:arrayType=\"xsd:string[{}]\">{}</ParameterNames>\
</cwmp:GetParameterValues>",
        names.len(),
        items
    );
    soap_envelope(Some(cwmp_id), cwmp_ns, &body)
}

pub fn build_get_parameter_names(
    cwmp_id: &str,
    cwmp_ns: &str,
    parameter_path: &str,
    next_level: bool,
) -> String {
    let body = format!(
        "<cwmp:GetParameterNames>\
<ParameterPath>{}</ParameterPath>\
<NextLevel>{}</NextLevel>\
</cwmp:GetParameterNames>",
        escape_xml(parameter_path),
        if next_level { "true" } else { "false" }
    );
    soap_envelope(Some(cwmp_id), cwmp_ns, &body)
}

pub fn profile_refresh_parameters(
    profile: Option<&DeviceProfile>,
    data_model: DataModel,
    manufacturer: Option<&str>,
) -> Vec<String> {
    if let Some(prof) = profile {
        if !prof.refresh_paths.is_empty() {
            return prof.refresh_paths.clone();
        }
    }
    default_refresh_parameters(data_model, manufacturer)
}

pub fn profile_wifi_paths(
    profile: Option<&DeviceProfile>,
    data_model: DataModel,
    manufacturer: Option<&str>,
    wlan_index: u32,
    custom_password_path: Option<&str>,
) -> (String, Vec<String>) {
    let idx = wlan_index.max(1);
    let ssid_path = profile
        .and_then(|p| p.param_map.ssid_template.as_deref())
        .map(|t| expand_wlan_template(t, idx))
        .unwrap_or_else(|| match data_model {
            DataModel::Tr181 => format!("Device.WiFi.SSID.{idx}.SSID"),
            DataModel::Tr098 => {
                format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.SSID")
            }
        });

    let mut candidates = Vec::new();
    if let Some(custom) = custom_password_path.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(custom.to_string());
    } else if let Some(prof) = profile {
        if let Some(ref primary) = prof.param_map.wifi_password_template {
            candidates.push(expand_wlan_template(primary, idx));
        }
        for fb in &prof.param_map.wifi_password_fallback_templates {
            let expanded = expand_wlan_template(fb, idx);
            if !candidates.contains(&expanded) {
                candidates.push(expanded);
            }
        }
    }

    if candidates.is_empty() {
        match data_model {
            DataModel::Tr181 => {
                candidates.push(format!("Device.WiFi.AccessPoint.{idx}.Security.KeyPassphrase"));
            }
            DataModel::Tr098 => {
                let m = manufacturer.unwrap_or_default().to_ascii_lowercase();
                if m.contains("zte") {
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.KeyPassphrase"
                    ));
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.PreSharedKey.1.KeyPassphrase"
                    ));
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.PreSharedKey.1.PreSharedKey"
                    ));
                } else {
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.PreSharedKey.1.PreSharedKey"
                    ));
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.PreSharedKey.1.KeyPassphrase"
                    ));
                    candidates.push(format!(
                        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.KeyPassphrase"
                    ));
                }
            }
        }
    }

    (ssid_path, candidates)
}

pub fn build_reboot(cwmp_id: &str, cwmp_ns: &str, command_key: &str) -> String {
    let body = format!(
        "<cwmp:Reboot><CommandKey>{}</CommandKey></cwmp:Reboot>",
        escape_xml(command_key)
    );
    soap_envelope(Some(cwmp_id), cwmp_ns, &body)
}

pub fn default_refresh_parameters(
    data_model: DataModel,
    manufacturer: Option<&str>,
) -> Vec<String> {
    match data_model {
        DataModel::Tr181 => vec![
            "Device.DeviceInfo.SoftwareVersion".to_string(),
            "Device.ManagementServer.ConnectionRequestURL".to_string(),
            "Device.Optical.Interface.1.RxPower".to_string(),
            "Device.Optical.Interface.1.TxPower".to_string(),
            "Device.Optical.Interface.1.Temperature".to_string(),
            "Device.WiFi.SSID.1.SSID".to_string(),
        ],
        DataModel::Tr098 => {
            let mut list = vec![
                "InternetGatewayDevice.DeviceInfo.SoftwareVersion".to_string(),
                "InternetGatewayDevice.ManagementServer.ConnectionRequestURL".to_string(),
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID".to_string(),
            ];
            let m = manufacturer.unwrap_or_default().to_ascii_lowercase();
            if m.contains("huawei") {
                list.push("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower".to_string());
                list.push("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower".to_string());
                list.push("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature".to_string());
            } else if m.contains("zte") {
                list.push("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower".to_string());
                list.push("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower".to_string());
                list.push("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature".to_string());
            } else if m.contains("fiberhome") {
                list.push("InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower".to_string());
                list.push("InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower".to_string());
            }
            list
        }
    }
}

#[allow(dead_code)]
pub fn wifi_set_parameters(
    data_model: DataModel,
    manufacturer: Option<&str>,
    wlan_index: u32,
    ssid: Option<&str>,
    password: Option<&str>,
    custom_password_path: Option<&str>,
) -> Vec<(String, String, &'static str)> {
    let idx = wlan_index.max(1);
    let mut out = Vec::new();
    match data_model {
        DataModel::Tr181 => {
            if let Some(s) = ssid {
                out.push((format!("Device.WiFi.SSID.{idx}.SSID"), s.to_string(), "xsd:string"));
            }
            if let Some(p) = password {
                let path = custom_password_path
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("Device.WiFi.AccessPoint.{idx}.Security.KeyPassphrase"));
                out.push((path, p.to_string(), "xsd:string"));
            }
        }
        DataModel::Tr098 => {
            if let Some(s) = ssid {
                out.push((
                    format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.SSID"),
                    s.to_string(),
                    "xsd:string",
                ));
            }
            if let Some(p) = password {
                let path = custom_password_path
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| {
                        let m = manufacturer.unwrap_or_default().to_ascii_lowercase();
                        if m.contains("zte") {
                            format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.KeyPassphrase")
                        } else {
                            format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{idx}.PreSharedKey.1.PreSharedKey")
                        }
                    });
                out.push((path, p.to_string(), "xsd:string"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_inform_response_with_id_and_ns() {
        let xml = build_inform_response(Some("99"), "urn:dslforum-org:cwmp-1-2");
        assert!(xml.contains("<cwmp:ID SOAP-ENV:mustUnderstand=\"1\">99</cwmp:ID>"));
        assert!(xml.contains("xmlns:cwmp=\"urn:dslforum-org:cwmp-1-2\""));
        assert!(xml.contains("<MaxEnvelopes>1</MaxEnvelopes>"));
    }

    #[test]
    fn escapes_xml_in_set_parameter_values() {
        let xml = build_set_parameter_values(
            "1",
            "urn:dslforum-org:cwmp-1-0",
            &[("Device.WiFi.SSID.1.SSID", "A&B<C>", "xsd:string")],
            "key1",
        );
        assert!(xml.contains("A&amp;B&lt;C&gt;"));
    }

    #[test]
    fn selects_vendor_aware_wifi_password_paths() {
        let zte = wifi_set_parameters(DataModel::Tr098, Some("ZTE"), 1, Some("MyNet"), Some("secret123"), None);
        assert_eq!(zte[1].0, "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase");

        let huawei = wifi_set_parameters(DataModel::Tr098, Some("Huawei"), 1, None, Some("secret123"), None);
        assert_eq!(huawei[0].0, "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.PreSharedKey");

        let tr181 = wifi_set_parameters(DataModel::Tr181, None, 2, Some("Net2"), Some("secret123"), None);
        assert_eq!(tr181[0].0, "Device.WiFi.SSID.2.SSID");
        assert_eq!(tr181[1].0, "Device.WiFi.AccessPoint.2.Security.KeyPassphrase");

        let custom = wifi_set_parameters(
            DataModel::Tr098,
            Some("ZTE"),
            1,
            None,
            Some("secret123"),
            Some("InternetGatewayDevice.Custom.Key"),
        );
        assert_eq!(custom[0].0, "InternetGatewayDevice.Custom.Key");
    }

    #[test]
    fn builds_get_parameter_names_and_wifi_candidates() {
        let gpn = build_get_parameter_names("7", "urn:dslforum-org:cwmp-1-0", "InternetGatewayDevice.WANDevice.", true);
        assert!(gpn.contains("<cwmp:GetParameterNames>"));
        assert!(gpn.contains("<ParameterPath>InternetGatewayDevice.WANDevice.</ParameterPath>"));
        assert!(gpn.contains("<NextLevel>true</NextLevel>"));

        let (ssid, cands) = profile_wifi_paths(None, DataModel::Tr098, Some("ZTE"), 1, None);
        assert_eq!(ssid, "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID");
        assert_eq!(cands.len(), 3);
        assert!(cands[0].ends_with(".WLANConfiguration.1.KeyPassphrase"));
        assert!(cands[1].ends_with(".PreSharedKey.1.KeyPassphrase"));
        assert!(cands[2].ends_with(".PreSharedKey.1.PreSharedKey"));
    }
}
