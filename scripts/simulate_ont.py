#!/usr/bin/env python3
"""TR-069 (CWMP) ONT Simulator for testing acs-rust locally (stdlib only)."""

import argparse
import hashlib
import http.cookiejar
import re
import threading
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer
import xml.etree.ElementTree as ET


def vendor_payload(vendor: str, sn: str, cr_url: str) -> tuple[str, str, str, list[tuple[str, str]]]:
    v = vendor.lower()
    if v == "zte":
        return (
            "ZTE",
            "001E73",
            "F670L",
            [
                ("InternetGatewayDevice.DeviceInfo.SoftwareVersion", "V1.1.20P1T2"),
                ("InternetGatewayDevice.ManagementServer.ConnectionRequestURL", cr_url),
                ("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower", "-2150"),
                ("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower", "230"),
                ("InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature", "4250"),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", "ZTE-Home"),
                ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "user01@isp.id"),
            ],
        )
    if v == "fiberhome":
        return (
            "Fiberhome",
            "000AC2",
            "HG6145D2",
            [
                ("InternetGatewayDevice.DeviceInfo.SoftwareVersion", "RP2804"),
                ("InternetGatewayDevice.ManagementServer.ConnectionRequestURL", cr_url),
                ("InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower", "-18.9"),
                ("InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower", "2.1"),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", "FH-WiFi"),
                ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "fh01@isp.id"),
            ],
        )
    if v == "tr181":
        return (
            "Generic",
            "001122",
            "TR181-ONT",
            [
                ("Device.DeviceInfo.SoftwareVersion", "2.0.1"),
                ("Device.ManagementServer.ConnectionRequestURL", cr_url),
                ("Device.Optical.Interface.1.OpticalSignalLevel", "-19450"),
                ("Device.Optical.Interface.1.TransmitOpticalLevel", "2200"),
                ("Device.WiFi.SSID.1.SSID", "TR181-WiFi"),
                ("Device.PPP.Interface.1.Username", "tr181@isp.id"),
            ],
        )
    return (
        "Huawei",
        "00259E",
        "HG8245H",
        [
            ("InternetGatewayDevice.DeviceInfo.SoftwareVersion", "V3R017C10S100"),
            ("InternetGatewayDevice.ManagementServer.ConnectionRequestURL", cr_url),
            ("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower", "-19.45"),
            ("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower", "2.35"),
            ("InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature", "41.2"),
            ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", "Huawei-Home"),
            ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "hw01@isp.id"),
        ],
    )


def build_inform(vendor: str, sn: str, event_code: str, cr_url: str) -> str:
    mfg, oui, pc, params = vendor_payload(vendor, sn, cr_url)
    p_xml = "".join(
        f"<ParameterValueStruct><Name>{k}</Name><Value>{v}</Value></ParameterValueStruct>"
        for k, v in params
    )
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">1</cwmp:ID></SOAP-ENV:Header>
  <SOAP-ENV:Body>
    <cwmp:Inform>
      <DeviceId>
        <Manufacturer>{mfg}</Manufacturer>
        <OUI>{oui}</OUI>
        <ProductClass>{pc}</ProductClass>
        <SerialNumber>{sn}</SerialNumber>
      </DeviceId>
      <Event><EventStruct><EventCode>{event_code}</EventCode><CommandKey/></EventStruct></Event>
      <MaxEnvelopes>1</MaxEnvelopes>
      <CurrentTime>2026-12-16T10:00:00Z</CurrentTime>
      <RetryCount>0</RetryCount>
      <ParameterList>{p_xml}</ParameterList>
    </cwmp:Inform>
  </SOAP-ENV:Body>
</SOAP-ENV:Envelope>"""


def run_session(url: str, user: str, password: str, vendor: str, sn: str, event_code: str, cr_url: str) -> None:
    cj = http.cookiejar.CookieJar()
    handlers: list[urllib.request.BaseHandler] = [urllib.request.HTTPCookieProcessor(cj)]
    if user:
        pwd_mgr = urllib.request.HTTPPasswordMgrWithDefaultRealm()
        pwd_mgr.add_password(None, url, user, password)
        handlers.append(urllib.request.HTTPDigestAuthHandler(pwd_mgr))
        handlers.append(urllib.request.HTTPBasicAuthHandler(pwd_mgr))
    opener = urllib.request.build_opener(*handlers)

    def post(body: bytes) -> tuple[int, str]:
        req = urllib.request.Request(url, data=body, method="POST")
        req.add_header("Content-Type", "text/xml; charset=utf-8")
        try:
            with opener.open(req, timeout=10) as resp:
                return resp.status, resp.read().decode("utf-8", errors="replace")
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode("utf-8", errors="replace")

    print(f"[ONT {sn}] Sending Inform ({event_code}) -> {url}")
    status, resp_xml = post(build_inform(vendor, sn, event_code, cr_url).encode("utf-8"))
    print(f"[ONT {sn}] Inform status={status}")
    if status != 200:
        print(resp_xml)
        return

    next_body = b""
    while True:
        status, resp_xml = post(next_body)
        print(f"[ONT {sn}] Session step status={status}")
        if status == 204 or not resp_xml.strip():
            print(f"[ONT {sn}] Session closed (204 No Content).")
            break
        if status != 200:
            print(resp_xml)
            break

        root = ET.fromstring(resp_xml)
        cwmp_id = "1"
        for elem in root.iter():
            if elem.tag.endswith("ID") and elem.text:
                cwmp_id = elem.text
                break

        if "SetParameterValues" in resp_xml:
            print(f"[ONT {sn}] Executing SetParameterValues -> responding Status=0")
            next_body = f"""<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">{cwmp_id}</cwmp:ID></SOAP-ENV:Header>
  <SOAP-ENV:Body><cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse></SOAP-ENV:Body>
