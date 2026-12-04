// Dashboard (statistici de joc + spațiu pe disc / curățenie) și „About your system”.
// Dependențele din main.js vin prin initDashboard(), ca modulul să nu depindă de starea globală.
import { t } from "./i18n.js";
import { getChartRange, setChartRange, dayBuckets, playChartHtml } from "./playchart.js";
import { confirmDialog } from "./confirm.js";

let deps = null;
let diskReport = null;
let diskScanning = false;
let systemInfoCache = null;
let activeTab = "stats";

const DAY = 86400;

const isWindowsUi = () => document.body.classList.contains("platform-windows");
const MAX_SESSIONS_PER_GAME = 500;

export function initDashboard(d) {
  deps = d;
  document.getElementById("btn-open-dashboard")?.addEventListener("click", openDashboard);
  document.getElementById("close-dashboard-modal")?.addEventListener("click", () => deps.closeModal("dashboard-modal"));
  document.getElementById("dashboard-modal")?.addEventListener("click", (e) => {
    if (e.target.id === "dashboard-modal") deps.closeModal("dashboard-modal");
  });
  document.querySelectorAll("[data-dash-tab]").forEach((btn) =>
    btn.addEventListener("click", () => switchTab(btn.dataset.dashTab))
  );
  document.getElementById("btn-dash-scan")?.addEventListener("click", scanDisk);
  document.getElementById("dash-storage")?.addEventListener("click", onStorageClick);
  // Plăcuțele „7 zile” / „30 de zile” schimbă intervalul graficului
  document.getElementById("dash-stats")?.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-dash-range]");
    if (!btn) return;
    setChartRange(Number(btn.dataset.dashRange));
    renderStats();
  });
}

/// Înregistrează o sesiune de joc: [început (secunde Unix), durată (secunde)].
export function recordPlaySession(game, seconds) {
  if (!game || !(seconds > 2)) return;
  const end = Math.round(Date.now() / 1000);
  const list = Array.isArray(game.play_sessions) ? game.play_sessions : [];
  list.push([end - Math.round(seconds), Math.round(seconds)]);
  if (list.length > MAX_SESSIONS_PER_GAME) list.splice(0, list.length - MAX_SESSIONS_PER_GAME);
  game.play_sessions = list;
}

function openDashboard() {
  deps.openModal("dashboard-modal");
  switchTab(activeTab);
}

function switchTab(tab) {
  activeTab = tab;
  document.querySelectorAll("[data-dash-tab]").forEach((btn) => {
    btn.classList.toggle("dash-tab-active", btn.dataset.dashTab === tab);
  });
  document.getElementById("dash-stats")?.classList.toggle("hidden", tab !== "stats");
  document.getElementById("dash-storage-wrap")?.classList.toggle("hidden", tab !== "storage");
  document.getElementById("dash-storage")?.classList.toggle("hidden", tab !== "storage");
  if (tab === "stats") renderStats();
  else {
    renderStorage();
    if (!diskReport && !diskScanning) scanDisk();
  }
}

// ------------------------------------------------------------------
// FORMATARE
// ------------------------------------------------------------------
const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

