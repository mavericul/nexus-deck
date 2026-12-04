// Pagina unui joc în modul desktop (în locul bibliotecii): banner, Play, statistici din sesiunile de
// joc, graficul ultimelor 30 de zile și backup-urile salvărilor. Setările rămân în fereastra de configurare.
// Dependențele din main.js vin prin initGamePage(), ca la dashboard.
import { t, getLanguage } from "./i18n.js";
import { getChartRange, setChartRange, dayBuckets, playChartHtml } from "./playchart.js";
import { confirmDialog } from "./confirm.js";

let deps = null;
let currentId = null;
let backupsToken = 0;

const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

/// Momentul ultimei sesiuni (ms): `last_played` sau sfârșitul ultimei sesiuni înregistrate.
export function lastPlayedMs(game) {
  let ms = Number(game?.last_played) || 0;
  const s = Array.isArray(game?.play_sessions) ? game.play_sessions : [];
  const last = s[s.length - 1];
  if (Array.isArray(last)) ms = Math.max(ms, (Number(last[0]) + Number(last[1] || 0)) * 1000);
  return ms;
}

/// „ieri”, „acum 3 zile”, „acum 2 luni” în limba interfeței.
export function relativeTime(ms) {
  if (!ms) return "";
  const diff = Math.max(0, Date.now() - ms) / 1000;
  const rtf = new Intl.RelativeTimeFormat(getLanguage() === "ro" ? "ro" : "en", { numeric: "auto" });
  const steps = [
    [60, 1, "second"],
    [3600, 60, "minute"],
    [86400, 3600, "hour"],
    [86400 * 7, 86400, "day"],
    [86400 * 30, 86400 * 7, "week"],
    [86400 * 365, 86400 * 30, "month"],
    [Infinity, 86400 * 365, "year"],
  ];
  if (diff < 90) return t("game.just_now");
  const [, unit, name] = steps.find(([limit]) => diff < limit);
  // Fără ore în „ieri”/„azi”: o sesiune de aseară e „ieri”, nu „acum 14 ore”
  if (name === "hour" && diff >= 3600 * 6) {
    const d = new Date(ms);
    const today = new Date();
    if (d.toDateString() !== today.toDateString()) return rtf.format(-1, "day");
  }
  return rtf.format(-Math.max(1, Math.round(diff / unit)), name);
}

/// „Played yesterday” / „Never played”. Gol când jocul are timp de joc, dar nicio dată (jucat înainte
/// ca NexusDeck să înregistreze sesiunile): nici „niciodată”, nici o dată inventată.
export function lastPlayedLabel(game) {
  const ms = lastPlayedMs(game);
  if (ms) return t("game.played_when", { when: relativeTime(ms) });
  return (game?.playtime_minutes || 0) > 0 ? "" : t("game.never_played");
}

export function initGamePage(d) {
  deps = d;
  const root = document.getElementById("game-page");
  root?.addEventListener("click", onClick);
  root?.addEventListener("contextmenu", (e) => {
    const game = currentGame();
    if (game && e.target.closest("[data-gp-more]")) deps.showContextMenu(e, game);
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && currentId && !document.querySelector(".modal-overlay.open")) closeGamePage();
  });
}

const currentGame = () => deps?.getGames().find((g) => g.id === currentId) || null;
export const isGamePageOpen = () => currentId !== null;

export function openGamePage(game) {
  if (!game) return;
  currentId = game.id;
  document.getElementById("library-header")?.classList.add("hidden");
  document.getElementById("library-content")?.classList.add("hidden");
  const root = document.getElementById("game-page");
  root?.classList.remove("hidden");
  root?.closest("main")?.scrollTo({ top: 0 });
  renderGamePage();
  loadBackups();
  loadAbout();
}

export function closeGamePage() {
  if (currentId === null) return;
  currentId = null;
  document.getElementById("game-page")?.classList.add("hidden");
  document.getElementById("library-header")?.classList.remove("hidden");
  document.getElementById("library-content")?.classList.remove("hidden");
}

/// Apelată de main.js când se schimbă jocurile (pornit / oprit / instalare / setări).
export function refreshGamePage() {
  if (currentId === null) return;
  if (!currentGame()) return closeGamePage();
  renderGamePage(false);
}

