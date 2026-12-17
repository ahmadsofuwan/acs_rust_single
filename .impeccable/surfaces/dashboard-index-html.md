---
version: 1
slug: "dashboard-index-html"
primary_target: "dashboard/index.html"
related_targets: ["dashboard/styles.css","dashboard/app.js"]
---

# Surface Brief: ACS Rust NOC Console

Scope: `dashboard/index.html`, `dashboard/styles.css`, `dashboard/app.js`
Mode: `Operate`

## Audience & Job
- Primary: ISP NOC operators & field technicians monitoring ONT online/offline state, optical attenuation (`< -25 dBm`), and executing Wi-Fi / Refresh / Discovery / Reboot actions in 24-hour low-light NOC shifts.
- Secondary: SaaS Superadmins managing ISP tenants, ONT quotas, TR-069 device profiles, and OpenRouter AI troubleshooting.
- Constraints: Zero-build static HTML/CSS/JS in `dashboard/`, Google Fonts (`Figtree`, `JetBrains Mono`) permitted, Indonesian UI copy, preserve all existing API contracts and DOM IDs.

## Direction contract

- **THESIS:** Night-shift Swiss operational dispatch timetable (`Signal Timetable`) that replaces the flat light-grey SaaS template with a high-contrast dark obsidian-and-navy NOC console where optical link health is scannable in one glance.
- **OWN-WORLD:** Deep obsidian canvas `#0B0E14`, committed deep-navy navigation rail `#101521`, elevated slate surfaces `#131926`/`#182133`, 1px structural hairlines `#202B3F`, chalk-white ink `#F1F5F9`, Signal Sky-Cyan `#38BDF8` / `#0284C7` active/primary actions, semantic Emerald `#4ADE80`, Amber `#FBBF24` (weak RX `< -25 dBm`), and Crimson `#FB7185` states; `Figtree` UI sans + `JetBrains Mono` strictly for tabular telemetry/IDs/paths; inline **Optical Margin Meter** (`-32` to `-10 dBm` with `-25 dBm` threshold tick) in every ONT row and drawer summary.
- **STORY:** Operator connects via Tenant or Superadmin key, immediately reads fleet health (Total/Quota, Online, Offline, Weak RX) and scans aligned ONT rows with optical margin bars, opens any ONT directly to Summary or Wi-Fi in one click, executes Refresh/Discovery/Wi-Fi/Params/Reboot with auditable persistent Task stamps, and switches cleanly to Tenants, Device Profiles, or AI Assistant.
- **FIRST VIEWPORT:** Connect screen centers a crisp matte dark authentication card on `#0B0E14` with subtle structural grid hairlines and `#btn-connect` primary CTA. Authenticated workspace pairs a 236px `#101521` deep-navy navigation rail on the left with a 56px topbar, a single hairline-divided telemetry strip, a unified search + Tenant/Status filter bar, and the full-width ONT dispatch table with inline Optical Margin Meters and direct `Wi-Fi` + `Detail` row actions.
- **FORM:** Signal Timetable (grounded candidate 3, `seed:38615ec3f08f4a26`), raised by declined challengers (`rw-manual-acetate-tab-board` crisp 120ms active nav anchoring, `japanese-high-density-web` strict 1px hairline density, `vernacular-ephemera-jet-age-ticket-wallet` persistent auditable task status stamps, `aww2-zoo-gardens-guide-map` unmistakable high-contrast status badges, `ikeda-datamatics` strict `tabular-nums` alignment and sharp row focus highlight).
- **FINISH:** unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