export function fmtBytes(bytes) {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = bytes;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

function fmtDuration(seconds) {
  const m = Math.round((seconds || 0) / 60);
  if (m < 60) return t("dash.minutes", { n: m });
  const h = Math.floor(m / 60);
  const rest = m % 60;
  return rest ? t("dash.hours_minutes", { h, m: rest }) : t("dash.hours", { h });
}

function sourceOf(g) {
  const id = String(g.id || "");
  if (id.startsWith("steam_")) return "steam";
  if (id.startsWith("epic_")) return "epic";
  if (id.startsWith("gog_")) return "gog";
  if (id.startsWith("emu_") || g.source === "emulator") return "emulator";
  if (g.source === "lutris") return "lutris";
  return "custom";
}

const SOURCE_LABEL = { steam: "Steam", epic: "Epic Games", gog: "GOG", lutris: "Lutris", emulator: null, custom: null };
const sourceLabel = (s) => SOURCE_LABEL[s] || t(`dash.source_${s}`);

// ------------------------------------------------------------------
// STATISTICI
// ------------------------------------------------------------------
function renderStats() {
  const root = document.getElementById("dash-stats");
  if (!root) return;
  const games = deps.getGames();
  const now = Math.round(Date.now() / 1000);

  let week = 0;
  let month = 0;
  let sessionCount = 0;
  let sessionTotal = 0;
  const allSessions = [];
  const perGameMonth = new Map();

  games.forEach((g) => {
    (g.play_sessions || []).forEach(([start, dur]) => {
      if (!(dur > 0)) return;
      sessionCount++;
      sessionTotal += dur;
      const end = start + dur;
      if (end >= now - 30 * DAY) {
        perGameMonth.set(g.id, (perGameMonth.get(g.id) || 0) + dur);
      }
      allSessions.push([start, dur]);
    });
  });

  const allTimeMin = games.reduce((sum, g) => sum + (g.playtime_minutes || 0), 0);
  const installed = games.filter((g) => deps.checkInstalled(g)).length;
  const bySource = {};
  games.forEach((g) => {
    const s = sourceOf(g);
    bySource[s] = (bySource[s] || 0) + 1;
  });

  const topPlayed = games
    .filter((g) => (g.playtime_minutes || 0) > 0)
    .sort((a, b) => (b.playtime_minutes || 0) - (a.playtime_minutes || 0))
    .slice(0, 8);
  const topMax = topPlayed[0]?.playtime_minutes || 1;

  const topMonth = [...perGameMonth.entries()]
    .sort((a, b) => b[1] - a[1])
    .slice(0, 5)
    .map(([id, sec]) => ({ game: games.find((g) => g.id === id), sec }))
    .filter((x) => x.game);

  const recent = games
    .filter((g) => g.last_played)
    .sort((a, b) => b.last_played - a.last_played)
    .slice(0, 5);

  const range = getChartRange();
  const days = dayBuckets(allSessions, range);
  // Totalurile din plăcuțe pe aceleași zile calendaristice ca graficul, ca să se potrivească
  const sumDays = (n) => dayBuckets(allSessions, n).reduce((acc, d) => acc + d.sec, 0);
  week = sumDays(7);
  month = sumDays(30);
  const locale = document.documentElement.lang || undefined;

  const tile = (label, value, sub = "", r = 0) => {
    const tag = r ? "button" : "div";
    const attrs = r ? ` type="button" data-dash-range="${r}" aria-pressed="${range === r}"` : "";
    return `
    <${tag}${attrs} class="dash-card ${r ? "dash-card-btn" : ""} ${range === r ? "dash-card-active" : ""} flex flex-col items-stretch justify-start text-left rounded-xl p-3">
      <div class="text-[10px] uppercase tracking-wider dash-muted font-bold">${esc(label)}</div>
      <div class="font-display text-xl font-bold dash-strong mt-0.5">${esc(value)}</div>
      ${sub ? `<div class="text-[10px] dash-muted mt-0.5">${esc(sub)}</div>` : ""}
    </${tag}>`;
  };

  root.innerHTML = `
    <div class="grid grid-cols-2 md:grid-cols-4 gap-2.5">
      ${tile(t("dash.this_week"), fmtDuration(week), "", 7)}
      ${tile(t("dash.this_month"), fmtDuration(month), "", 30)}
      ${tile(t("dash.all_time"), fmtDuration(allTimeMin * 60))}
      ${tile(t("dash.sessions"), String(sessionCount), sessionCount ? t("dash.avg_session", { d: fmtDuration(sessionTotal / sessionCount) }) : "")}
    </div>

    <div class="dash-card rounded-xl p-3.5">
      <div class="flex items-center justify-between mb-2">
        <h4 class="font-display text-xs font-bold dash-strong">${esc(t(range === 30 ? "dash.this_month" : "dash.this_week"))}</h4>
        <span class="text-[10px] dash-muted">${esc(t("dash.sessions_note"))}</span>
      </div>
      ${playChartHtml(days, { fmt: fmtDuration, barClass: "dash-bar", todayClass: "dash-bar-today", labelClass: "dash-muted", height: "h-24" })}
    </div>

    <div class="grid md:grid-cols-2 gap-2.5">
      <div class="dash-card rounded-xl p-3.5">
        <h4 class="font-display text-xs font-bold dash-strong mb-2">${esc(t("dash.most_played"))}</h4>
        ${
          topPlayed.length
            ? topPlayed
                .map(
                  (g) => `
          <div class="mb-1.5">
            <div class="flex justify-between gap-2 text-[11px]"><span class="truncate dash-strong">${esc(g.title)}</span><span class="dash-muted shrink-0">${esc(fmtDuration((g.playtime_minutes || 0) * 60))}</span></div>
            <div class="dash-track h-1 rounded-full mt-0.5"><div class="dash-fill h-full rounded-full" style="width:${((g.playtime_minutes || 0) / topMax) * 100}%"></div></div>
          </div>`
                )
                .join("")
            : `<p class="text-[11px] dash-muted">${esc(t("dash.no_playtime"))}</p>`
        }
      </div>
      <div class="space-y-2.5">
        <div class="dash-card rounded-xl p-3.5">
          <h4 class="font-display text-xs font-bold dash-strong mb-2">${esc(t("dash.top_month"))}</h4>
          ${
            topMonth.length
              ? topMonth
                  .map(
                    ({ game, sec }) =>
                      `<div class="flex justify-between gap-2 text-[11px] py-0.5"><span class="truncate dash-strong">${esc(game.title)}</span><span class="dash-muted shrink-0">${esc(fmtDuration(sec))}</span></div>`
                  )
                  .join("")
              : `<p class="text-[11px] dash-muted">${esc(t("dash.no_sessions"))}</p>`
          }
        </div>
        <div class="dash-card rounded-xl p-3.5">
          <h4 class="font-display text-xs font-bold dash-strong mb-2">${esc(t("dash.recent"))}</h4>
          ${
            recent.length
              ? recent
                  .map(
                    (g) =>
                      `<div class="flex justify-between gap-2 text-[11px] py-0.5"><span class="truncate dash-strong">${esc(g.title)}</span><span class="dash-muted shrink-0">${esc(new Date(g.last_played).toLocaleDateString(locale))}</span></div>`
                  )
                  .join("")
              : `<p class="text-[11px] dash-muted">${esc(t("dash.no_playtime"))}</p>`
          }
        </div>
      </div>
    </div>

    <div class="dash-card rounded-xl p-3.5">
      <h4 class="font-display text-xs font-bold dash-strong mb-2">${esc(t("dash.library"))}</h4>
      <div class="flex flex-wrap gap-2 text-[11px]">
        <span class="dash-chip">${esc(t("dash.total_games", { n: games.length }))}</span>
        <span class="dash-chip">${esc(t("dash.installed_games", { n: installed }))}</span>
        <span class="dash-chip">${esc(t("dash.favorite_games", { n: games.filter((g) => g.favorite).length }))}</span>
        ${Object.entries(bySource)
          .sort((a, b) => b[1] - a[1])
          .map(([s, n]) => `<span class="dash-chip">${esc(sourceLabel(s))}: ${n}</span>`)
          .join("")}
      </div>
    </div>`;
}

// ------------------------------------------------------------------
// SPAȚIU PE DISC
// ------------------------------------------------------------------
function installDirFor(g) {
  if (String(g.id).startsWith("gog_")) return g.gog_install_path || null;
  if (String(g.id).startsWith("steam_") || String(g.id).startsWith("epic_")) return null;
  const exe = String(g.exe_path || "");
  if (!exe || exe.includes("://") || !/^([a-zA-Z]:)?[\\/]/.test(exe)) return null;
  return gameRootFromExe(exe);
}

// Folderele „tehnice” în care stă de obicei executabilul: urcăm până la folderul jocului
const GENERIC_EXE_DIRS = new Set([
  "bin", "bin32", "bin64", "binaries", "win32", "win64", "x64", "x86", "x86_64", "amd64",
  "retail", "shipping", "release", "exe", "system", "program",
]);

function gameRootFromExe(exe) {
  const sep = exe.includes("\\") && !exe.includes("/") ? "\\" : "/";
  const parts = exe.split(/[\\/]/);
  parts.pop(); // executabilul
  while (parts.length > 2 && GENERIC_EXE_DIRS.has(parts[parts.length - 1].toLowerCase())) parts.pop();
  // (Jocurile Unreal Engine, <joc>/<proiect>/Binaries/Win64, urcă încă un nivel în backend, lângă Engine)
  const dir = parts.join(sep);
  // Nu măsurăm rădăcina prefixului sau Program Files întreg
  if (/[\\/]drive_c$/i.test(dir) || /[\\/]program files( \(x86\))?$/i.test(dir)) return null;
  return dir || null;
}

async function scanDisk() {
  const invoke = deps.getInvoke();
  if (!invoke || diskScanning) return;
  diskScanning = true;
  renderStorage();
  try {
    const games = deps
      .getGames()
      .filter((g) => sourceOf(g) !== "emulator")
      .map((g) => ({
        id: g.id,
        title: g.title || g.id,
        install_dir: installDirFor(g),
        wine_prefix: g.wine_prefix || null,
        runner_path: g.runner_path || null,
      }));
    const defaultRunner = deps.getDefaultRunner?.();
    if (defaultRunner) games.push({ id: "__default_runner", title: "", install_dir: null, wine_prefix: null, runner_path: defaultRunner });
    diskReport = await invoke("get_disk_report", { games, prefixBase: deps.getLauncherPrefs().prefixDir || null });
  } catch (e) {
    deps.showToast(t("toast.error_generic", { err: String(e) }), "error");
  } finally {
    diskScanning = false;
    renderStorage();
  }
}

function renderStorage() {
  const root = document.getElementById("dash-storage");
  const btn = document.getElementById("btn-dash-scan");
  if (btn) {
    btn.disabled = diskScanning;
    btn.querySelector("span").textContent = diskScanning ? t("dash.scanning") : t("dash.rescan");
  }
  if (!root) return;
  if (!diskReport) {
    const scanningText = isWindowsUi() ? t("dash.scanning_long_win") : t("dash.scanning_long");
    root.innerHTML = `<p class="text-[11px] dash-muted py-6 text-center">${esc(diskScanning ? scanningText : t("dash.scan_hint"))}</p>`;
    return;
  }
  const r = diskReport;
  // Pe Windows nu există prefixe Wine și runneri: doar jocurile
  const win = isWindowsUi();
  // Totaluri fără dubluri: un folder inclus în altul (ex. Far Cry 5 în folderul Ubisoft Connect) se
  // numără o dată, la fel un prefix folosit de mai multe jocuri; jocurile instalate în prefix se
  // scad din prefix, fiindcă sunt numărate deja la jocuri.
  const norm = (p) => String(p || "").replace(/[\\/]+$/, "");
  const inside = (child, parent) => child === parent || child.startsWith(parent + "/") || child.startsWith(parent + "\\");
  const dirs = new Map();
  r.games.forEach((g) => { if (g.install_dir) dirs.set(norm(g.install_dir), g); });
  const topDirs = [...dirs.entries()].filter(([d]) => ![...dirs.keys()].some((o) => o !== d && inside(d, o)));
  const gamesTotal = topDirs.reduce((s, [, g]) => s + g.game_bytes, 0);
  const prefixes = new Map();
  r.games.forEach((g) => { if (g.prefix) prefixes.set(norm(g.prefix), g.prefix_total_bytes ?? g.prefix_bytes); });
  const prefixNet = new Map(
    [...prefixes.entries()].map(([pfx, gross]) => [
      pfx,
      Math.max(0, gross - topDirs.filter(([d]) => inside(d, pfx)).reduce((s, [, g]) => s + g.game_bytes, 0)),
    ])
  );
  const prefixTotal = [...prefixNet.values()].reduce((s, b) => s + b, 0);
  // Pe fiecare rând: jocul fără alte jocuri din folderul lui, iar prefixul fără jocurile instalate în el
  const rowGame = (g) => {
    if (!g.install_dir) return 0;
    const d = norm(g.install_dir);
    const nested = [...dirs.entries()]
      .filter(([o]) => o !== d && inside(o, d) && ![...dirs.keys()].some((m) => m !== o && m !== d && inside(o, m) && inside(m, d)))
      .reduce((s, [, og]) => s + og.game_bytes, 0);
    return Math.max(0, g.game_bytes - nested);
  };
  const rowPrefix = (g) => (!win && g.prefix ? prefixNet.get(norm(g.prefix)) ?? g.prefix_bytes : 0);
  const rows = r.games
    .map((g) => ({ ...g, game_bytes: rowGame(g), prefix_bytes: rowPrefix(g) }))
    .sort((a, b) => b.game_bytes + b.prefix_bytes - (a.game_bytes + a.prefix_bytes));
  const runnersTotal = r.runners.reduce((s, x) => s + x.bytes, 0);
  const orphans = r.prefixes.filter((p) => !p.in_use);
  const unusedRunners = r.runners.filter((x) => !x.in_use);
  const shaderCaches = r.shader_caches || [];
  const steamCompat = r.steam_compat || [];
  const sum = (list) => list.reduce((s, x) => s + x.bytes, 0);
  const reclaim =
    sum(orphans) + sum(unusedRunners) + sum(shaderCaches.filter((x) => x.location === "uninstalled"));
  const maxGame = Math.max(...rows.map((g) => g.game_bytes + g.prefix_bytes), 1);

  const tile = (label, value) => `
    <div class="dash-card rounded-xl p-3">
      <div class="text-[10px] uppercase tracking-wider dash-muted font-bold">${esc(label)}</div>
      <div class="font-display text-lg font-bold dash-strong mt-0.5">${esc(value)}</div>
    </div>`;

  const itemRow = (item, kind, chip = "") => `
    <div class="flex items-center gap-2 py-1.5 border-b dash-divider last:border-0">
      <div class="flex-1 min-w-0">
        <div class="text-[11px] dash-strong truncate" title="${esc(item.path)}">${esc(item.name)}${
          chip ? ` <span class="dash-chip ml-1">${esc(chip)}</span>` : ""
        }</div>
        <div class="text-[10px] dash-muted truncate">${esc(item.path)}</div>
      </div>
      <span class="text-[11px] dash-muted shrink-0 font-mono">${esc(fmtBytes(item.bytes))}</span>
      ${
        item.in_use
          ? `<span class="dash-chip shrink-0">${esc(t("dash.in_use"))}</span>`
          : `<button type="button" data-dash-delete="${esc(item.path)}" data-dash-kind="${kind}" data-dash-name="${esc(item.name)}" class="dash-delete shrink-0 text-[10px] font-bold px-2 py-1 rounded-md">${esc(t("dash.delete"))}</button>`
      }
    </div>`;

  const tiles = win
    ? `<div class="grid grid-cols-2 gap-2.5">
      ${tile(t("dash.games_size"), fmtBytes(gamesTotal))}
      ${tile(t("dash.games_measured"), String(rows.length))}
    </div>`
    : `<div class="grid grid-cols-2 md:grid-cols-4 gap-2.5">
      ${tile(t("dash.games_size"), fmtBytes(gamesTotal))}
      ${tile(t("dash.prefixes_size"), fmtBytes(prefixTotal))}
      ${tile(t("dash.runners_size"), fmtBytes(runnersTotal))}
      ${tile(t("dash.reclaimable"), fmtBytes(reclaim))}
    </div>`;

  root.innerHTML = `
    ${tiles}

    <div class="dash-card rounded-xl p-3.5">
      <h4 class="font-display text-xs font-bold dash-strong mb-2">${esc(t("dash.per_game"))}</h4>
      ${
        rows.length
          ? rows
              .slice(0, 25)
              .map(
                (g) => `
        <div class="mb-1.5">
          <div class="flex justify-between gap-2 text-[11px]">
            <span class="truncate dash-strong" title="${esc(g.install_dir || g.prefix || "")}">${esc(g.title)}</span>
            <span class="dash-muted shrink-0 font-mono">${esc(fmtBytes(g.game_bytes + g.prefix_bytes))}${
                  g.prefix_bytes ? ` <span class="opacity-70">(${esc(t("dash.prefix_part", { size: fmtBytes(g.prefix_bytes) }))})</span>` : ""
                }</span>
          </div>
          <div class="dash-track h-1 rounded-full mt-0.5 flex overflow-hidden">
            <div class="dash-fill h-full" style="width:${(g.game_bytes / maxGame) * 100}%"></div>
            <div class="dash-fill-2 h-full" style="width:${(g.prefix_bytes / maxGame) * 100}%"></div>
          </div>
        </div>`
              )
              .join("")
          : `<p class="text-[11px] dash-muted">${esc(t("dash.no_installs"))}</p>`
      }
    </div>

    ${
      !win && r.runners.length
        ? `<div class="dash-card rounded-xl p-3.5">
      <h4 class="font-display text-xs font-bold dash-strong mb-1">${esc(t("dash.runners"))}</h4>
      <p class="text-[10px] dash-muted mb-1.5">${esc(t("dash.runners_hint"))}</p>
      ${r.runners.map((x) => itemRow(x, "runner")).join("")}
    </div>`
        : ""
    }

    ${
      win
        ? ""
        : `<div class="dash-card rounded-xl p-3.5">
      <h4 class="font-display text-xs font-bold dash-strong mb-1">${esc(t("dash.prefixes"))}</h4>
      <p class="text-[10px] dash-muted mb-1.5">${esc(t("dash.prefixes_hint"))}</p>
      ${r.prefixes.length ? r.prefixes.map((x) => itemRow(x, "prefix")).join("") : `<p class="text-[11px] dash-muted">${esc(t("dash.no_prefixes"))}</p>`}
    </div>`
    }

    ${
      !win && shaderCaches.length
        ? `<div class="dash-card rounded-xl p-3.5">
      <div class="flex justify-between gap-2 mb-1">
        <h4 class="font-display text-xs font-bold dash-strong">${esc(t("dash.shader_cache"))}</h4>
        <span class="text-[11px] dash-muted font-mono shrink-0">${esc(fmtBytes(sum(shaderCaches)))}</span>
      </div>
      <p class="text-[10px] dash-muted mb-1.5">${esc(t("dash.shader_cache_hint"))}</p>
      ${shaderCaches
        .map((x) => itemRow(x, "shadercache", x.location === "uninstalled" ? t("dash.not_installed") : ""))
        .join("")}
    </div>`
        : ""
    }

    ${
      !win && steamCompat.length
        ? `<div class="dash-card rounded-xl p-3.5">
      <div class="flex justify-between gap-2 mb-1">
        <h4 class="font-display text-xs font-bold dash-strong">${esc(t("dash.steam_compat"))}</h4>
        <span class="text-[11px] dash-muted font-mono shrink-0">${esc(fmtBytes(sum(steamCompat)))}</span>
      </div>
      <p class="text-[10px] dash-muted mb-1.5">${esc(t("dash.steam_compat_hint"))}</p>
      ${steamCompat.map((x) => itemRow(x, "compatdata")).join("")}
    </div>`
        : ""
    }`;
}

async function onStorageClick(e) {
  const btn = e.target.closest("[data-dash-delete]");
  if (!btn) return;
  const path = btn.dataset.dashDelete;
  const kind = btn.dataset.dashKind;
  const confirmKey = {
    runner: "dash.confirm_runner",
    shadercache: "dash.confirm_shadercache",
    compatdata: "dash.confirm_compatdata",
  }[kind] || "dash.confirm_prefix";
  if (btn.disabled) return;
  btn.disabled = true;
  const ok = await confirmDialog(t(confirmKey, { name: btn.dataset.dashName }), { danger: true });
  btn.disabled = false;
  if (!ok) return;
  const invoke = deps.getInvoke();
  btn.disabled = true;
  try {
    await invoke("delete_cleanup_item", { path, kind, prefixBase: deps.getLauncherPrefs().prefixDir || null });
    deps.showToast(t("dash.deleted", { name: btn.dataset.dashName }), "success");
    if (diskReport) {
      const list =
        {
          runner: diskReport.runners,
          shadercache: diskReport.shader_caches,
          compatdata: diskReport.steam_compat,
        }[kind] || diskReport.prefixes;
      const idx = list.findIndex((x) => x.path === path);
      if (idx >= 0) list.splice(idx, 1);
    }
    renderStorage();
    if (kind === "runner") deps.onRunnersChanged?.();
  } catch (err) {
    btn.disabled = false;
    deps.showToast(t("toast.error_generic", { err: String(err) }), "error");
  }
}

// ------------------------------------------------------------------
// ABOUT YOUR SYSTEM
// ------------------------------------------------------------------
export async function renderSystemInfo() {
  const root = document.getElementById("about-system-info");
  const invoke = deps?.getInvoke();
  if (!root || !invoke) return;
  try {
    if (!systemInfoCache) systemInfoCache = await invoke("get_system_info");
  } catch (e) {
    root.innerHTML = `<p class="text-[11px] text-slate-500">${esc(String(e))}</p>`;
    return;
  }
  const s = systemInfoCache;
  const row = (label, value) =>
    value
      ? `<div class="flex justify-between items-start gap-3"><span class="text-slate-400 shrink-0">${esc(label)}</span><span class="about-sys-value font-medium break-words min-w-0">${value}</span></div>`
      : "";
  const cpuDetails = [
    s.cpu_cores ? t("about.cores", { n: s.cpu_cores }) : null,
    t("about.threads", { n: s.cpu_threads }),
    s.cpu_max_mhz ? `${(s.cpu_max_mhz / 1000).toFixed(2)} GHz` : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const gpus = (s.gpus || [])
    .map((g) => {
      const extra = [g.vram_bytes ? fmtBytes(g.vram_bytes) : null, g.driver].filter(Boolean).join(" · ");
      return `${esc(g.name)}${extra ? `<span class="block text-[10px] text-slate-500">${esc(extra)}</span>` : ""}`;
    })
    .join('<span class="block h-1"></span>');
  const ramPct = s.ram_total_bytes ? Math.round((s.ram_used_bytes / s.ram_total_bytes) * 100) : 0;
  const disks = (s.disks || [])
    .map((d) => {
      const used = d.total_bytes - d.available_bytes;
      const pct = d.total_bytes ? Math.min(100, (used / d.total_bytes) * 100) : 0;
      const meta = [d.kind, d.fs].filter(Boolean).join(" · ");
      return `<div class="space-y-1">
        <div class="flex justify-between gap-3 text-[11px]">
          <span class="truncate about-sys-value" style="text-align:left" title="${esc(d.name)}">${esc(d.mount)}${meta ? ` <span class="text-slate-500">${esc(meta)}</span>` : ""}</span>
          <span class="text-slate-400 shrink-0">${esc(t("about.disk_free", { free: fmtBytes(d.available_bytes), total: fmtBytes(d.total_bytes) }))}</span>
        </div>
        <div class="about-disk-bar h-1.5 rounded-full overflow-hidden"><div class="about-disk-fill h-full rounded-full" style="width:${pct}%"></div></div>
      </div>`;
    })
    .join("");

  root.innerHTML = `
    ${row(t("about.os"), esc(s.os))}
    ${row(t("about.kernel"), esc(s.kernel || ""))}
    ${row(t("about.desktop"), esc(s.desktop || ""))}
    ${row(t("about.cpu"), `${esc(s.cpu)}${cpuDetails ? `<span class="block text-[10px] text-slate-500">${esc(cpuDetails)}</span>` : ""}`)}
    ${row(t("about.gpu"), gpus || esc(t("about.unknown")))}
    ${row(
      t("about.ram"),
      `${esc(fmtBytes(s.ram_total_bytes))}<span class="block text-[10px] text-slate-500">${esc(t("about.ram_used", { used: fmtBytes(s.ram_used_bytes), pct: ramPct }))}</span>`
    )}
    ${
      disks
        ? `<div class="pt-1 space-y-2"><span class="text-slate-400">${esc(t("about.storage"))}</span>${disks}</div>`
        : ""
    }`;
}
