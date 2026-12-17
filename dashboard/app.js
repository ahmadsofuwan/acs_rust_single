(() => {
  "use strict";

  const SESSION_KEY = "acs_rust_single_session_v1";

  function defaultServerUrl() {
    const { protocol, hostname, port, origin } = window.location;
    const isHttp = protocol === "http:" || protocol === "https:";
    const isLocalStatic =
      (hostname === "127.0.0.1" || hostname === "localhost") &&
      port === "8080";
    if (isHttp && !isLocalStatic && origin && origin !== "null") {
      return origin;
    }
    return "http://127.0.0.1:7547";
  }

  const state = {
    serverUrl: defaultServerUrl(),
    apiKey: "",
    remember: false,
    activeNav: "devices",
    devices: [],
    pageOffset: 0,
    pageLimit: 100,
    presets: [],
    profiles: [],
    aiModels: [],
    aiDefaultModel: "",
    chatMessages: [],
    currentDevice: null,
    autoRefreshTimer: null,
    confirmAction: null,
  };

  const $ = (id) => document.getElementById(id);

  function escapeHtml(val) {
    if (val === null || val === undefined) return "";
    return String(val)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function toast(msg, type = "info") {
    const root = $("toast-root");
    const el = document.createElement("div");
    el.className = `toast ${type === "error" ? "is-error" : type === "ok" ? "is-ok" : ""}`;
    el.textContent = msg;
    root.appendChild(el);
    setTimeout(() => el.remove(), 3500);
  }

  const intFmt = new Intl.NumberFormat("id-ID");

  function formatInt(val) {
    const n = Number(val);
    return Number.isFinite(n) ? intFmt.format(Math.trunc(n)) : "0";
  }

  function formatRelTime(iso) {
    if (!iso) return "-";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "-";
    const diff = Math.floor((Date.now() - d.getTime()) / 1000);
    if (diff < 60) return `${diff} dtk lalu`;
    if (diff < 3600) return `${Math.floor(diff / 60)} mnt lalu`;
    if (diff < 86400) return `${Math.floor(diff / 3600)} jam lalu`;
    return d.toLocaleString("id-ID");
  }

  function copyText(text, label = "Disalin ke clipboard") {
    if (!text) return;
    navigator.clipboard.writeText(text).then(
      () => toast(label, "ok"),
      () => toast("Gagal menyalin ke clipboard", "error")
    );
  }

  async function apiFetch(path, opts = {}) {
    const url = `${state.serverUrl.replace(/\/+$/, "")}${path}`;
    const headers = new Headers(opts.headers || {});
    headers.set("X-API-Key", state.apiKey);
    if (opts.body && !headers.has("Content-Type")) {
      headers.set("Content-Type", "application/json");
    }

    let res;
    try {
      res = await fetch(url, { ...opts, headers });
    } catch {
      throw new Error(`Tidak dapat terhubung ke ${state.serverUrl} (pastikan server ACS berjalan & CORS aktif)`);
    }

    if (res.status === 204) return null;
    const text = await res.text();
    let data = null;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      data = text;
    }

    if (!res.ok) {
      const msg = (data && data.error) || `HTTP ${res.status}`;
      throw new Error(msg);
    }
    return data;
  }

  function saveSession() {
    const payload = JSON.stringify({
      serverUrl: state.serverUrl,
      apiKey: state.apiKey,
      remember: state.remember,
    });
    sessionStorage.setItem(SESSION_KEY, payload);
    if (state.remember) {
      localStorage.setItem(SESSION_KEY, payload);
    } else {
      localStorage.removeItem(SESSION_KEY);
    }
  }

  function clearSession() {
    sessionStorage.removeItem(SESSION_KEY);
    localStorage.removeItem(SESSION_KEY);
  }

  function loadSession() {
    const raw = sessionStorage.getItem(SESSION_KEY) || localStorage.getItem(SESSION_KEY);
    if (!raw) return false;
    try {
      const parsed = JSON.parse(raw);
      if (!parsed.serverUrl || !parsed.apiKey) return false;
      state.serverUrl = parsed.serverUrl;
      state.apiKey = parsed.apiKey;
      state.remember = Boolean(parsed.remember);
      return true;
    } catch {
      return false;
    }
  }

  function deviceApiBase(sn) {
    return `/api/v1/devices/${encodeURIComponent(sn)}`;
  }

  function taskApiPath(taskId) {
    return `/api/v1/tasks/${taskId}`;
  }

  async function enterApp() {
    $("view-connect").hidden = true;
    $("view-app").hidden = false;
    $("sidebar-server-url").textContent = state.serverUrl;
    $("sidebar-mode-badge").textContent = "Single-Tenant";

    await switchNav("devices");
  }

  async function switchNav(nav) {
    state.activeNav = nav;
    document.querySelectorAll(".nav-item").forEach((el) => {
      el.classList.toggle("is-active", el.dataset.nav === nav);
    });
    $("section-devices").hidden = nav !== "devices";
    $("section-presets").hidden = nav !== "presets";
    $("section-profiles").hidden = nav !== "profiles";
    $("section-ai-chat").hidden = nav !== "ai-chat";
    $("section-settings").hidden = nav !== "settings";

    const titles = {
      devices: "Perangkat ONT",
      presets: "Presets (Auto-Setup)",
      profiles: "Device Profiles",
      "ai-chat": "AI Assistant (OpenRouter)",
      settings: "Pengaturan ACS",
    };
    $("topbar-title").textContent = titles[nav] || "Dashboard";
    closeSidebar();
    await refreshCurrentView();
  }

  async function refreshCurrentView() {
    try {
      if (state.activeNav === "devices") await loadDevices();
      else if (state.activeNav === "presets") await loadPresets();
      else if (state.activeNav === "profiles") await loadProfiles();
      else if (state.activeNav === "ai-chat") await loadChatModels(false);
      else if (state.activeNav === "settings") await loadSettings();
    } catch (err) {
      toast(err.message, "error");
    }
  }

  // --- Devices ---
  async function loadDevices() {
    const search = $("input-device-search").value.trim();
    const status = $("select-device-status").value;
    const qs = new URLSearchParams({
      limit: String(state.pageLimit),
      offset: String(state.pageOffset),
    });
    if (search) qs.set("search", search);
    if (status) qs.set("status", status);

    const [stats, devices] = await Promise.all([
      apiFetch("/api/v1/stats"),
      apiFetch(`/api/v1/devices?${qs.toString()}`),
    ]);

    state.devices = devices || [];
    const totalDevices = stats.total_devices ?? state.devices.length;
    $("stat-total").textContent = formatInt(totalDevices);
    $("stat-inform").textContent = `${formatInt(stats.inform_interval ?? 300)}s`;
    $("stat-cwmp-auth").textContent = stats.cwmp_auth_enabled ? "Aktif" : "Terbuka";
    $("stat-online").textContent = formatInt(stats.online_devices ?? 0);
    $("stat-offline").textContent = formatInt(stats.offline_devices ?? 0);
    $("stat-weak").textContent = formatInt(stats.weak_signal_devices ?? 0);

    const startIdx = state.devices.length ? state.pageOffset + 1 : 0;
    const endIdx = state.pageOffset + state.devices.length;
    $("devices-page-info").textContent = state.devices.length
      ? `Menampilkan ${formatInt(startIdx)}–${formatInt(endIdx)} dari ${formatInt(totalDevices)} total ONT`
      : `Menampilkan 0 dari ${formatInt(totalDevices)} total ONT`;
    $("btn-page-prev").disabled = state.pageOffset <= 0;
    $("btn-page-next").disabled = state.devices.length < state.pageLimit;

    renderDevicesTable();
  }

  function buildOpticalMeterHtml(rxPower, showMarginLabel = false) {
    if (typeof rxPower !== "number" || Number.isNaN(rxPower)) return "";
    const pct = Math.max(4, Math.min(100, Math.round(((rxPower - (-32)) / 22) * 100)));
    const cls = rxPower < -28 ? "is-danger" : rxPower < -25 ? "is-warn" : "is-ok";
    const meter = `<div class="opt-meter" title="RX ${rxPower.toFixed(2)} dBm (batas lemah -25 dBm)"><div class="opt-meter-fill ${cls}" style="width:${pct}%"></div><div class="opt-meter-tick" aria-hidden="true"></div></div>`;
    if (!showMarginLabel) return meter;
    const delta = rxPower - (-25);
    const note = delta >= 0 ? `+${delta.toFixed(1)} dB di atas batas (-25 dBm)` : `${delta.toFixed(1)} dB di bawah batas (-25 dBm)`;
    return `${meter}<span class="opt-margin-note mono">${escapeHtml(note)}</span>`;
  }

  function renderDevicesTable() {
    const tbody = $("tbody-devices");
    if (!state.devices.length) {
      const base = state.serverUrl.replace(/\/+$/, "");
      tbody.innerHTML = `<tr><td colspan="9" class="empty-cell">
        <div>Belum ada perangkat ONT terdaftar.</div>
        <code class="empty-code mono">python scripts/simulate_ont.py --url ${escapeHtml(base)}/ --vendor huawei --bootstrap</code>
      </td></tr>`;
      return;
    }

    tbody.innerHTML = state.devices
      .map((d) => {
        const isWeak = typeof d.rx_power === "number" && d.rx_power < -25;
        const isOnline = d.status === "ONLINE";
        const isSelected = state.currentDevice && state.currentDevice.serial_number === d.serial_number;
        const badgeCls = isOnline ? "badge-ok" : "badge";
        const rx = typeof d.rx_power === "number" ? d.rx_power.toFixed(2) : "-";
        const tx = typeof d.tx_power === "number" ? d.tx_power.toFixed(2) : "-";
        const rxCls = isWeak ? "text-warn" : isOnline && typeof d.rx_power === "number" ? "text-ok" : "";
        const temp = typeof d.temperature === "number" ? `${d.temperature.toFixed(1)} °C` : "-";
        const model = [d.manufacturer, d.product_class].filter(Boolean).join(" ") || "-";
        const weakPill = isWeak && isOnline
          ? ` <span class="badge badge-warn">Lemah</span>`
          : "";
        const rowCls = [isWeak ? "is-weak" : "", isSelected ? "is-selected" : ""].filter(Boolean).join(" ");
        const meterHtml = isOnline ? buildOpticalMeterHtml(d.rx_power) : "";
        const detailBtnCls = isOnline ? "btn-primary" : "btn-secondary";
        return `<tr class="${rowCls}">
          <td>
            <button type="button" class="sn-trigger mono" data-open-sn="${escapeHtml(d.serial_number)}" data-open-tab="summary">${escapeHtml(d.serial_number)}</button>
            <div class="text-muted" style="font-size:12px">${escapeHtml(model)}</div>
          </td>
          <td><span class="badge badge-status ${badgeCls}"><span class="b-dot" aria-hidden="true"></span>${escapeHtml(d.status)}</span>${weakPill}</td>
          <td class="num mono"><div class="opt-cell"><div><span class="${rxCls}">${rx}</span> / ${tx}</div>${meterHtml}</div></td>
          <td class="num mono">${temp}</td>
          <td>${escapeHtml(d.ssid_1 || "-")}</td>
          <td class="mono">${escapeHtml(d.pppoe_username || "-")}</td>
          <td class="mono">${escapeHtml(d.ip_address || "-")}</td>
          <td>${escapeHtml(formatRelTime(d.last_inform_at))}</td>
          <td class="act"><div class="row-actions">
            <button type="button" class="btn btn-ghost btn-sm" data-open-sn="${escapeHtml(d.serial_number)}" data-open-tab="wifi">Wi-Fi</button>
            <button type="button" class="btn ${detailBtnCls} btn-sm" data-open-sn="${escapeHtml(d.serial_number)}" data-open-tab="summary">Detail</button>
          </div></td>
        </tr>`;
      })
      .join("");
  }

  async function openDeviceDrawer(sn, initialTab = "summary") {
    try {
      const dev = await apiFetch(deviceApiBase(sn));
      state.currentDevice = dev;
      $("drawer-sn").textContent = dev.serial_number;
      $("drawer-status").textContent = dev.status;
      $("drawer-status").className = `badge badge-status ${dev.status === "ONLINE" ? "badge-ok" : ""}`;
      $("drawer-model").textContent = [dev.manufacturer, dev.product_class, dev.software_version].filter(Boolean).join(" • ") || "-";

      const rxStr = typeof dev.rx_power === "number" ? dev.rx_power.toFixed(2) : "-";
      const txStr = typeof dev.tx_power === "number" ? dev.tx_power.toFixed(2) : "-";
      const rxTxText = `${rxStr} / ${txStr} dBm`;
      const tempStr = typeof dev.temperature === "number" ? `${dev.temperature.toFixed(1)} °C` : "-";
      const kvs = [
        ["OUI", dev.oui || "-"],
        ["IP Address", dev.ip_address || "-"],
        ["Conn. Request URL", dev.connection_request_url || "-"],
        ["RX / TX Power", { html: `<div class="drawer-opt-block"><span class="mono">${escapeHtml(rxTxText)}</span>${buildOpticalMeterHtml(dev.rx_power, true)}</div>` }],
        ["Suhu", tempStr],
        ["SSID 1", dev.ssid_1 || "-"],
        ["PPPoE Username", dev.pppoe_username || "-"],
        ["Last Inform", dev.last_inform_at ? new Date(dev.last_inform_at).toLocaleString("id-ID") : "-"],
      ];
      $("drawer-summary-grid").innerHTML = kvs
        .map(([k, v]) => {
          const valHtml = v && typeof v === "object" && "html" in v
            ? v.html
            : `<span class="mono">${escapeHtml(v)}</span>`;
          return `<dt>${escapeHtml(k)}</dt><dd>${valHtml}</dd>`;
        })
        .join("");
      $("drawer-extra-json").textContent = JSON.stringify(dev.extra_params || {}, null, 2);

      $("wifi-ssid").value = dev.ssid_1 || "";
      $("wifi-password").value = "";
      $("wifi-pw-path").value = "";

      if (!$("params-rows").children.length) addParamRow();
      renderDiscoverTable((dev.extra_params && dev.extra_params.discovered_params) || []);

      $("drawer-backdrop").hidden = false;
      $("device-drawer").hidden = false;
      renderDevicesTable();
      switchDrawerTab(initialTab || "summary");
    } catch (err) {
      toast(err.message, "error");
    }
  }

  function closeDeviceDrawer() {
    $("drawer-backdrop").hidden = true;
    $("device-drawer").hidden = true;
    state.currentDevice = null;
    renderDevicesTable();
  }

  function switchDrawerTab(tab) {
    document.querySelectorAll(".drawer-tabs .tab-btn").forEach((b) => {
      b.classList.toggle("is-active", b.dataset.tab === tab);
    });
    document.querySelectorAll(".drawer-body .tab-pane").forEach((p) => {
      p.hidden = p.dataset.pane !== tab;
    });
    if (tab === "tasks" && state.currentDevice) {
      loadDeviceTasks(state.currentDevice.serial_number);
    }
  }

  function addParamRow(name = "", value = "", type = "xsd:string") {
    const row = document.createElement("div");
    row.className = "param-row";
    row.innerHTML = `
      <input type="text" class="mono p-name" placeholder="Parameter Path" value="${escapeHtml(name)}">
      <input type="text" class="mono p-val" placeholder="Value" value="${escapeHtml(value)}">
      <select class="p-type">
        <option value="xsd:string" ${type === "xsd:string" ? "selected" : ""}>string</option>
        <option value="xsd:unsignedInt" ${type === "xsd:unsignedInt" ? "selected" : ""}>unsignedInt</option>
        <option value="xsd:int" ${type === "xsd:int" ? "selected" : ""}>int</option>
        <option value="xsd:boolean" ${type === "xsd:boolean" ? "selected" : ""}>boolean</option>
      </select>
      <button type="button" class="icon-btn p-del" aria-label="Hapus baris"><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg></button>
    `;
    row.querySelector(".p-del").addEventListener("click", () => row.remove());
    $("params-rows").appendChild(row);
  }

  function renderDiscoverTable(items) {
    const wrap = $("discover-results");
    const tbody = $("tbody-discover");
    if (!Array.isArray(items) || !items.length) {
      wrap.hidden = true;
      tbody.innerHTML = "";
      return;
    }
    wrap.hidden = false;
    tbody.innerHTML = items
      .map(
        (it) => `<tr>
          <td class="mono">${escapeHtml(it.name)}</td>
          <td><span class="badge ${it.writable ? "badge-ok" : ""}">${it.writable ? "Writable" : "Read-Only"}</span></td>
          <td class="act"><button type="button" class="btn btn-secondary btn-sm" data-copy-path="${escapeHtml(it.name)}">Salin</button></td>
        </tr>`
      )
      .join("");
  }

  async function pollTaskUntilDone(taskId, maxWaitMs = 15000) {
    const deadline = Date.now() + maxWaitMs;
    while (Date.now() < deadline) {
      const t = await apiFetch(taskApiPath(taskId));
      if (t.status === "DONE" || t.status === "FAILED") return t;
      await new Promise((r) => setTimeout(r, 1200));
    }
    return null;
  }

  async function loadDeviceTasks(sn) {
    const list = $("tasks-list");
    list.innerHTML = `<div class="muted-note">Memuat riwayat task...</div>`;
    try {
      const tasks = await apiFetch(`${deviceApiBase(sn)}/tasks?limit=30`);
      if (!tasks.length) {
        list.innerHTML = `<div class="muted-note">Belum ada task untuk perangkat ini.</div>`;
        return;
      }
      list.innerHTML = tasks
        .map((t) => {
          const bCls = t.status === "DONE" ? "badge-ok" : t.status === "FAILED" ? "badge-danger" : "badge-warn";
          return `<div class="task-card">
            <div class="row-between">
              <strong class="mono">#${t.id} ${escapeHtml(t.task_type)}</strong>
              <span class="badge ${bCls}">${escapeHtml(t.status)}</span>
            </div>
            <div class="text-muted">${escapeHtml(formatRelTime(t.created_at))}${t.error_message ? ` • <span class="text-danger">${escapeHtml(t.error_message)}</span>` : ""}</div>
            <details><summary>Lihat Payload / Result</summary><pre class="code-box mono">${escapeHtml(JSON.stringify(t.payload, null, 2))}</pre></details>
          </div>`;
        })
        .join("");
    } catch (err) {
      list.innerHTML = `<div class="alert-error">${escapeHtml(err.message)}</div>`;
    }
  }

  // --- Presets ---
  function formatCooldown(cd) {
    if (cd < 0) return "Sekali/ONT";
    if (cd === 0) return "Setiap trigger";
    if (cd % 86400 === 0) return `${formatInt(cd / 86400)} hari`;
    if (cd % 3600 === 0) return `${formatInt(cd / 3600)} jam`;
    if (cd % 60 === 0) return `${formatInt(cd / 60)} mnt`;
    return `${formatInt(cd)} dtk`;
  }

  function summarizeFilter(f) {
    if (!f) return "Semua ONT";
    const parts = [];
    if (f.data_model && f.data_model !== "ANY") parts.push(f.data_model);
    if (f.include_manufacturers?.length) parts.push(`+${f.include_manufacturers.join(",")}`);
    if (f.exclude_manufacturers?.length) parts.push(`-${f.exclude_manufacturers.join(",")}`);
    if (f.include_product_classes?.length) parts.push(`PC:+${f.include_product_classes.join(",")}`);
    if (f.exclude_product_classes?.length) parts.push(`PC:-${f.exclude_product_classes.join(",")}`);
    if (f.include_ouis?.length) parts.push(`OUI:+${f.include_ouis.join(",")}`);
    if (f.exclude_ouis?.length) parts.push(`OUI:-${f.exclude_ouis.join(",")}`);
    return parts.length ? parts.join(" • ") : "Semua ONT";
  }

  async function loadPresets() {
    state.presets = (await apiFetch("/api/v1/presets")) || [];
    const tbody = $("tbody-presets");
    if (!state.presets.length) {
      tbody.innerHTML = `<tr><td colspan="8" class="empty-cell">Belum ada preset auto-provisioning.</td></tr>`;
      return;
    }
    tbody.innerHTML = state.presets
      .map((p) => {
        const eventsHtml = (p.events || [])
          .map((ev) => `<span class="badge">${escapeHtml(ev)}</span>`)
          .join("");
        const actionSummary = (p.actions || [])
          .map((a) => (a.type === "REFRESH" ? "REFRESH" : `SET_PARAMS (${(a.parameters || []).length})`))
          .join(" + ");
        const st = p.stats || {};
        const okCount = st.applied_count ?? 0;
        const failCount = st.failed_count ?? 0;
        return `<tr>
          <td class="num mono">${p.priority}</td>
          <td>
            <strong>${escapeHtml(p.name)}</strong>
            ${p.description ? `<div class="text-muted" style="font-size:12px">${escapeHtml(p.description)}</div>` : ""}
          </td>
          <td><div class="badge-group">${eventsHtml}</div></td>
          <td class="mono" style="font-size:12px">${escapeHtml(summarizeFilter(p.match_filter))}</td>
          <td class="mono">${escapeHtml(formatCooldown(p.cooldown_secs))}</td>
          <td>
            <div class="mono" style="font-size:12px">${escapeHtml(actionSummary || "-")}</div>
            <div class="preset-stat-line mono">OK: <span class="text-ok">${formatInt(okCount)}</span> • Fail: <span class="${failCount > 0 ? "text-danger" : ""}">${formatInt(failCount)}</span></div>
          </td>
          <td>
            <button type="button" class="badge ${p.is_active ? "badge-ok" : ""}" data-toggle-preset="${p.id}" title="Klik untuk aktif/nonaktifkan">${p.is_active ? "Aktif" : "Nonaktif"}</button>
          </td>
          <td class="act"><div class="row-actions">
            <button type="button" class="btn btn-secondary btn-sm" data-edit-preset="${p.id}">Edit</button>
            <button type="button" class="btn btn-ghost btn-sm" data-reset-preset="${p.id}" title="Reset cooldown agar langsung jalan lagi">Reset</button>
            <button type="button" class="btn btn-danger-outline btn-sm" data-del-preset="${p.id}">Hapus</button>
          </div></td>
        </tr>`;
      })
      .join("");
  }

  function addPresetParamRow(name = "", value = "", type = "xsd:string", skipIfEmpty = false, fallbacks = []) {
    const row = document.createElement("div");
    row.className = "preset-param-row";
    const fbStr = Array.isArray(fallbacks) ? fallbacks.join(", ") : (fallbacks || "");
    row.innerHTML = `
      <input type="text" class="mono pp-name" placeholder="Parameter Path / {cap:key}" value="${escapeHtml(name)}">
      <input type="text" class="mono pp-fallbacks" placeholder="Fallback Paths (opsional, pisah koma)" value="${escapeHtml(fbStr)}">
      <input type="text" class="mono pp-val" placeholder="Value (bisa pakai {inform_interval})" value="${escapeHtml(value)}">
      <select class="pp-type">
        <option value="xsd:string" ${type === "xsd:string" ? "selected" : ""}>string</option>
        <option value="xsd:unsignedInt" ${type === "xsd:unsignedInt" ? "selected" : ""}>unsignedInt</option>
        <option value="xsd:int" ${type === "xsd:int" ? "selected" : ""}>int</option>
        <option value="xsd:boolean" ${type === "xsd:boolean" ? "selected" : ""}>boolean</option>
      </select>
      <label class="preset-skip-label"><input type="checkbox" class="pp-skip" ${skipIfEmpty ? "checked" : ""}><span>Skip kosong</span></label>
      <button type="button" class="icon-btn pp-del" aria-label="Hapus parameter"><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg></button>
    `;
    row.querySelector(".pp-del").addEventListener("click", () => row.remove());
    $("preset-params-rows").appendChild(row);
  }

  function csvToArr(val) {
    return val.split(",").map((s) => s.trim()).filter(Boolean);
  }

  function syncPresetFreqUi() {
    const mode = $("preset-freq-mode").value;
    $("preset-cooldown-wrap").hidden = mode !== "cooldown";
  }

  function openPresetDialog(preset = null) {
    $("dialog-preset-title").textContent = preset ? `Edit Preset #${preset.id}` : "Tambah Preset Auto-Setup";
    $("preset-id").value = preset ? String(preset.id) : "";
    $("preset-name").value = preset ? preset.name : "";
    $("preset-priority").value = preset ? String(preset.priority) : "100";
    $("preset-desc").value = preset ? (preset.description || "") : "";

    const mf = (preset && preset.match_filter) || {};
    $("preset-dm").value = mf.data_model || "ANY";
    $("preset-inc-mfg").value = (mf.include_manufacturers || []).join(", ");
    $("preset-exc-mfg").value = (mf.exclude_manufacturers || []).join(", ");
    $("preset-inc-pc").value = (mf.include_product_classes || []).join(", ");
    $("preset-exc-pc").value = (mf.exclude_product_classes || []).join(", ");
    $("preset-inc-oui").value = (mf.include_ouis || []).join(", ");
    $("preset-exc-oui").value = (mf.exclude_ouis || []).join(", ");

    const evSet = new Set(preset ? (preset.events || []) : ["ON_NEW", "0 BOOTSTRAP", "1 BOOT"]);
    document.querySelectorAll('input[name="preset-ev"]').forEach((cb) => {
      cb.checked = evSet.has(cb.value);
    });

    const cd = preset ? Number(preset.cooldown_secs ?? 0) : 86400;
    if (cd < 0) {
      $("preset-freq-mode").value = "once";
      $("preset-cooldown").value = "86400";
    } else if (cd === 0) {
      $("preset-freq-mode").value = "every";
      $("preset-cooldown").value = "86400";
    } else {
      $("preset-freq-mode").value = "cooldown";
      $("preset-cooldown").value = String(cd);
    }
    syncPresetFreqUi();
    $("preset-force-bootstrap").checked = preset ? Boolean(preset.force_on_bootstrap) : true;

    const actions = (preset && preset.actions) || [];
    const refreshAct = actions.find((a) => a.type === "REFRESH");
    $("preset-do-refresh").checked = Boolean(refreshAct);
    $("preset-refresh-paths").value = refreshAct ? (refreshAct.parameters || []).join("\n") : "";
    $("preset-refresh-paths-wrap").hidden = !refreshAct;

    const rowsBox = $("preset-params-rows");
    rowsBox.innerHTML = "";
    const setAct = actions.find((a) => a.type === "SET_PARAMS");
    if (setAct && Array.isArray(setAct.parameters)) {
      setAct.parameters.forEach((p) => addPresetParamRow(p.name, p.value, p.type || "xsd:string", Boolean(p.skip_if_empty), p.fallback_names || []));
    }

    const errs = (preset && preset.stats && preset.stats.recent_errors) || [];
    if (errs.length) {
      $("preset-errors-wrap").hidden = false;
      $("preset-errors-list").innerHTML = errs
        .map((e) => `<li class="mono">${escapeHtml(e.serial_number)} (${escapeHtml([e.manufacturer, e.product_class].filter(Boolean).join(" ") || "-")}): ${escapeHtml(e.error)}</li>`)
        .join("");
    } else {
      $("preset-errors-wrap").hidden = true;
      $("preset-errors-list").innerHTML = "";
    }

    $("preset-active").checked = preset ? Boolean(preset.is_active) : true;
    $("dialog-preset").showModal();
  }

  // --- Profiles ---
  async function loadProfiles() {
    state.profiles = (await apiFetch("/api/v1/profiles")) || [];
    const tbody = $("tbody-profiles");
    if (!state.profiles.length) {
      tbody.innerHTML = `<tr><td colspan="6" class="empty-cell">Belum ada device profile.</td></tr>`;
      return;
    }
    tbody.innerHTML = state.profiles
      .map((p) => {
        const match = [p.oui, p.manufacturer, p.product_class].filter(Boolean).join(" / ") || "Semua (Default)";
        return `<tr>
          <td class="num mono">${p.priority}</td>
          <td><strong>${escapeHtml(p.name)}</strong></td>
          <td class="mono">${escapeHtml(match)}</td>
          <td><span class="badge">${escapeHtml(p.data_model)}</span></td>
          <td><span class="badge ${p.is_active ? "badge-ok" : ""}">${p.is_active ? "Aktif" : "Nonaktif"}</span></td>
          <td class="act">
            <button type="button" class="btn btn-secondary btn-sm" data-edit-profile="${p.id}">Edit</button>
            <button type="button" class="btn btn-danger-outline btn-sm" data-del-profile="${p.id}">Hapus</button>
          </td>
        </tr>`;
      })
      .join("");
  }

  function linesToArr(val) {
    return val.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  }

  function mapToKvLines(obj) {
    if (!obj || typeof obj !== "object") return "";
    return Object.entries(obj)
      .map(([k, arr]) => `${k} = ${(Array.isArray(arr) ? arr : [arr]).join(", ")}`)
      .join("\n");
  }

  function kvLinesToMap(val) {
    const out = {};
    linesToArr(val).forEach((line) => {
      const idx = line.indexOf("=");
      if (idx <= 0) return;
      const key = line.slice(0, idx).trim();
      const paths = csvToArr(line.slice(idx + 1));
      if (key && paths.length) out[key] = paths;
    });
    return out;
  }

  function openProfileDialog(prof = null) {
    $("dialog-profile-title").textContent = prof ? `Edit Profil #${prof.id}` : "Tambah Device Profile";

    $("prof-id").value = prof ? String(prof.id) : "";
    $("prof-name").value = prof ? prof.name : "";
    $("prof-priority").value = prof ? String(prof.priority) : "100";
    $("prof-dm").value = prof ? prof.data_model : "TR-098";
    $("prof-oui").value = prof && prof.oui ? prof.oui : "";
    $("prof-mfg").value = prof && prof.manufacturer ? prof.manufacturer : "";
    $("prof-pc").value = prof && prof.product_class ? prof.product_class : "";

    const pm = (prof && prof.param_map) || {};
    $("prof-rx").value = (pm.rx_power || []).join("\n");
    $("prof-tx").value = (pm.tx_power || []).join("\n");
    $("prof-temp").value = (pm.temperature || []).join("\n");
    $("prof-refresh").value = (prof && prof.refresh_paths ? prof.refresh_paths : []).join("\n");
    $("prof-ssid-tpl").value = pm.ssid_template || "";
    $("prof-pw-tpl").value = pm.wifi_password_template || "";
    $("prof-pw-fb").value = (pm.wifi_password_fallback_templates || []).join("\n");
    $("prof-pppoe").value = (pm.pppoe_username || []).join("\n");
    $("prof-ext-ip").value = (pm.external_ip || []).join("\n");
    $("prof-rx-scale").value = pm.rx_power_scale ?? "";
    $("prof-tx-scale").value = pm.tx_power_scale ?? "";
    $("prof-temp-scale").value = pm.temperature_scale ?? "";
    $("prof-rx-formula").value = pm.rx_power_formula || "";
    $("prof-capabilities").value = mapToKvLines(pm.capabilities);
    $("prof-custom-fields").value = mapToKvLines(pm.custom_fields);
    $("prof-active").checked = prof ? Boolean(prof.is_active) : true;
    $("dialog-profile").showModal();
  }

  // --- SUPERADMIN: AI Chat ---
  const CHAT_STORAGE_KEY = "acs_rust_ai_chat_v1";
  const AI_KEY_STORAGE = "acs_rust_openrouter_key_v1";
  const AI_MODEL_STORAGE = "acs_rust_openrouter_model_v1";

  function syncSavedAiKey() {
    const val = $("chat-key-override").value.trim();
    const remember = $("chat-key-remember").checked;
    try {
      if (remember && val) {
        localStorage.setItem(AI_KEY_STORAGE, val);
        $("btn-chat-key-clear").hidden = false;
        $("chat-model-note").textContent = "Key tersimpan di browser ini";
      } else {
        localStorage.removeItem(AI_KEY_STORAGE);
        $("btn-chat-key-clear").hidden = true;
        $("chat-model-note").textContent = "";
      }
    } catch { /* ignore */ }
  }

  function renderInlineMarkdown(line) {
    const codeTokens = [];
    let safe = escapeHtml(line || "").replace(/`([^`]+)`/g, (_, code) => {
      const idx = codeTokens.length;
      codeTokens.push(`<code class="md-inline-code mono">${code}</code>`);
      return `\u0000CODE${idx}\u0000`;
    });

    safe = safe
      .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
      .replace(/(^|[^\*])\*([^*]+)\*/g, "$1<em>$2</em>")
      .replace(/~~([^~]+)~~/g, "<del>$1</del>");

    return safe.replace(/\u0000CODE(\d+)\u0000/g, (_, i) => codeTokens[Number(i)] || "");
  }

  function isTableDelimiter(line) {
    const trimmed = line.trim();
    if (!trimmed.includes("|") || !trimmed.includes("-")) return false;
    const cells = trimmed.replace(/^\|/, "").replace(/\|$/, "").split("|");
    return cells.length > 0 && cells.every((c) => /^\s*:?-{3,}:?\s*$/.test(c));
  }

  function parseTableRow(line) {
    return line.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
  }

  function parseTableAligns(delimLine) {
    return parseTableRow(delimLine).map((c) => {
      const left = c.startsWith(":");
      const right = c.endsWith(":");
      if (left && right) return "center";
      if (right) return "right";
      return "left";
    });
  }

  function renderSafeMarkdown(text) {
    const lines = String(text || "").replace(/\r\n?/g, "\n").split("\n");
    const out = [];
    let i = 0;

    while (i < lines.length) {
      const line = lines[i];
      const trimmed = line.trim();

      if (!trimmed) {
        i++;
        continue;
      }

      // Fenced code block
      const fenceMatch = trimmed.match(/^```([a-zA-Z0-9_-]*)/);
      if (fenceMatch) {
        const lang = fenceMatch[1];
        const codeLines = [];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith("```")) {
          codeLines.push(escapeHtml(lines[i]));
          i++;
        }
        if (i < lines.length) i++;
        const head = lang ? `<div class="md-code-head mono">${escapeHtml(lang)}</div>` : "";
        out.push(`<div class="md-code-block">${head}<pre class="code-box mono">${codeLines.join("\n")}</pre></div>`);
        continue;
      }

      // GFM Table
      if (trimmed.includes("|") && i + 1 < lines.length && isTableDelimiter(lines[i + 1])) {
        const headers = parseTableRow(line);
        const aligns = parseTableAligns(lines[i + 1]);
        i += 2;
        const rows = [];
        while (i < lines.length && lines[i].trim().includes("|") && lines[i].trim() !== "") {
          rows.push(parseTableRow(lines[i]));
          i++;
        }
        const ths = headers
          .map((h, idx) => `<th style="text-align:${aligns[idx] || "left"}">${renderInlineMarkdown(h)}</th>`)
          .join("");
        const trs = rows
          .map((r) => {
            const tds = headers
              .map((_, idx) => `<td style="text-align:${aligns[idx] || "left"}">${renderInlineMarkdown(r[idx] || "")}</td>`)
              .join("");
            return `<tr>${tds}</tr>`;
          })
          .join("");
        out.push(`<div class="md-table-wrap"><table class="md-table"><thead><tr>${ths}</tr></thead><tbody>${trs}</tbody></table></div>`);
        continue;
      }

      // Heading
      const hMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
      if (hMatch) {
        const level = hMatch[1].length;
        const tag = `h${Math.min(6, level + 2)}`;
        out.push(`<${tag} class="md-h${level}">${renderInlineMarkdown(hMatch[2])}</${tag}>`);
        i++;
        continue;
      }

      // Horizontal rule
      if (/^([-*_])\1{2,}$/.test(trimmed)) {
        out.push(`<hr class="md-hr">`);
        i++;
        continue;
      }

      // Blockquote
      if (trimmed.startsWith(">")) {
        const qLines = [];
        while (i < lines.length && lines[i].trim().startsWith(">")) {
          qLines.push(renderInlineMarkdown(lines[i].trim().replace(/^>\s?/, "")));
          i++;
        }
        out.push(`<blockquote class="md-quote">${qLines.join("<br>")}</blockquote>`);
        continue;
      }

      // Unordered list
      if (/^[-*•]\s+/.test(trimmed)) {
        const items = [];
        while (i < lines.length && /^[-*•]\s+/.test(lines[i].trim())) {
          items.push(`<li>${renderInlineMarkdown(lines[i].trim().replace(/^[-*•]\s+/, ""))}</li>`);
          i++;
        }
        out.push(`<ul class="md-list">${items.join("")}</ul>`);
        continue;
      }

      // Ordered list
      if (/^\d+\.\s+/.test(trimmed)) {
        const items = [];
        while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
          items.push(`<li>${renderInlineMarkdown(lines[i].trim().replace(/^\d+\.\s+/, ""))}</li>`);
          i++;
        }
        out.push(`<ol class="md-list">${items.join("")}</ol>`);
        continue;
      }

      // Paragraph
      const pLines = [];
      while (
        i < lines.length &&
        lines[i].trim() !== "" &&
        !lines[i].trim().startsWith("```") &&
        !/^(#{1,4})\s+/.test(lines[i].trim()) &&
        !/^[-*•]\s+/.test(lines[i].trim()) &&
        !/^\d+\.\s+/.test(lines[i].trim()) &&
        !lines[i].trim().startsWith(">") &&
        !(lines[i].trim().includes("|") && i + 1 < lines.length && isTableDelimiter(lines[i + 1]))
      ) {
        pLines.push(renderInlineMarkdown(lines[i]));
        i++;
      }
      out.push(`<p class="md-p">${pLines.join("<br>")}</p>`);
    }

    return out.join("");
  }

  function renderChatModelsSelect() {
    const q = $("chat-model-search").value.trim().toLowerCase();
    const toolsOnly = $("chat-tools-only").checked;
    const freeOnly = $("chat-free-only").checked;
    const sel = $("chat-model-select");
    const filtered = state.aiModels.filter((m) => {
      if (toolsOnly && !m.supports_tools) return false;
      if (freeOnly && !m.is_free) return false;
      if (q && !m.id.toLowerCase().includes(q) && !m.name.toLowerCase().includes(q)) return false;
      return true;
    });

    if (!filtered.length) {
      sel.innerHTML = `<option value="">-- Tidak ada model cocok --</option>`;
      return;
    }
    const prev = sel.value;
    let savedModel = "";
    try {
      savedModel = localStorage.getItem(AI_MODEL_STORAGE) || "";
    } catch { /* ignore */ }
    const target = filtered.some((m) => m.id === prev)
      ? prev
      : filtered.some((m) => m.id === savedModel)
      ? savedModel
      : filtered.some((m) => m.id === state.aiDefaultModel)
      ? state.aiDefaultModel
      : filtered[0].id;

    sel.innerHTML = filtered
      .map((m) => {
        const tag = m.is_free ? "[FREE]" : m.prompt_price ? `[$${m.prompt_price}/tok]` : "";
        const ctx = m.context_length ? ` (${Math.round(m.context_length / 1024)}k)` : "";
        return `<option value="${escapeHtml(m.id)}" ${m.id === target ? "selected" : ""}>${escapeHtml(m.id)} ${tag}${ctx}</option>`;
      })
      .join("");
  }

  async function loadChatModels(forceRefresh = false) {
    if (!forceRefresh && state.aiModels.length) {
      renderChatModelsSelect();
      return;
    }
    try {
      const resp = await apiFetch(`/api/v1/ai/models${forceRefresh ? "?refresh=true" : ""}`);
      state.aiModels = resp.models || [];
      state.aiDefaultModel = resp.default_model || "";
      $("chat-key-override-wrap").hidden = Boolean(resp.configured);
      renderChatModelsSelect();
    } catch (err) {
      toast(err.message, "error");
    }
  }

  function saveChatHistory() {
    try {
      sessionStorage.setItem(CHAT_STORAGE_KEY, JSON.stringify(state.chatMessages.slice(-40)));
    } catch { /* ignore */ }
  }

  function renderChatMessages() {
    const box = $("chat-messages");
    if (!state.chatMessages.length) {
      box.innerHTML = `
        <div class="chat-welcome">
          <p class="chat-welcome-title">AI Assistant (OpenRouter + Live ACS Tools)</p>
          <p class="muted-note">AI dapat membaca data ONT, telemetri, discovery tree, task error, serta membuat/mengubah <code class="mono">device_profiles</code> secara langsung.</p>
          <div class="starter-grid">
            <button type="button" class="starter-btn" data-prompt="Cek status sistem ACS saat ini dan daftar ONT yang terdaftar.">Cek status sistem &amp; daftar ONT</button>
            <button type="button" class="starter-btn" data-prompt="Ada modem baru masuk, tolong cek daftar ONT terbaru, jalankan discovery jika perlu, dan buatkan device profile-nya.">Analisis modem baru &amp; buat profil</button>
            <button type="button" class="starter-btn" data-prompt="Cek apakah ada task yang FAILED atau ONT dengan sinyal RX lemah (&lt; -25 dBm).">Cek task gagal &amp; sinyal lemah</button>
            <button type="button" class="starter-btn" data-prompt="Buatkan device profile untuk ONT V-SOL V2802D (TR-098) dan tampilkan ringkasannya.">Buat profil V-SOL V2802D</button>
          </div>
        </div>`;
      return;
    }

    box.innerHTML = state.chatMessages
      .map((m, idx) => {
        if (m.role === "user") {
          return `<div class="chat-msg is-user"><div class="md-body">${renderSafeMarkdown(m.content)}</div></div>`;
        }
        let traceHtml = "";
        if (Array.isArray(m.trace) && m.trace.length) {
          const items = m.trace
            .map(
              (t) => `<div class="tool-trace-item">
                <div class="row-between">
                  <strong class="mono">${escapeHtml(t.name)}</strong>
                  <span class="badge ${t.ok ? "badge-ok" : "badge-danger"}">${t.ok ? "OK" : "ERROR"}</span>
                </div>
                <div class="text-muted">${escapeHtml(t.result_summary)}</div>
                <pre class="code-box mono">${escapeHtml(JSON.stringify({ args: t.arguments, result: t.result }, null, 2))}</pre>
              </div>`
            )
            .join("");
          traceHtml = `<details class="tool-trace"><summary>Tool calls (${m.trace.length} dieksekusi)</summary>${items}</details>`;
        }
        const modelPill = m.model ? `<span class="chat-msg-model mono">${escapeHtml(m.model)}</span>` : "";
        return `<div class="chat-msg is-assistant">
          <div class="chat-msg-head">
            <div class="row-between" style="gap:8px;">
              <strong>AI Assistant</strong>
              ${modelPill}
            </div>
            <button type="button" class="btn btn-ghost btn-sm" data-copy-msg-idx="${idx}">Salin</button>
          </div>
          <div class="md-body">${renderSafeMarkdown(m.content)}</div>
          ${traceHtml}
        </div>`;
      })
      .join("");
    box.scrollTop = box.scrollHeight;
  }

  async function sendChatMessage(text) {
    const trimmed = text.trim();
    if (!trimmed) return;
    const btn = $("btn-chat-send");
    const inp = $("chat-input");

    state.chatMessages.push({ role: "user", content: trimmed });
    inp.value = "";
    renderChatMessages();
    saveChatHistory();

    const box = $("chat-messages");
    const thinking = document.createElement("div");
    thinking.className = "chat-msg is-assistant text-muted";
    thinking.textContent = "AI sedang memeriksa data ACS & menjalankan tools...";
    box.appendChild(thinking);
    box.scrollTop = box.scrollHeight;

    btn.disabled = true;
    try {
      const apiMessages = state.chatMessages.map((m) => ({ role: m.role, content: m.content }));
      const res = await apiFetch("/api/v1/ai/chat", {
        method: "POST",
        body: JSON.stringify({
          model: $("chat-model-select").value || null,
          messages: apiMessages,
          api_key_override: $("chat-key-override").value.trim() || null,
        }),
      });
      state.chatMessages.push({
        role: "assistant",
        content: res.reply,
        model: res.model_used || "",
        trace: res.tool_calls_trace || [],
      });
      saveChatHistory();
      renderChatMessages();
    } catch (err) {
      thinking.remove();
      toast(err.message, "error");
    } finally {
      btn.disabled = false;
      inp.focus();
    }
  }

  function openConfirm(title, message, onConfirm) {
    $("confirm-title").textContent = title;
    $("confirm-message").textContent = message;
    state.confirmAction = onConfirm;
    $("dialog-confirm").showModal();
  }

  function closeSidebar() {
    $("sidebar").classList.remove("is-open");
    $("sidebar-backdrop").hidden = true;
  }

  // --- Settings ---
  function computeCwmpBaseUrl() {
    const raw = state.serverUrl.replace(/\/+$/, "");
    try {
      const u = new URL(raw);
      if (!u.port && u.protocol === "http:") {
        return `http://${u.hostname}:7547`;
      }
      return raw;
    } catch {
      return raw;
    }
  }

  async function loadSettings() {
    const s = await apiFetch("/api/v1/settings");
    const cwmpBase = computeCwmpBaseUrl();
    $("cwmp-url-root").value = `${cwmpBase}/`;
    $("cwmp-url-path").value = `${state.serverUrl.replace(/\/+$/, "")}/cwmp`;
    $("setting-inform-interval").value = String(s.inform_interval ?? 300);
    $("setting-auth-enabled").checked = Boolean(s.cwmp_auth_enabled);
    $("setting-cwmp-user").value = s.cwmp_username || "";
    $("setting-cwmp-pass").value = "";
    $("setting-cwmp-pass").placeholder = s.cwmp_password_set
      ? "Tersimpan (kosongkan jika tidak diubah)"
      : "Masukkan password CWMP";
    $("setting-auth-fields").hidden = !s.cwmp_auth_enabled;
    $("setting-connreq-user").value = s.conn_req_username || "";
    $("setting-connreq-pass").value = "";
    $("setting-connreq-pass").placeholder = s.conn_req_password_set
      ? "Tersimpan (kosongkan jika tidak diubah)"
      : "Masukkan password Connection Request";
    $("setting-connreq-clear").checked = false;
    $("setting-updated-at").textContent = s.updated_at
      ? `Diperbarui: ${new Date(s.updated_at).toLocaleString("id-ID")}`
      : "";
  }

  function init() {
    $("btn-toggle-key").addEventListener("click", () => {
      const inp = $("input-api-key");
      inp.type = inp.type === "password" ? "text" : "password";
    });

    $("connect-form").addEventListener("submit", async (e) => {
      e.preventDefault();
      $("connect-error").hidden = true;
      state.serverUrl = $("input-server-url").value.trim().replace(/\/+$/, "");
      state.apiKey = $("input-api-key").value.trim();
      state.remember = $("input-remember").checked;

      if (!state.serverUrl || !state.apiKey) {
        $("connect-error").textContent = "URL server dan API Key wajib diisi.";
        $("connect-error").hidden = false;
        return;
      }

      const btn = $("btn-connect");
      btn.disabled = true;
      try {
        await apiFetch("/api/v1/stats");
        saveSession();
        await enterApp();
      } catch (err) {
        $("connect-error").textContent = err.message;
        $("connect-error").hidden = false;
      } finally {
        btn.disabled = false;
      }
    });

    $("btn-logout").addEventListener("click", () => {
      clearSession();
      if (state.autoRefreshTimer) clearInterval(state.autoRefreshTimer);
      $("chk-auto-refresh").checked = false;
      closeDeviceDrawer();
      $("view-app").hidden = true;
      $("view-connect").hidden = false;
    });

    document.querySelectorAll(".nav-item").forEach((btn) => {
      btn.addEventListener("click", () => switchNav(btn.dataset.nav));
    });

    $("btn-open-sidebar").addEventListener("click", () => {
      $("sidebar").classList.add("is-open");
      $("sidebar-backdrop").hidden = false;
    });
    $("btn-close-sidebar").addEventListener("click", closeSidebar);
    $("sidebar-backdrop").addEventListener("click", closeSidebar);

    $("btn-refresh-view").addEventListener("click", refreshCurrentView);
    $("chk-auto-refresh").addEventListener("change", (e) => {
      if (state.autoRefreshTimer) {
        clearInterval(state.autoRefreshTimer);
        state.autoRefreshTimer = null;
      }
      if (e.target.checked) {
        state.autoRefreshTimer = setInterval(refreshCurrentView, 30000);
      }
    });

    let searchTimer = null;
    $("input-device-search").addEventListener("input", () => {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(() => {
        state.pageOffset = 0;
        loadDevices();
      }, 250);
    });
    $("select-device-status").addEventListener("change", () => {
      state.pageOffset = 0;
      loadDevices();
    });
    $("btn-page-prev").addEventListener("click", () => {
      state.pageOffset = Math.max(0, state.pageOffset - state.pageLimit);
      loadDevices();
    });
    $("btn-page-next").addEventListener("click", () => {
      state.pageOffset += state.pageLimit;
      loadDevices();
    });

    $("tbody-devices").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-open-sn]");
      if (btn) {
        openDeviceDrawer(
          btn.dataset.openSn,
          btn.dataset.openTab || "summary"
        );
      }
    });

    $("btn-close-drawer").addEventListener("click", closeDeviceDrawer);
    $("drawer-backdrop").addEventListener("click", closeDeviceDrawer);
    document.querySelectorAll(".drawer-tabs .tab-btn").forEach((b) => {
      b.addEventListener("click", () => switchDrawerTab(b.dataset.tab));
    });

    $("btn-dev-refresh").addEventListener("click", async () => {
      if (!state.currentDevice) return;
      try {
        const res = await apiFetch(`${deviceApiBase(state.currentDevice.serial_number)}/refresh`, { method: "POST", body: "{}" });
        toast(`Refresh dikirim (Task #${res.task_id})`, "ok");
      } catch (err) {
        toast(err.message, "error");
      }
    });

    $("btn-dev-reboot").addEventListener("click", () => {
      if (!state.currentDevice) return;
      const sn = state.currentDevice.serial_number;
      openConfirm("Reboot ONT", `Kirim perintah reboot ke ONT ${sn}?`, async () => {
        const res = await apiFetch(`${deviceApiBase(sn)}/reboot`, { method: "POST", body: "{}" });
        toast(`Reboot dikirim (Task #${res.task_id})`, "ok");
      });
    });

    $("btn-dev-delete").addEventListener("click", () => {
      if (!state.currentDevice) return;
      const sn = state.currentDevice.serial_number;
      openConfirm("Hapus ONT", `Hapus ONT ${sn} dari database?`, async () => {
        await apiFetch(deviceApiBase(sn), { method: "DELETE" });
        toast(`ONT ${sn} dihapus`, "ok");
        closeDeviceDrawer();
        await loadDevices();
      });
    });

    $("btn-dev-ai-analyze").addEventListener("click", async () => {
      if (!state.currentDevice) return;
      const dev = state.currentDevice;
      const model = [dev.manufacturer, dev.product_class].filter(Boolean).join(" ") || "ONT";
      const prompt = `Analisa ONT spesifik ini (langsung pakai get_device_detail & list_device_tasks, tidak perlu list_devices): Serial Number ${dev.serial_number} (${model}). Cek kondisi telemetri, error task terakhir, dan kelayakan device_profile-nya.`;
      closeDeviceDrawer();
      await switchNav("ai-chat");
      const inp = $("chat-input");
      inp.value = prompt;
      inp.focus();
      inp.setSelectionRange(inp.value.length, inp.value.length);
    });

    $("form-wifi").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!state.currentDevice) return;
      const ssid = $("wifi-ssid").value.trim() || null;
      const password = $("wifi-password").value || null;
      const wlan_index = Number($("wifi-index").value || 1);
      const password_path = $("wifi-pw-path").value.trim() || null;
      try {
        const res = await apiFetch(`${deviceApiBase(state.currentDevice.serial_number)}/wifi`, {
          method: "POST",
          body: JSON.stringify({ ssid, password, wlan_index, password_path }),
        });
        toast(`Perubahan Wi-Fi dikirim (Task #${res.task_id})`, "ok");
      } catch (err) {
        toast(err.message, "error");
      }
    });

    $("btn-add-param-row").addEventListener("click", () => addParamRow());
    $("form-params").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!state.currentDevice) return;
      const parameters = Array.from($("params-rows").querySelectorAll(".param-row"))
        .map((r) => ({
          name: r.querySelector(".p-name").value.trim(),
          value: r.querySelector(".p-val").value,
          type: r.querySelector(".p-type").value,
        }))
        .filter((p) => p.name);
      if (!parameters.length) {
        toast("Isi minimal 1 parameter path", "error");
        return;
      }
      try {
        const res = await apiFetch(`${deviceApiBase(state.currentDevice.serial_number)}/params`, {
          method: "POST",
          body: JSON.stringify({ parameters }),
        });
        toast(`SetParameterValues dikirim (Task #${res.task_id})`, "ok");
      } catch (err) {
        toast(err.message, "error");
      }
    });

    document.querySelectorAll(".chip-row .chip").forEach((c) => {
      c.addEventListener("click", () => {
        $("discover-path").value = c.dataset.path;
      });
    });

    $("form-discover").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!state.currentDevice) return;
      const sn = state.currentDevice.serial_number;
      const path = $("discover-path").value.trim();
      const next_level = $("discover-next-level").checked;
      $("discover-status").textContent = "Mengirim permintaan GetParameterNames...";
      try {
        const res = await apiFetch(`${deviceApiBase(sn)}/discover`, {
          method: "POST",
          body: JSON.stringify({ path, next_level }),
        });
        $("discover-status").textContent = `Menunggu balasan ONT (Task #${res.task_id})...`;
        const done = await pollTaskUntilDone(res.task_id, 15000);
        if (!done) {
          $("discover-status").textContent = `Task #${res.task_id} masih berjalan. Cek tab Task beberapa saat lagi.`;
          return;
        }
        if (done.status === "FAILED") {
          $("discover-status").textContent = `Discovery gagal: ${done.error_message || "Unknown error"}`;
          return;
        }
        const items = (done.payload && done.payload.result) || [];
        $("discover-status").textContent = `Ditemukan ${formatInt(items.length)} parameter.`;
        renderDiscoverTable(items);
      } catch (err) {
        $("discover-status").textContent = "";
        toast(err.message, "error");
      }
    });

    $("tbody-discover").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-copy-path]");
      if (btn) copyText(btn.dataset.copyPath, "Path disalin");
    });

    $("btn-reload-tasks").addEventListener("click", () => {
      if (state.currentDevice) loadDeviceTasks(state.currentDevice.serial_number);
    });

    // Settings
    $("btn-copy-cwmp-root").addEventListener("click", () => copyText($("cwmp-url-root").value, "CWMP URL disalin"));
    $("btn-copy-cwmp-path").addEventListener("click", () => copyText($("cwmp-url-path").value, "CWMP URL disalin"));
    $("setting-auth-enabled").addEventListener("change", (e) => {
      $("setting-auth-fields").hidden = !e.target.checked;
    });
    $("form-settings").addEventListener("submit", async (e) => {
      e.preventDefault();
      const body = {
        inform_interval: Number($("setting-inform-interval").value || 300),
        cwmp_auth_enabled: $("setting-auth-enabled").checked,
        cwmp_username: $("setting-cwmp-user").value.trim(),
        conn_req_username: $("setting-connreq-user").value.trim(),
        clear_conn_req_auth: $("setting-connreq-clear").checked,
      };
      const pass = $("setting-cwmp-pass").value;
      if (pass) body.cwmp_password = pass;
      const crPass = $("setting-connreq-pass").value;
      if (crPass) body.conn_req_password = crPass;
      try {
        await apiFetch("/api/v1/settings", { method: "PUT", body: JSON.stringify(body) });
        toast("Pengaturan ACS disimpan", "ok");
        await loadSettings();
      } catch (err) {
        toast(err.message, "error");
      }
    });

    // Presets
    $("btn-new-preset").addEventListener("click", () => openPresetDialog(null));
    $("preset-freq-mode").addEventListener("change", syncPresetFreqUi);
    $("preset-do-refresh").addEventListener("change", (e) => {
      $("preset-refresh-paths-wrap").hidden = !e.target.checked;
    });
    $("btn-add-preset-param").addEventListener("click", () => addPresetParamRow());
    document.querySelectorAll("[data-cd]").forEach((btn) => {
      btn.addEventListener("click", () => {
        $("preset-freq-mode").value = "cooldown";
        syncPresetFreqUi();
        $("preset-cooldown").value = btn.dataset.cd;
      });
    });
    document.querySelectorAll("[data-preset-tpl]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const tpl = btn.dataset.presetTpl;
        if (tpl === "inform") {
          addPresetParamRow("{root}.ManagementServer.PeriodicInformEnable", "true", "xsd:boolean", false);
          addPresetParamRow("{root}.ManagementServer.PeriodicInformInterval", "{inform_interval}", "xsd:unsignedInt", false);
        } else if (tpl === "connreq") {
          addPresetParamRow("{root}.ManagementServer.ConnectionRequestUsername", "{conn_req_username}", "xsd:string", true);
          addPresetParamRow("{root}.ManagementServer.ConnectionRequestPassword", "{conn_req_password}", "xsd:string", true);
        } else if (tpl === "universal_useradmin") {
          addPresetParamRow("{cap:web_user_name}", "user", "xsd:string", false);
          addPresetParamRow("{cap:web_user_password}", "user1234", "xsd:string", false);
          addPresetParamRow("{cap:web_admin_name}", "admin", "xsd:string", false);
          addPresetParamRow("{cap:web_admin_password}", "Telkomdso123", "xsd:string", false);
        } else if (tpl === "zte_useradmin") {
          addPresetParamRow("InternetGatewayDevice.X_ZTE-COM_UserInfo.UserName", "user", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.X_ZTE-COM_UserInfo.UserPassword", "user1234", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminName", "admin", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.X_ZTE-COM_UserInfo.AdminPassword", "Telkomdso123", "xsd:string", false);
        } else if (tpl === "huawei_useradmin") {
          addPresetParamRow("InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName", "user", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password", "user1234", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName", "admin", "xsd:string", false);
          addPresetParamRow("InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password", "admin1234", "xsd:string", false);
        }
      });
    });

    $("tbody-presets").addEventListener("click", async (e) => {
      const toggleBtn = e.target.closest("[data-toggle-preset]");
      if (toggleBtn) {
        const p = state.presets.find((x) => String(x.id) === toggleBtn.dataset.togglePreset);
        if (p) {
          try {
            await apiFetch(`/api/v1/presets/${p.id}`, {
              method: "PATCH",
              body: JSON.stringify({ is_active: !p.is_active }),
            });
            toast(`Preset ${!p.is_active ? "diaktifkan" : "dinonaktifkan"}`, "ok");
            await loadPresets();
          } catch (err) {
            toast(err.message, "error");
          }
        }
      }
      const editBtn = e.target.closest("[data-edit-preset]");
      if (editBtn) {
        const p = state.presets.find((x) => String(x.id) === editBtn.dataset.editPreset);
        if (p) openPresetDialog(p);
      }
      const resetBtn = e.target.closest("[data-reset-preset]");
      if (resetBtn) {
        const id = resetBtn.dataset.resetPreset;
        try {
          await apiFetch(`/api/v1/presets/${id}/reset-runs`, { method: "POST", body: "{}" });
          toast("Cooldown preset direset; akan dijalankan ulang pada Inform berikutnya", "ok");
        } catch (err) {
          toast(err.message, "error");
        }
      }
      const delBtn = e.target.closest("[data-del-preset]");
      if (delBtn) {
        const p = state.presets.find((x) => String(x.id) === delBtn.dataset.delPreset);
        if (p) {
          openConfirm("Hapus Preset", `Hapus preset "${p.name}"?`, async () => {
            await apiFetch(`/api/v1/presets/${p.id}`, { method: "DELETE" });
            toast("Preset dihapus", "ok");
            await loadPresets();
          });
        }
      }
    });

    $("form-preset").addEventListener("submit", async (e) => {
      e.preventDefault();
      const id = $("preset-id").value;
      const events = Array.from(document.querySelectorAll('input[name="preset-ev"]:checked')).map((c) => c.value);
      if (!events.length) {
        toast("Pilih minimal 1 trigger event", "error");
        return;
      }

      const parameters = Array.from($("preset-params-rows").querySelectorAll(".preset-param-row"))
        .map((r) => ({
          name: r.querySelector(".pp-name").value.trim(),
          fallback_names: csvToArr(r.querySelector(".pp-fallbacks").value),
          value: r.querySelector(".pp-val").value,
          type: r.querySelector(".pp-type").value,
          skip_if_empty: r.querySelector(".pp-skip").checked,
        }))
        .filter((p) => p.name);

      const actions = [];
      if (parameters.length) {
        actions.push({ type: "SET_PARAMS", parameters });
      }
      if ($("preset-do-refresh").checked) {
        actions.push({ type: "REFRESH", parameters: linesToArr($("preset-refresh-paths").value) });
      }
      if (!actions.length) {
        toast("Tambahkan minimal 1 parameter SET_PARAMS atau centang REFRESH", "error");
        return;
      }

      const mode = $("preset-freq-mode").value;
      const cooldown_secs = mode === "once" ? -1 : mode === "every" ? 0 : Math.max(1, Number($("preset-cooldown").value || 86400));

      const body = {
        name: $("preset-name").value.trim(),
        description: $("preset-desc").value.trim(),
        priority: Number($("preset-priority").value || 100),
        is_active: $("preset-active").checked,
        events,
        cooldown_secs,
        force_on_bootstrap: $("preset-force-bootstrap").checked,
        match_filter: {
          data_model: $("preset-dm").value,
          include_manufacturers: csvToArr($("preset-inc-mfg").value),
          exclude_manufacturers: csvToArr($("preset-exc-mfg").value),
          include_product_classes: csvToArr($("preset-inc-pc").value),
          exclude_product_classes: csvToArr($("preset-exc-pc").value),
          include_ouis: csvToArr($("preset-inc-oui").value),
          exclude_ouis: csvToArr($("preset-exc-oui").value),
        },
        actions,
      };

      try {
        if (id) {
          await apiFetch(`/api/v1/presets/${id}`, { method: "PATCH", body: JSON.stringify(body) });
          toast("Preset diperbarui", "ok");
        } else {
          await apiFetch("/api/v1/presets", { method: "POST", body: JSON.stringify(body) });
          toast("Preset dibuat", "ok");
        }
        $("dialog-preset").close();
        await loadPresets();
      } catch (err) {
        toast(err.message, "error");
      }
    });

    // Profiles
    $("btn-new-profile").addEventListener("click", () => openProfileDialog(null));
    $("tbody-profiles").addEventListener("click", (e) => {
      const editBtn = e.target.closest("[data-edit-profile]");
      if (editBtn) {
        const p = state.profiles.find((x) => String(x.id) === editBtn.dataset.editProfile);
        if (p) openProfileDialog(p);
      }
      const delBtn = e.target.closest("[data-del-profile]");
      if (delBtn) {
        const p = state.profiles.find((x) => String(x.id) === delBtn.dataset.delProfile);
        if (p) {
          openConfirm("Hapus Profil", `Hapus device profile "${p.name}"?`, async () => {
            await apiFetch(`/api/v1/profiles/${p.id}`, { method: "DELETE" });
            toast("Profil dihapus", "ok");
            await loadProfiles();
          });
        }
      }
    });

    $("form-profile").addEventListener("submit", async (e) => {
      e.preventDefault();
      const id = $("prof-id").value;
      const body = {
        name: $("prof-name").value.trim(),
        priority: Number($("prof-priority").value || 100),
        data_model: $("prof-dm").value,
        oui: $("prof-oui").value.trim() || null,
        manufacturer: $("prof-mfg").value.trim() || null,
        product_class: $("prof-pc").value.trim() || null,
        is_active: $("prof-active").checked,
        refresh_paths: linesToArr($("prof-refresh").value),
        param_map: {
          rx_power: linesToArr($("prof-rx").value),
          tx_power: linesToArr($("prof-tx").value),
          temperature: linesToArr($("prof-temp").value),
          ssid_template: $("prof-ssid-tpl").value.trim() || null,
          wifi_password_template: $("prof-pw-tpl").value.trim() || null,
          wifi_password_fallback_templates: linesToArr($("prof-pw-fb").value),
          pppoe_username: linesToArr($("prof-pppoe").value),
          external_ip: linesToArr($("prof-ext-ip").value),
          rx_power_scale: $("prof-rx-scale").value ? Number($("prof-rx-scale").value) : null,
          tx_power_scale: $("prof-tx-scale").value ? Number($("prof-tx-scale").value) : null,
          temperature_scale: $("prof-temp-scale").value ? Number($("prof-temp-scale").value) : null,
          rx_power_formula: $("prof-rx-formula").value.trim() || null,
          capabilities: kvLinesToMap($("prof-capabilities").value),
          custom_fields: kvLinesToMap($("prof-custom-fields").value),
        },
      };

      try {
        if (id) {
          await apiFetch(`/api/v1/profiles/${id}`, { method: "PATCH", body: JSON.stringify(body) });
          toast("Profil diperbarui", "ok");
        } else {
          await apiFetch("/api/v1/profiles", { method: "POST", body: JSON.stringify(body) });
          toast("Profil dibuat", "ok");
        }
        $("dialog-profile").close();
        await loadProfiles();
      } catch (err) {
        toast(err.message, "error");
      }
    });

    // Admin AI Chat
    try {
      const savedChat = sessionStorage.getItem(CHAT_STORAGE_KEY);
      if (savedChat) state.chatMessages = JSON.parse(savedChat) || [];
      const savedKey = localStorage.getItem(AI_KEY_STORAGE);
      if (savedKey) {
        $("chat-key-override").value = savedKey;
        $("chat-key-remember").checked = true;
        $("btn-chat-key-clear").hidden = false;
        $("chat-model-note").textContent = "Key tersimpan di browser ini";
      }
    } catch { /* ignore */ }
    renderChatMessages();

    $("chat-key-override").addEventListener("input", syncSavedAiKey);
    $("chat-key-override").addEventListener("change", syncSavedAiKey);
    $("chat-key-remember").addEventListener("change", syncSavedAiKey);
    $("btn-chat-key-clear").addEventListener("click", () => {
      $("chat-key-override").value = "";
      try {
        localStorage.removeItem(AI_KEY_STORAGE);
      } catch { /* ignore */ }
      $("btn-chat-key-clear").hidden = true;
      $("chat-model-note").textContent = "";
      toast("API key OpenRouter dihapus dari browser", "ok");
    });
    $("chat-model-select").addEventListener("change", (e) => {
      try {
        if (e.target.value) localStorage.setItem(AI_MODEL_STORAGE, e.target.value);
      } catch { /* ignore */ }
    });

    $("btn-chat-refresh-models").addEventListener("click", () => loadChatModels(true));
    $("chat-model-search").addEventListener("input", renderChatModelsSelect);
    $("chat-tools-only").addEventListener("change", renderChatModelsSelect);
    $("chat-free-only").addEventListener("change", renderChatModelsSelect);
    $("btn-chat-clear").addEventListener("click", () => {
      state.chatMessages = [];
      saveChatHistory();
      renderChatMessages();
    });
    $("chat-messages").addEventListener("click", (e) => {
      const btn = e.target.closest(".starter-btn");
      if (btn) return sendChatMessage(btn.dataset.prompt || "");
      const copyBtn = e.target.closest("[data-copy-msg-idx]");
      if (copyBtn) {
        const msg = state.chatMessages[Number(copyBtn.dataset.copyMsgIdx)];
        if (msg) copyText(msg.content, "Balasan AI disalin");
      }
    });
    $("form-chat").addEventListener("submit", (e) => {
      e.preventDefault();
      sendChatMessage($("chat-input").value);
    });
    $("chat-input").addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        sendChatMessage($("chat-input").value);
      }
    });

    // Dialog close & confirm
    document.querySelectorAll("[data-close-dialog]").forEach((btn) => {
      btn.addEventListener("click", () => $(btn.dataset.closeDialog).close());
    });
    $("btn-confirm-ok").addEventListener("click", async () => {
      const fn = state.confirmAction;
      state.confirmAction = null;
      $("dialog-confirm").close();
      if (fn) {
        try {
          await fn();
        } catch (err) {
          toast(err.message, "error");
        }
      }
    });

    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !$("device-drawer").hidden) {
        closeDeviceDrawer();
      }
    });

    if (loadSession()) {
      $("input-server-url").value = state.serverUrl;
      $("input-api-key").value = state.apiKey;
      $("input-remember").checked = state.remember;
      enterApp();
    } else {
      $("input-server-url").value = state.serverUrl;
    }
  }

  document.addEventListener("DOMContentLoaded", init);
})();
