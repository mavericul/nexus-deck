// Graficul timpului de joc pe zile, comun pentru Dashboard și pagina jocului: ultimele 7 sau 30 de
// zile, cu data calendaristică sub bare. Intervalul ales se ține minte (implicit 7 zile).
import { getLanguage } from "./i18n.js";

const DAY = 86400;
const RANGE_KEY = "nd.playChartDays";

export function getChartRange() {
  try {
    return localStorage.getItem(RANGE_KEY) === "30" ? 30 : 7;
  } catch {
    return 7;
  }
}

export function setChartRange(n) {
  try {
    localStorage.setItem(RANGE_KEY, String(n === 30 ? 30 : 7));
  } catch {
    /* fără stocare: rămâne doar pentru afișarea curentă */
  }
}

/// Începutul zilei de azi (secunde, ora locală)
export function todayStart() {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return Math.round(d.getTime() / 1000);
}

/// Secundele jucate în fiecare din ultimele `n` zile (ultima = azi). `sessions`: [[start, durată], ...]
export function dayBuckets(sessions, n) {
  const start = todayStart();
  const days = Array.from({ length: n }, (_, i) => ({ t: start - (n - 1 - i) * DAY, sec: 0 }));
  sessions.forEach((s) => {
    if (!Array.isArray(s)) return;
    const [begin, dur] = s;
    if (!(dur > 0)) return;
    const idx = begin >= start ? n - 1 : n - 2 - Math.floor((start - begin - 1) / DAY);
    if (idx >= 0 && idx < n) days[idx].sec += Number(dur) || 0;
  });
  return days;
}

/// HTML-ul graficului. `fmt(sec)` formatează durata din tooltip; clasele vin de la apelant (temă).
export function playChartHtml(days, { fmt, barClass, todayClass = "", emptyClass = "", labelClass = "", height = "h-28" }) {
  const n = days.length;
  const max = Math.max(...days.map((d) => d.sec), 1);
  const locale = getLanguage() === "ro" ? "ro" : "en";
  const dateFmt = new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" });
  // La 30 de zile, o etichetă la 5 zile (numărate de la azi înapoi), ca să nu se suprapună
  const every = n > 10 ? 5 : 1;
  const cols = days
    .map((d, i) => {
      const date = dateFmt.format(new Date(d.t * 1000)).replace(".", "");
      const h = d.sec ? Math.max(5, Math.round((d.sec / max) * 100)) : emptyClass ? 2 : 0;
      const cls = d.sec ? `${barClass} ${i === n - 1 ? todayClass : ""}` : emptyClass;
      return `
        <div class="pc-col flex-1 min-w-0 flex flex-col items-center justify-end h-full" title="${date}: ${d.sec ? fmt(d.sec) : "—"}">
          <div class="pc-bar w-full ${n > 10 ? "rounded-t-[3px]" : "rounded-t"} ${cls}" style="height:${h}%${n > 10 ? "" : ";max-width:3rem"}"></div>
        </div>`;
    })
    .join("");
  const labels = days
    .map((d, i) => {
      const showLabel = (n - 1 - i) % every === 0;
      const date = dateFmt.format(new Date(d.t * 1000)).replace(".", "");
      return `<span class="flex-1 min-w-0 text-center whitespace-nowrap overflow-visible ${labelClass}">${showLabel ? date : ""}</span>`;
    })
    .join("");
  const gap = n > 10 ? "gap-[3px]" : "gap-2";
  return `
    <div class="flex items-end ${gap} ${height}">${cols}</div>
    <div class="flex ${gap} mt-1.5 text-[10px]">${labels}</div>`;
}
