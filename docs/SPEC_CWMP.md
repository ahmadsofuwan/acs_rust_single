# CWMP (TR-069) Protocol Specification & Edge-Case Reference

This document is a clean-room protocol specification for building a production-grade, single-tenant TR-069 (CWMP) Auto Configuration Server (ACS) in Rust. It covers SOAP/XML framing, malformed XML sanitization, session state machine, HTTP Digest/Basic authentication, Connection Request mechanics, and vendor-specific parameter paths for ZTE, Huawei, and Fiberhome ONTs.

---

## 1. Transport & HTTP Framing

- **Endpoint:** `POST /` and `POST /cwmp` (GenieACS-style global ACS URL).
- **Content-Type:** `text/xml; charset="utf-8"` (some legacy CPEs send `application/xml` or omit charset).
- **Empty POST:** CPE signals it has no more requests and is ready to receive ACS RPCs by sending `POST` with `Content-Length: 0` (empty body).
- **End of Session:** ACS responds with `HTTP/1.1 204 No Content` (empty body) when no pending RPCs remain.
- **Session Tracking:** ACS issues `Set-Cookie: acs_session=<token>; Path=/; HttpOnly` on `InformResponse`. CPE echoes `Cookie: acs_session=<token>` on subsequent Empty POSTs and RPC responses within the same CWMP session.
- **Session Timeout:** Sessions expire after 300 seconds of inactivity.

---

## 2. SOAP & CWMP XML Namespaces

Common namespace URIs observed across TR-069 / CWMP versions:

| Prefix | Namespace URI |
|---|---|
| `soap-env` / `SOAP-ENV` | `http://schemas.xmlsoap.org/soap/envelope/` |
| `soap-enc` / `SOAP-ENC` | `http://schemas.xmlsoap.org/soap/encoding/` |
| `xsd` | `http://www.w3.org/2001/XMLSchema` |
| `xsi` | `http://www.w3.org/2001/XMLSchema-instance` |
| `cwmp` (v1.0) | `urn:dslforum-org:cwmp-1-0` |
| `cwmp` (v1.1) | `urn:dslforum-org:cwmp-1-1` |
| `cwmp` (v1.2 / v1.3) | `urn:dslforum-org:cwmp-1-2` |
| `cwmp` (v1.4) | `urn:dslforum-org:cwmp-1-3` |

### Header Rules
- **`cwmp:ID`:** If the CPE sends `<cwmp:ID soap-env:mustUnderstand="1">123</cwmp:ID>`, the ACS **must** echo the exact `cwmp:ID` value in its SOAP `<Header>` response.
- **`cwmp:HoldRequests`:** CPE may send `HoldRequests=1` in SOAP Header; ACS should not send requests until CPE clears it or sends an Empty POST.
- **Namespace Prefix Agnosticism:** CPEs use arbitrary prefixes (`SOAP-ENV:`, `soapenv:`, `s:`, `cwmp:`, `ns1:`, or default `xmlns`). Parsers must match by **local element name** (stripping prefix) rather than hardcoded prefix strings.

---

## 3. Malformed XML & Illegal Character Sanitization

Real-world ONTs (especially older ZTE, Huawei, and Fiberhome firmware) frequently emit non-compliant XML. Before feeding bytes to `quick-xml`, sanitize the payload:

1. **UTF-8 Lossy Decoding & BOM Stripping:**
   - Decode with `String::from_utf8_lossy` to survive stray Latin-1/invalid bytes in Wi-Fi SSIDs or device descriptions.
   - Strip leading UTF-8 BOM (`\u{FEFF}`).
2. **Illegal XML 1.0 Control Characters:**
   - Remove bytes `0x00..=0x08`, `0x0B`, `0x0C`, `0x0E..=0x1F`, and `0x7F` (keep `\t` `0x09`, `\n` `0x0A`, `\r` `0x0D`).
3. **Unescaped Ampersands (`&`):**
   - Escape bare `&` that are not part of valid XML entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&#[0-9]+;`, `&#x[0-9a-fA-F]+;`) into `&amp;`.
4. **Tolerant End-Tag Matching:**
   - Configure `quick-xml` with `check_end_names = false` to tolerate mismatched/loose closing tags in broken CPE firmware.

---

## 4. CWMP Session State Machine

```text
CPE                                          ACS
 |                                            |
 |--- POST (SOAP: Inform) ------------------->|  1. Auth check (if CWMP_PASSWORD set)
 |<-- 200 OK (SOAP: InformResponse + Cookie) -|  2. Buffer Inform telemetry; set session cookie
 |                                            |
 |--- POST (Empty Body + Cookie) ------------>|  3. Check session lock / PENDING tasks in DB
 |<-- 200 OK (SOAP: SetParameterValues/etc) --|  4. Send RPC (e.g. lock PeriodicInformInterval)
 |                                            |
 |--- POST (SOAP: *Response or Fault) ------->|  5. Update task (DONE/FAILED) or buffer GPV
 |<-- 200 OK (Next RPC) OR 204 No Content ----|  6. Chain next PENDING task or close session
```

