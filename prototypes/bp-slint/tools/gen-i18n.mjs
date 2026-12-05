// Regenerează ui/i18n.json din src/i18n.js (aceleași texte ca aplicația).
// Rulare din rădăcina repo-ului:  node prototypes/bp-slint/tools/gen-i18n.mjs
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

globalThis.localStorage = { getItem: () => null };
Object.defineProperty(globalThis, "navigator", { value: { userAgent: "", platform: "" }, configurable: true });
const here = dirname(fileURLToPath(import.meta.url));
const { TRANSLATIONS } = await import(join(here, "../../../src/i18n.js"));
writeFileSync(join(here, "../ui/i18n.json"), JSON.stringify(TRANSLATIONS));
console.log("ui/i18n.json:", Object.keys(TRANSLATIONS).join(", "));
