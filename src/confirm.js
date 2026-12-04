// Fereastra de confirmare a aplicației (în tema ei), în locul celei a sistemului.
// window.confirm nu se mai folosește deloc: pluginul de dialog din Tauri îl înlocuiește cu o variantă
// asincronă care întoarce un Promise, deci `if (!confirm(...))` nu aștepta răspunsul (un Promise e
// mereu „adevărat”) și acțiunea pornea cu fereastra încă deschisă. Toate confirmările trec pe aici și
// se așteaptă cu `await`.
import { t } from "./i18n.js";

const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

let pending = null; // { resolve, overlay, onKey }

function finish(result) {
  if (!pending) return;
  const { resolve, overlay, onKey, previousFocus } = pending;
  pending = null;
  window.removeEventListener("keydown", onKey, true);
  overlay.classList.remove("open");
  setTimeout(() => overlay.remove(), 250);
  previousFocus?.focus?.({ preventScroll: true });
  resolve(result);
}

/// `danger`: buton roșu „Șterge” și iconiță de avertizare; altfel butonul în culoarea temei.
export function confirmDialog(message, { danger = false, okLabel, title } = {}) {
  // O singură fereastră deschisă: una nouă o închide pe cea veche (ca anulare)
  finish(false);

  const overlay = document.createElement("div");
  overlay.className = "modal-overlay nd-confirm fixed inset-0 flex items-center justify-center p-4";
  overlay.style.zIndex = "90";
  overlay.setAttribute("role", "alertdialog");
  overlay.setAttribute("aria-modal", "true");
  const icon = danger
    ? '<i data-lucide="alert-triangle" class="w-5 h-5 text-red-400"></i>'
    : '<i data-lucide="help-circle" class="w-5 h-5 text-cyan-400"></i>';
  const okClass = danger
    ? "px-5 py-2 rounded-xl bg-red-600 hover:bg-red-500 text-white text-xs font-bold shadow-lg transition flex items-center gap-1.5"
    : "px-5 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-bold shadow-lg transition flex items-center gap-1.5";
  overlay.innerHTML = `
    <div class="modal-box w-full max-w-md glass-panel rounded-2xl border border-slate-700/80 p-6 space-y-4 shadow-2xl">
      <h2 class="text-base font-bold text-white flex items-center gap-2 border-b border-slate-800 pb-3">
        ${icon} <span>${esc(title || t(danger ? "dialog.title_delete" : "dialog.title"))}</span>
      </h2>
      <p class="nd-confirm-text text-sm text-slate-300 leading-relaxed whitespace-pre-line">${esc(message)}</p>
      <div class="pt-3 border-t border-slate-800 flex justify-end gap-2">
        <button type="button" data-confirm="cancel" class="px-4 py-2 rounded-xl bg-slate-800 text-slate-300 text-xs font-bold hover:bg-slate-700 transition">${esc(t("dialog.cancel"))}</button>
        <button type="button" data-confirm="ok" class="${okClass}">${danger ? '<i data-lucide="trash-2" class="w-4 h-4"></i>' : ""}${esc(okLabel || t(danger ? "dialog.delete" : "dialog.yes"))}</button>
      </div>
    </div>`;

  return new Promise((resolve) => {
    const onKey = (e) => {
      // În captură, ca Esc / Enter să nu ajungă la fereastra sau pagina de dedesubt
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        finish(false);
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopImmediatePropagation();
        finish(document.activeElement?.dataset?.confirm !== "cancel");
      } else if (e.key === "Tab") {
        // Focusul rămâne între cele două butoane
        const btns = [...overlay.querySelectorAll("[data-confirm]")];
        const i = btns.indexOf(document.activeElement);
        e.preventDefault();
        btns[(i + (e.shiftKey ? btns.length - 1 : 1)) % btns.length]?.focus();
      }
    };
    pending = { resolve, overlay, onKey, previousFocus: document.activeElement };
    overlay.addEventListener("click", (e) => {
      const btn = e.target.closest("[data-confirm]");
      if (btn) finish(btn.dataset.confirm === "ok");
      else if (e.target === overlay) finish(false);
    });
    window.addEventListener("keydown", onKey, true);
    document.body.appendChild(overlay);
    window.lucide?.createIcons?.({ root: overlay });
    requestAnimationFrame(() => {
      overlay.classList.add("open");
      // La ștergeri, focusul pornește pe „Anulează”: un Enter apăsat din reflex nu șterge nimic
      overlay.querySelector(`[data-confirm="${danger ? "cancel" : "ok"}"]`)?.focus();
    });
  });
}
