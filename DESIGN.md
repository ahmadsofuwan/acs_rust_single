# Design System — ACS Rust NOC Console

<!-- impeccable:design-schema 1 -->

## Visual World

**Signal Timetable** — A dark-first, 24-hour ISP Network Operations Center (NOC) console inspired by night-shift operational dispatch timetables. Built for zero-glare scanning of ONT online/offline status, optical link margin (`RX / TX dBm` with `-25 dBm` threshold), and rapid Wi-Fi / Refresh / Discovery / Reboot actions.

## Typography

- **UI Sans:** `Figtree` (`400`, `500`, `600`, `700`), fallback `-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`
- **Telemetry & Code:** `JetBrains Mono` (`400`, `500`, `600`) with `font-variant-numeric: tabular-nums` strictly for serial numbers, IP addresses, optical dBm readings, temperatures, timestamps, and TR-069 parameter paths.
- **Scale:** Fixed `14px` base body, `12px` uppercase tracked labels (`0.04em`), `16px–20px` headings & telemetry numerals.

## Color Palette

| Token | Value | Role |
|---|---|---|
| `--bg-canvas` | `#0B0E14` | Primary obsidian canvas |
| `--bg-rail` | `#101521` | Deep-navy sidebar & topbar rail |
| `--bg-surface` | `#131926` | Elevated cards, tables, drawer, modals |
| `--bg-surface-2` | `#182133` | Table headers, secondary buttons |
| `--bg-inset` | `#0C1018` | Inputs, code blocks, chat log, meter tracks |
| `--border` | `#202B3F` | 1px structural hairlines |
| `--border-strong` | `#30415E` | Elevated borders (modals, drawer, connect card) |
| `--ink-primary` | `#F1F5F9` | Primary chalk-white text |
| `--ink-secondary` | `#A3B3C9` | Secondary labels & metadata |
| `--ink-muted` | `#7F93AD` | Muted headers & placeholders |
| `--accent` | `#38BDF8` | Active nav icon, links, focus ring |
| `--accent-solid` | `#0369A1` | Primary CTA fill (`>= 4.5:1` with `#FFFFFF`) |
| `--ok-ink` / `--ok-bar` | `#4ADE80` / `#22C55E` | Online & healthy optical margin |
| `--warn-ink` / `--warn-bar` | `#FBBF24` / `#F59E0B` | Weak optical signal (`< -25 dBm`) |
| `--danger-ink` / `--danger-solid` | `#FB7185` / `#DC2626` | Faults & destructive actions |

## Signature Component

- **Optical Margin Meter:** Inline `112px × 5px` bar inside the `RX / TX (dBm)` table cell and Inspector Drawer Summary, mapping `-32 dBm` to `-10 dBm` with a vertical `-25 dBm` threshold tick (`left: 31.8%`) and exact dB margin readout.

## Layout & Motion

- **Shell:** `236px` fixed left navigation rail + `56px` topbar + hairline-divided `.telemetry-strip` + unified `.toolbar` + full-width `.table-wrap` + `540px` slide-over `.drawer`.
- **Motion:** `120ms–180ms` `ease-out` / `cubic-bezier(0.16, 1, 0.3, 1)` state transitions and drawer reveal; `prefers-reduced-motion: reduce` disables all transitions and animations.