function sessionStats(game) {
  const sessions = (Array.isArray(game.play_sessions) ? game.play_sessions : []).filter(Array.isArray);
  const total = sessions.reduce((s, x) => s + (Number(x[1]) || 0), 0);
  const range = getChartRange();
  const sum = (n) => dayBuckets(sessions, n).reduce((s, d) => s + d.sec, 0);
  return {
    count: sessions.length,
    avg: sessions.length ? total / sessions.length : 0,
    week: sum(7),
    month: sum(30),
    range,
    days: dayBuckets(sessions, range),
  };
}

const fmtHours = (sec) => {
  const m = Math.round(sec / 60);
  return m >= 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${m}m`;
};

function actionButton(game) {
  const status = deps.getRunningStatus(game.id);
  const installing = deps.getInstallingPct(game.id);
  if (status === "playing" || status === "starting") {
    return `<button type="button" data-gp="stop" class="gp-btn-main px-7 py-3 rounded-xl bg-red-600 hover:bg-red-500 text-white font-black text-sm flex items-center gap-2.5 shadow-xl transition"><i data-lucide="square" class="w-4 h-4 fill-current"></i>${esc(t("game.btn.stop"))}</button>`;
  }
  if (installing !== undefined) {
    const label = installing > 0 ? t("game.status.installing_pct", { pct: installing.toFixed(0) }) : t("game.status.installing");
    return `<span class="px-7 py-3 rounded-xl bg-cyan-500/15 border border-cyan-500/40 text-cyan-300 font-black text-sm flex items-center gap-2.5"><i data-lucide="loader-2" class="w-4 h-4 animate-spin"></i>${esc(label)}</span>`;
  }
  if (!deps.isInstalled(game)) {
    return `<button type="button" data-gp="install" class="gp-btn-main px-7 py-3 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-black text-sm flex items-center gap-2.5 shadow-xl transition"><i data-lucide="download" class="w-4 h-4"></i>${esc(t("game.btn.install"))}</button>`;
  }
  return `<button type="button" data-gp="play" class="gp-btn-main px-8 py-3 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-black text-sm flex items-center gap-2.5 shadow-xl shadow-emerald-500/30 transition"><i data-lucide="play" class="w-4 h-4 fill-current"></i>${esc(t("game.btn.launch"))}</button>`;
}

function renderGamePage(full = true) {
  const root = document.getElementById("game-page");
  const game = currentGame();
  if (!root || !game) return;
  const art = game.banner_url || game.cover_url || "";
  const stats = sessionStats(game);
  const lp = lastPlayedMs(game);
  const chip = (html, title = "") =>
    `<span class="gp-chip nd-art-chip px-2.5 py-1 rounded-lg text-[11px] font-semibold whitespace-nowrap"${title ? ` title="${esc(title)}"` : ""}>${html}</span>`;
  const chips = [
    `<span class="px-2.5 py-1 rounded-lg text-[11px] font-black uppercase tracking-wider nd-badge-bg border ${deps.getSourceBadgeClass(deps.getSourceTag(game))}">${esc(deps.getSourceBadgeText(game))}</span>`,
    deps.getProtonDbBadgeHtml(game),
    deps.isEmulated(game) ? "" : chip(`<i data-lucide="cpu" class="w-3 h-3 inline -mt-0.5 text-cyan-400"></i> ${esc(deps.getRunnerLabel(game))}`),
    game.use_gamemode !== false && !deps.isWindows ? chip("GameMode") : "",
    game.use_mangohud === true && !deps.isWindows ? chip("MangoHud") : "",
    ...(game.tags || []).map((tag) => chip(esc(tag))),
  ].filter(Boolean).join("");

  // Plăcuțele „7 zile” / „30 de zile” sunt și butoanele care schimbă intervalul graficului
  const statTile = (label, value, sub = "", range = 0) => {
    const tag = range ? "button" : "div";
    const attrs = range
      ? ` type="button" data-gp="range" data-range="${range}" aria-pressed="${stats.range === range}"`
      : "";
    return `
    <${tag}${attrs} class="gp-stat ${range ? "gp-stat-btn" : ""} ${stats.range === range ? "gp-stat-active" : ""} flex flex-col items-stretch justify-start text-left rounded-xl px-3.5 py-2.5 min-w-0">
      <div class="gp-stat-label text-[10px] uppercase tracking-wider font-bold">${esc(label)}</div>
      <div class="gp-stat-value font-display text-lg font-bold mt-0.5 truncate">${esc(value)}</div>
      ${sub ? `<div class="gp-stat-label text-[10px] mt-0.5 truncate">${esc(sub)}</div>` : ""}
    </${tag}>`;
  };

  const chart = playChartHtml(stats.days, {
    fmt: fmtHours,
    barClass: "gp-bar-on",
    emptyClass: "gp-bar-off",
    labelClass: "gp-stat-label font-mono",
  });
  const playedDays = stats.days.filter((d) => d.sec).length;
  const lastWhen = lp ? t("game.played_when", { when: relativeTime(lp) }) : (game.playtime_minutes || 0) > 0 ? "" : t("game.never_played");

  const head = `
    <div class="gp-hero relative h-72 rounded-2xl overflow-hidden border border-slate-800/80">
      ${art ? `<img src="${esc(art)}" alt="" class="absolute inset-0 w-full h-full object-cover" style="object-position: center 30%" onerror="this.remove()">` : ""}
      <div class="gp-hero-shade absolute inset-0"></div>
      <div class="absolute left-6 right-6 bottom-5">
        <button type="button" data-gp="back" class="gp-back nd-art-btn mb-3 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold"><i data-lucide="arrow-left" class="w-3.5 h-3.5"></i>${esc(t("gp.back"))}</button>
        <h1 class="gp-stat-value font-display text-4xl md:text-5xl font-bold tracking-tight leading-none drop-shadow-lg line-clamp-2">${esc(game.title)}</h1>
        <div class="mt-4 flex flex-wrap items-center gap-2.5">
          <span id="gp-action">${actionButton(game)}</span>
          <button type="button" data-gp="settings" class="gp-btn nd-art-btn px-3.5 py-3 rounded-xl text-sm font-bold flex items-center gap-2"><i data-lucide="settings" class="w-4 h-4"></i>${esc(t("gp.settings"))}</button>
          ${deps.isInstalled(game) ? `<button type="button" data-gp="folder" class="gp-btn nd-art-btn px-3.5 py-3 rounded-xl text-sm font-bold flex items-center gap-2" title="${esc(t("ctx.browse"))}"><i data-lucide="folder-open" class="w-4 h-4"></i></button>` : ""}
          <button type="button" data-gp="more" data-gp-more class="gp-btn nd-art-btn px-3.5 py-3 rounded-xl text-sm font-bold flex items-center gap-2" title="${esc(t("gp.more"))}"><i data-lucide="more-horizontal" class="w-4 h-4"></i></button>
          <span class="gp-chips flex flex-wrap items-center gap-2 ml-1">${chips}</span>
        </div>
      </div>
    </div>`;

  const body = `
    <div class="grid grid-cols-1 xl:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)] gap-5 mt-6">
      <section class="gp-panel glass-panel rounded-2xl p-4 border border-slate-800/80 min-w-0">
        <div class="grid grid-cols-2 lg:grid-cols-4 gap-2.5">
          ${statTile(t("dash.this_week"), fmtHours(stats.week), "", 7)}
          ${statTile(t("dash.this_month"), fmtHours(stats.month), "", 30)}
          ${statTile(t("gp.playtime"), deps.formatPlaytime(game.playtime_minutes) || "0m", lastWhen)}
          ${statTile(t("gp.sessions"), String(stats.count), stats.count ? `${t("gp.avg_session")}: ${fmtHours(stats.avg)}` : "")}
        </div>
        <div class="flex items-baseline justify-between mt-5 mb-2">
          <h3 class="gp-stat-value font-display text-sm font-bold">${esc(t(stats.range === 30 ? "dash.this_month" : "dash.this_week"))}</h3>
          <span class="gp-stat-label text-[11px]">${esc(t("gp.days_played", { n: playedDays }))}</span>
        </div>
        ${chart}
        ${stats.count ? "" : `<p class="gp-stat-label text-[11px] mt-3">${esc(t("gp.no_sessions"))}</p>`}
      </section>
      <div class="flex flex-col gap-5 min-w-0">
      <section id="gp-about" class="glass-panel rounded-2xl p-4 border border-slate-800/80 min-w-0 hidden"></section>
      <section class="glass-panel rounded-2xl p-4 border border-slate-800/80 min-w-0">
        <div class="flex items-center justify-between gap-2 mb-2">
          <h3 class="gp-stat-value font-display text-sm font-bold">${esc(t("gp.backups"))}</h3>
          <button type="button" data-gp="settings" class="nd-accent-text text-[11px] font-bold hover:underline">${esc(t("gp.manage"))}</button>
        </div>
        <div id="gp-backups" class="gp-stat-label text-xs">${esc(t("gp.loading"))}</div>
      </section>
      </div>
    </div>`;

  if (full || !root.querySelector("#gp-action")) {
    root.innerHTML = head + body;
  } else {
    // Doar butonul principal și statisticile se schimbă des (pornit / oprit): restul paginii rămâne
    root.querySelector("#gp-action").innerHTML = actionButton(game);
    const tmp = document.createElement("div");
    tmp.innerHTML = body;
    root.querySelector(".gp-panel")?.replaceWith(tmp.querySelector(".gp-panel"));
  }
  deps.createIcons(root);
}

// ------------------------------------------------------------------
// DESPRE JOC (Steam / PCGamingWiki), ținut minte local ca pagina să nu aștepte rețeaua de fiecare dată
// ------------------------------------------------------------------
const ABOUT_TTL_FOUND = 30 * 86400e3;
const ABOUT_TTL_MISSING = 3 * 86400e3;
let aboutToken = 0;

const steamAppIdOf = (game) => (game.id.startsWith("steam_") ? game.id.slice(6) : String(game.steam_app_id || ""));
const aboutCacheKey = (game) => `nd.gameinfo.v1.${getLanguage()}.${game.id}`;

function readAboutCache(game) {
  try {
    const raw = JSON.parse(localStorage.getItem(aboutCacheKey(game)) || "null");
    if (!raw) return undefined;
    const ttl = raw.info ? ABOUT_TTL_FOUND : ABOUT_TTL_MISSING;
    return Date.now() - raw.t < ttl ? raw.info : undefined;
  } catch {
    return undefined;
  }
}

function writeAboutCache(game, info) {
  try {
    localStorage.setItem(aboutCacheKey(game), JSON.stringify({ t: Date.now(), info }));
  } catch {
    /* fără stocare: se cere din nou data viitoare */
  }
}

function renderAbout(box, info, loading = false) {
  if (!box) return;
  if (loading) {
    box.classList.remove("hidden");
    box.innerHTML = `<h3 class="gp-stat-value font-display text-sm font-bold mb-2">${esc(t("gp.about"))}</h3><p class="gp-stat-label text-xs">${esc(t("gp.loading"))}</p>`;
    return;
  }
  if (!info?.description) {
    box.classList.add("hidden");
    box.innerHTML = "";
    return;
  }
  const sourceName = info.source === "steam" ? "Steam" : "PCGamingWiki";
  const facts = [
    [t("gp.developer"), (info.developers || []).join(", ")],
    [t("gp.publisher"), (info.publishers || []).join(", ")],
    [t("gp.release"), info.release],
    [t("gp.genres"), (info.genres || []).join(", ")],
  ].filter(([, v]) => v);
  box.classList.remove("hidden");
  box.innerHTML = `
    <div class="flex items-center justify-between gap-2 mb-2">
      <h3 class="gp-stat-value font-display text-sm font-bold">${esc(t("gp.about"))}</h3>
      ${info.url ? `<button type="button" data-gp="source" data-url="${esc(info.url)}" class="nd-accent-text text-[11px] font-bold hover:underline inline-flex items-center gap-1">${esc(t("gp.view_on", { source: sourceName }))}<i data-lucide="external-link" class="w-3 h-3"></i></button>` : ""}
    </div>
    <p class="gp-stat-value text-sm leading-relaxed">${esc(info.description)}</p>
    ${facts.length ? `<dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1.5 mt-3 pt-3 border-t border-slate-800/80 text-xs">
      ${facts.map(([k, v]) => `<dt class="gp-stat-label">${esc(k)}</dt><dd class="gp-stat-value font-semibold truncate" title="${esc(v)}">${esc(v)}</dd>`).join("")}
    </dl>` : ""}`;
  deps.createIcons(box);
}

async function loadAbout() {
  const game = currentGame();
  const box = document.getElementById("gp-about");
  const invoke = deps.getInvoke();
  // Jocurile emulate (console) nu au pagini pe Steam sau PCGamingWiki
  if (!game || !box || !invoke || deps.isEmulated(game)) return renderAbout(box, null);
  const cached = readAboutCache(game);
  if (cached !== undefined) return renderAbout(box, cached);
  const token = ++aboutToken;
  renderAbout(box, null, true);
  let info = null;
  try {
    info = await invoke("get_game_info", { appId: steamAppIdOf(game) || null, title: game.title, lang: getLanguage() });
  } catch {
    // Fără rețea: nu se ține minte, se încearcă din nou la următoarea deschidere
    if (token === aboutToken && currentId === game.id) renderAbout(box, null);
    return;
  }
  writeAboutCache(game, info || null);
  if (token !== aboutToken || currentId !== game.id) return;
  renderAbout(document.getElementById("gp-about"), info);
}

async function loadBackups() {
  const game = currentGame();
  const box = document.getElementById("gp-backups");
  const invoke = deps.getInvoke();
  if (!game || !box || !invoke) return;
  const token = ++backupsToken;
  let list = [];
  try {
    list = (await invoke("list_game_backups", { gameId: game.id })) || [];
  } catch {
    list = [];
  }
  if (token !== backupsToken || currentId !== game.id) return;
  const label = (b) =>
    b.label === "AUTO_PRE_RESTORE" ? t("backup_auto_pre_restore") : b.label === "AUTO_PRE_LAUNCH" ? t("backup_auto_pre_launch") : b.label || t("backup_manual_label");
  const when = new Intl.DateTimeFormat(getLanguage() === "ro" ? "ro" : "en", { dateStyle: "medium", timeStyle: "short" });
  const rows = list
    .slice(0, 4)
    .map(
      (b) => `
      <div class="flex items-center justify-between gap-3 py-2 border-b border-slate-800/80 last:border-0">
        <div class="min-w-0">
          <div class="gp-stat-value text-xs font-bold truncate">${esc(label(b))}</div>
          <div class="gp-stat-label text-[11px] font-mono">${esc(when.format(new Date(b.created_at * 1000)))} · ${esc(deps.formatBytes(b.size_bytes))}</div>
        </div>
        ${game.save_path ? `<button type="button" data-gp="restore" data-id="${esc(b.id)}" class="shrink-0 px-2.5 py-1 rounded-md bg-emerald-500/15 hover:bg-emerald-500/30 border border-emerald-500/40 text-emerald-300 font-bold text-[11px] transition">${esc(t("backup_restore_btn"))}</button>` : ""}
      </div>`
    )
    .join("");
  const more = list.length > 4 ? `<p class="gp-stat-label text-[11px] mt-1">${esc(t("gp.more_backups", { n: list.length - 4 }))}</p>` : "";
  const create = game.save_path
    ? `<button type="button" data-gp="backup" class="mt-3 px-3.5 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-bold flex items-center gap-1.5 transition"><i data-lucide="archive" class="w-3.5 h-3.5"></i>${esc(t("gp.create_backup"))}</button>`
    : `<p class="gp-stat-label text-[11px] mt-2">${esc(t("gp.no_save_path"))}</p>`;
  box.innerHTML = (rows || `<p class="gp-stat-label text-[11px] py-1">${esc(t("backup_empty_list"))}</p>`) + more + create;
  deps.createIcons(box);
}

async function onClick(e) {
  const btn = e.target.closest("[data-gp]");
  if (!btn) {
    const proton = e.target.closest(".btn-protondb");
    if (proton?.dataset.protonAppid) deps.getInvoke()?.("open_external_url", { url: `https://www.protondb.com/app/${proton.dataset.protonAppid}` });
    return;
  }
  const game = currentGame();
  if (!game) return;
  const invoke = deps.getInvoke();
  switch (btn.dataset.gp) {
    case "back":
      return closeGamePage();
    case "range":
      setChartRange(Number(btn.dataset.range));
      return renderGamePage(false);
    case "play":
      return deps.launchGame(game);
    case "stop":
      return deps.stopGame(game);
    case "install":
      return deps.installGame(game);
    case "settings":
      return deps.openEditModal(game);
    case "source":
      if (btn.dataset.url) invoke?.("open_external_url", { url: btn.dataset.url });
      return;
    case "folder":
      return deps.openGameFolder(game);
    case "more":
      return deps.showContextMenu(e, game);
    case "backup":
      btn.disabled = true;
      try {
        await invoke("create_game_backup", { gameId: game.id, savePath: game.save_path, label: null });
        deps.showToast(t("backup_toast_created"), "success");
      } catch (err) {
        deps.showToast(deps.formatBackupError(err), "error");
      }
      return loadBackups();
    case "restore":
      if (!(await confirmDialog(t("backup_confirm_restore"), { okLabel: t("backup_restore_btn") }))) return;
      try {
        await invoke("restore_game_backup", { gameId: game.id, backupId: btn.dataset.id, savePath: game.save_path });
        deps.showToast(t("backup_toast_restored"), "success");
      } catch (err) {
        deps.showToast(deps.formatBackupError(err), "error");
      }
      return loadBackups();
  }
}