### Special Messages
- **`TransferComplete`:** CPE reports firmware download/upload completion. ACS responds with `200 OK` containing `<cwmp:TransferCompleteResponse/>`.
- **`SOAP-ENV:Fault`:** CPE failed an RPC. Extract `<faultcode>`, `<faultstring>`, and `<cwmp:Fault>` (`<FaultCode>`, `<FaultString>`, `<SetParameterValuesFault>`). Mark the active task `FAILED` with the fault summary and proceed to the next task or `204 No Content`.

---

## 5. Authentication

### 5.1 CPE -> ACS (Inbound CWMP)
- **HTTP Basic:** `Authorization: Basic base64(username:password)`
- **HTTP Digest (RFC 2617):** `Authorization: Digest username="...", realm="...", nonce="...", uri="...", response="...", qop=auth, nc=..., cnonce="..."`
- **Session Cookie:** Once `Inform` is authenticated, subsequent Empty POSTs and RPC responses in the same session may authenticate via `Cookie: acs_session=<token>`.
- **Challenge:** On missing/invalid credentials, ACS returns `401 Unauthorized` with `WWW-Authenticate: Digest realm="ACS", qop="auth", nonce="<hex>", opaque="<hex>"`.

### 5.2 ACS -> CPE (Connection Request)
- ACS sends `HTTP GET` to the device's `ConnectionRequestURL`.
- CPE typically responds `401 Unauthorized` with `WWW-Authenticate: Digest ...` (or `Basic`).
- ACS computes RFC 2617 Digest `Authorization` header:
  - `HA1 = MD5(username:realm:password)` (or `MD5(MD5(username:realm:password):nonce:cnonce)` for `MD5-sess`)
  - `HA2 = MD5("GET:" + uri)`
  - If `qop=auth`: `response = MD5(HA1:nonce:nc:cnonce:qop:HA2)`
  - If `qop` omitted: `response = MD5(HA1:nonce:HA2)`
- ACS retries `GET` with `Authorization` header. CPE returns `200 OK` (or `204`) and initiates a new CWMP `Inform` session to the ACS.

---

## 6. Parameter Paths & Vendor Quirks (ZTE, Huawei, Fiberhome, TR-181)

### 6.1 Data Model Detection
- **TR-098:** Parameter names start with `InternetGatewayDevice.`
- **TR-181:** Parameter names start with `Device.`

### 6.2 Core Management Parameters
| Field | TR-098 Path | TR-181 Path |
|---|---|---|
| Software Version | `InternetGatewayDevice.DeviceInfo.SoftwareVersion` | `Device.DeviceInfo.SoftwareVersion` |
| ConnectionRequestURL | `InternetGatewayDevice.ManagementServer.ConnectionRequestURL` | `Device.ManagementServer.ConnectionRequestURL` |
| ConnectionRequestUsername | `InternetGatewayDevice.ManagementServer.ConnectionRequestUsername` | `Device.ManagementServer.ConnectionRequestUsername` |
| ConnectionRequestPassword | `InternetGatewayDevice.ManagementServer.ConnectionRequestPassword` | `Device.ManagementServer.ConnectionRequestPassword` |
| PeriodicInformEnable | `InternetGatewayDevice.ManagementServer.PeriodicInformEnable` | `Device.ManagementServer.PeriodicInformEnable` |
| PeriodicInformInterval | `InternetGatewayDevice.ManagementServer.PeriodicInformInterval` | `Device.ManagementServer.PeriodicInformInterval` |

### 6.3 Optical Telemetry (RX Power, TX Power, Temperature)
- **Huawei:**
  - `InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower` *(note: real-world Huawei firmware typo `Interafce`)*
  - `InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower`
  - `...TXPower`, `...TransceiverTemperature`
- **ZTE:**
  - `InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower`
  - `InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower`
  - `InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower`
  - `...TXPower`, `...TransceiverTemperature`
- **Fiberhome:**
  - `InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower`
  - `InternetGatewayDevice.WANDevice.1.X_FH_Optical.RXPower`
  - `...TXPower`, `...Temperature`
- **TR-181:**
  - `Device.Optical.Interface.1.RxPower` (often in 0.001 dBm or 0.1 dBm depending on vendor; normalize if `> 100` or `< -100` when needed), `TxPower`, `Temperature`.

### 6.4 Wi-Fi & PPPoE
- **WLAN SSID:**
  - TR-098: `InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID`
  - TR-181: `Device.WiFi.SSID.{i}.SSID`
- **WLAN Password:**
  - TR-098: `InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.PreSharedKey.1.PreSharedKey` (or `KeyPassphrase`)
  - TR-181: `Device.WiFi.AccessPoint.{i}.Security.KeyPassphrase`
- **PPPoE Username:**
  - TR-098: `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username`
  - TR-181: `Device.PPP.Interface.*.Username`
- **WAN External IP:**
  - TR-098: `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANIPConnection.*.ExternalIPAddress` or `WANPPPConnection.*.ExternalIPAddress`
  - TR-181: `Device.IP.Interface.*.IPv4Address.*.IPAddress`