</SOAP-ENV:Envelope>""".encode("utf-8")
        elif "GetParameterValues" in resp_xml:
            print(f"[ONT {sn}] Executing GetParameterValues -> returning telemetry")
            _, _, _, params = vendor_payload(vendor, sn, cr_url)
            p_xml = "".join(
                f"<ParameterValueStruct><Name>{k}</Name><Value>{v}</Value></ParameterValueStruct>"
                for k, v in params
            )
            next_body = f"""<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">{cwmp_id}</cwmp:ID></SOAP-ENV:Header>
  <SOAP-ENV:Body><cwmp:GetParameterValuesResponse><ParameterList>{p_xml}</ParameterList></cwmp:GetParameterValuesResponse></SOAP-ENV:Body>
</SOAP-ENV:Envelope>""".encode("utf-8")
        elif "GetParameterNames" in resp_xml:
            print(f"[ONT {sn}] Executing GetParameterNames -> returning ParameterInfoStruct list")
            _, _, _, params = vendor_payload(vendor, sn, cr_url)
            info_xml = "".join(
                f"<ParameterInfoStruct><Name>{k}</Name><Writable>true</Writable></ParameterInfoStruct>"
                for k, _ in params
            )
            next_body = f"""<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">{cwmp_id}</cwmp:ID></SOAP-ENV:Header>
  <SOAP-ENV:Body><cwmp:GetParameterNamesResponse><ParameterList>{info_xml}</ParameterList></cwmp:GetParameterNamesResponse></SOAP-ENV:Body>
</SOAP-ENV:Envelope>""".encode("utf-8")
        elif "Reboot" in resp_xml:
            print(f"[ONT {sn}] Executing Reboot -> responding RebootResponse")
            next_body = f"""<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <SOAP-ENV:Header><cwmp:ID SOAP-ENV:mustUnderstand="1">{cwmp_id}</cwmp:ID></SOAP-ENV:Header>
  <SOAP-ENV:Body><cwmp:RebootResponse/></SOAP-ENV:Body>
</SOAP-ENV:Envelope>""".encode("utf-8")
        else:
            next_body = b""


def start_cr_listener(port: int, args: argparse.Namespace, cr_url: str) -> None:
    nonce = hashlib.md5(b"acs-rust-sim").hexdigest()

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            auth = self.headers.get("Authorization", "")
            if "Digest" not in auth:
                self.send_response(401)
                self.send_header("WWW-Authenticate", f'Digest realm="CPE", qop="auth", nonce="{nonce}"')
                self.end_headers()
                return
            self.send_response(200)
            self.end_headers()
            print(f"[ONT {args.sn}] Connection Request received! Triggering 6 CONNECTION REQUEST...")
            threading.Thread(
                target=run_session,
                args=(args.url, args.user, args.password, args.vendor, args.sn, "6 CONNECTION REQUEST", cr_url),
                daemon=True,
            ).start()

        def log_message(self, format: str, *a: object) -> None:
            return

    server = HTTPServer(("127.0.0.1", port), Handler)
    print(f"[ONT {args.sn}] Connection Request listener on {cr_url}")
    server.serve_forever()


def main() -> None:
    p = argparse.ArgumentParser(description="TR-069 ONT Simulator")
    p.add_argument("--url", default="http://127.0.0.1:7547/", help="ACS CWMP URL, e.g. http://127.0.0.1:7547/")
    p.add_argument("--user", default="", help="ACS username (optional)")
    p.add_argument("--pass", dest="password", default="", help="ACS password (optional)")
    p.add_argument("--sn", default="48575443SIM00001", help="ONT Serial Number")
    p.add_argument("--vendor", default="huawei", choices=["huawei", "zte", "fiberhome", "tr181"])
    p.add_argument("--bootstrap", action="store_true", help="Send 0 BOOTSTRAP instead of 2 PERIODIC")
    p.add_argument("--listen-cr", type=int, default=0, help="Listen for Connection Request on local port")
    args = p.parse_args()

    cr_url = f"http://127.0.0.1:{args.listen_cr or 7548}/cr"
    event = "0 BOOTSTRAP" if args.bootstrap else "2 PERIODIC"
    run_session(args.url, args.user, args.password, args.vendor, args.sn, event, cr_url)

    if args.listen_cr > 0:
        start_cr_listener(args.listen_cr, args, cr_url)


if __name__ == "__main__":
    main()
