// Setările interfeței (tema, limba, Launcher Config, starea Big Picture-ului etc.).
//
// Stau în ~/.config/nexusdeck/settings.json, lângă games.json: un obiect cheie → text, cu aceleași
// chei ca în localStorage-ul aplicației 1.x (nexusdeck_ui_config, nexus_language, ...). La prima
// pornire, dacă fișierul lipsește, setările se importă o singură dată din localStorage-ul
// WebView-ului aplicației Tauri (o bază SQLite din ~/.local/share/com.andrei.nexus-deck), ca tema,
// limba și restul să rămână cele de până acum. După import, localStorage-ul nu mai e atins.

use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct UiSettings {
    /// De unde s-au citit setările (pentru mesajul din consolă)
    pub source: Option<PathBuf>,
    pub values: HashMap<String, String>,
}

impl UiSettings {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn json(&self, key: &str) -> Option<Value> {
        self.get(key).and_then(|s| serde_json::from_str(s).ok())
    }
}

/// ~/.config/nexusdeck/settings.json (NEXUSDECK_SETTINGS îl poate muta, pentru teste)
pub fn settings_path() -> PathBuf {
    if let Ok(p) = std::env::var("NEXUSDECK_SETTINGS") {
        return PathBuf::from(p);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("nexusdeck").join("settings.json")
}

fn read_file(path: &Path) -> Option<HashMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let Value::Object(map) = serde_json::from_str::<Value>(&text).ok()? else { return None };
    Some(
        map.into_iter()
            .map(|(k, v)| {
                let v = match v {
                    Value::String(s) => s,
                    other => other.to_string(),
                };
                (k, v)
            })
            .collect(),
    )
}

/// Scriere atomică (fișier temporar + rename), cu cheile sortate ca fișierul să fie ușor de citit
fn write_file(path: &Path, values: &HashMap<String, String>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let sorted: std::collections::BTreeMap<&String, &String> = values.iter().collect();
    let text = serde_json::to_string_pretty(&sorted).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Importul din aplicația 1.x: localStorage-ul WebView-ului, dacă există
fn import_from_webview() -> Option<(PathBuf, HashMap<String, String>)> {
    for path in candidates() {
        if let Some(values) = read_db(&path) {
            if values.keys().any(|k| k.starts_with("nexus")) {
                return Some((path, values));
            }
        }
    }
    None
}

fn candidates() -> Vec<PathBuf> {
    if let Ok(p) = std::env::var("NEXUSDECK_LOCALSTORAGE") {
        return vec![PathBuf::from(p)];
    }
    let mut roots = Vec::new();
    if let Some(data) = dirs::data_local_dir() {
        roots.push(data.join("com.andrei.nexus-deck"));
        roots.push(data.join("nexus-deck"));
    }
    let mut found = Vec::new();
    for root in roots {
        walk(&root, 0, &mut found);
    }
    // Cel mai recent modificat întâi
    found.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    found
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth + 1, out);
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        // Formatul vechi: localstorage/<origine>.localstorage; cel nou: .../LocalStorage/localstorage.sqlite3
        if name.ends_with(".localstorage") || name == "localstorage.sqlite3" {
            out.push(p);
        }
    }
}

/// Valorile sunt blob-uri UTF-16LE (WebKit), uneori UTF-8 / Latin-1
fn decode(bytes: &[u8]) -> String {
    let zeros_odd = bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if bytes.len() >= 2 && bytes.len() % 2 == 0 && zeros_odd * 3 >= bytes.len() / 2 {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

fn read_db(path: &Path) -> Option<HashMap<String, String>> {
    // Copie (cu jurnalul WAL), ca aplicația pornită să nu fie deranjată de un lock
    let tmp = std::env::temp_dir().join(format!("nexusdeck-bp-ls-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok()?;
    let db = tmp.join("ls.sqlite");
    std::fs::copy(path, &db).ok()?;
    for ext in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{ext}", path.display()));
        if side.is_file() {
            let _ = std::fs::copy(&side, PathBuf::from(format!("{}{ext}", db.display())));
        }
    }
    let result = (|| {
        let conn = rusqlite::Connection::open(&db).ok()?;
        let mut stmt = conn.prepare("SELECT key, value FROM ItemTable").ok()?;
        let rows = stmt
            .query_map([], |row| {
                let key: String = row.get(0)?;
                let value = match row.get_ref(1)? {
                    rusqlite::types::ValueRef::Blob(b) => decode(b),
                    rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).to_string(),
                    _ => String::new(),
                };
                Ok((key, value))
            })
            .ok()?;
        Some(rows.flatten().collect::<HashMap<_, _>>())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Scrie (sau șterge, cu `None`) o cheie în settings.json
pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
    let path = settings_path();
    let mut values = if path.is_file() { read_file(&path).ok_or("settings.json nu poate fi citit")? } else { load().values };
    match value {
        Some(v) => values.insert(key.to_string(), v.to_string()),
        None => values.remove(key),
    };
    write_file(&path, &values)
}

/// Setările din settings.json; la prima pornire le importă din aplicația 1.x și creează fișierul
pub fn load() -> UiSettings {
    let path = settings_path();
    if path.is_file() {
        return match read_file(&path) {
            Some(values) => UiSettings { source: Some(path), values },
            None => {
                eprintln!("[nexusdeck] {} nu e un JSON valid; folosesc setările implicite", path.display());
                UiSettings { source: None, values: HashMap::new() }
            }
        };
    }
    match import_from_webview() {
        Some((from, values)) => {
            let source = match write_file(&path, &values) {
                Ok(()) => {
                    eprintln!("[nexusdeck] setările au fost importate din {} în {}", from.display(), path.display());
                    path
                }
                Err(e) => {
                    eprintln!("[nexusdeck] importul setărilor nu a putut fi salvat: {e}");
                    from
                }
            };
            UiSettings { source: Some(source), values }
        }
        None => UiSettings { source: None, values: HashMap::new() },
    }
}

// ---------------------------------------------------------------------------------------------
// Tema: aceleași preseturi ca src/themeEngine.js
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct ThemeColors {
    pub light: bool,
    pub bg_primary: String,
    pub bg_secondary: String,
    pub bg_card: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub border: String,
    pub accent: String,
    pub accent2: String,
    pub glow: String,
    pub logo: [String; 3],
    /// Pattern-ul de fundal (cheile din BACKGROUND_PATTERNS / iconițe) și iconițele lucide alese
    pub pattern: String,
    pub pattern_icons: Vec<String>,
}

/// Pattern-ul implicit al fiecărui preset (câmpul `pattern` din THEME_PRESETS)
fn preset_pattern(id: &str) -> &'static str {
    match id {
        "cyber-crimson" => "grid",
        "emerald-matrix" | "sakura-blossom" => "dots",
        "mint-breeze" => "diagonal",
        _ => "none",
    }
}

fn preset(id: &str) -> Option<[&'static str; 13]> {
    // mode, bgPrimary, bgSecondary, bgCard, textPrimary, textSecondary, border, accent, accent2, glow, logoStart, logoMid, logoEnd
    Some(match id {
        "quiet-console" => ["dark", "#0c0d10", "#13151a", "#13151a", "#e8eaf0", "#9aa1b0", "#262a33", "#6474f2", "#2dd4bf", "#6474f2", "#8b97ff", "#6474f2", "#2dd4bf"],
        "quiet-console-light" => ["light", "#f4f5f7", "#ffffff", "#ffffff", "#14161b", "#525866", "#d9dce3", "#4453d6", "#0f8f80", "#4453d6", "#6474f2", "#4453d6", "#0f8f80"],
        "nexus-default" => ["dark", "#020617", "#0f172a", "#0f172a", "#f8fafc", "#94a3b8", "#1e293b", "#6366f1", "#06b6d4", "#a855f7", "#a855f7", "#4f46e5", "#06b6d4"],
        "cyber-crimson" => ["dark", "#090408", "#160a12", "#180b14", "#fff1f2", "#fda4af", "#3b1226", "#e11d48", "#f97316", "#f43f5e", "#f43f5e", "#be123c", "#fb923c"],
        "emerald-matrix" => ["dark", "#020c08", "#061c14", "#072017", "#ecfdf5", "#6ee7b7", "#064e3b", "#10b981", "#22d3ee", "#34d399", "#10b981", "#059669", "#06b6d4"],
        "nordic-frost" => ["dark", "#191d24", "#242933", "#2e3440", "#eceff4", "#d8dee9", "#3b4252", "#5e81ac", "#88c0d0", "#81a1c1", "#88c0d0", "#5e81ac", "#b48ead"],
        "daylight-clean" => ["light", "#f1f5f9", "#ffffff", "#ffffff", "#0f172a", "#475569", "#cbd5e1", "#4f46e5", "#0284c7", "#7c3aed", "#9333ea", "#4f46e5", "#06b6d4"],
        "sakura-blossom" => ["light", "#fdf2f8", "#ffffff", "#ffffff", "#500724", "#9d174d", "#fbcfe8", "#db2777", "#f43f5e", "#ec4899", "#f472b6", "#db2777", "#fb7185"],
        "mint-breeze" => ["light", "#ecfdf5", "#ffffff", "#ffffff", "#064e3b", "#047857", "#a7f3d0", "#059669", "#0d9488", "#10b981", "#34d399", "#059669", "#06b6d4"],
        _ => return None,
    })
}

/// Preseturile, în ordinea din aplicație: (id, nume)
pub const PRESETS: [(&str, &str); 9] = [
    // Întâi cele dark, apoi cele light, fiecare grup după contrastul text/fundal (descrescător)
    ("nexus-default", "Nexus Dark (Default)"),
    ("emerald-matrix", "Emerald Matrix"),
    ("cyber-crimson", "Cyber Crimson"),
    ("quiet-console", "Quiet Console"),
    ("nordic-frost", "Nordic Frost"),
    ("quiet-console-light", "Quiet Console Light"),
    ("daylight-clean", "Daylight Clean"),
    ("sakura-blossom", "Sakura Blossom"),
    ("mint-breeze", "Mint Breeze"),
];

/// Culorile unui preset (pentru setările rapide)
pub fn preset_theme(id: &str) -> ThemeColors {
    let empty = UiSettings { source: None, values: HashMap::new() };
    theme(&empty, Some(id)).1
}

pub fn theme(settings: &UiSettings, override_id: Option<&str>) -> (String, ThemeColors) {
    let saved = settings.json("nexus_theme_config").unwrap_or(Value::Null);
    let id = override_id
        .map(str::to_string)
        .or_else(|| saved.get("id").and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_else(|| "nexus-default".into());
    let base = preset(&id).or_else(|| preset("nexus-default")).unwrap();
    // Valorile salvate (teme proprii sau modificate în Studio) au prioritate, doar fără --theme
    let use_saved = override_id.is_none();
    let pick = |key: &str, i: usize| -> String {
        if use_saved {
            if let Some(v) = saved.get(key).and_then(|v| v.as_str()).filter(|v| v.starts_with('#')) {
                return v.to_string();
            }
        }
        base[i].to_string()
    };
    let mode = if use_saved { saved.get("mode").and_then(|v| v.as_str()).unwrap_or(base[0]).to_string() } else { base[0].to_string() };
    let glow = pick("glowColor", 9);
    let colors = ThemeColors {
        light: mode == "light",
        bg_primary: pick("bgPrimary", 1),
        bg_secondary: pick("bgSecondary", 2),
        bg_card: pick("bgCard", 3),
        text_primary: pick("textPrimary", 4),
        text_secondary: pick("textSecondary", 5),
        border: pick("border", 6),
        accent: pick("accentPrimary", 7),
        accent2: pick("accentSecondary", 8),
        logo: [
            if use_saved { saved.get("logoStart").and_then(|v| v.as_str()).map(str::to_string) } else { None }.unwrap_or_else(|| base[10].to_string()),
            pick("logoMid", 11),
            pick("logoEnd", 12),
        ],
        glow,
        pattern: if use_saved { saved.get("pattern").and_then(|v| v.as_str()).map(str::to_string) } else { None }
            .unwrap_or_else(|| preset_pattern(&id).to_string()),
        pattern_icons: if use_saved {
            saved.get("patternIcons").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
        } else {
            Vec::new()
        },
    };
    let name = if use_saved { saved.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string() } else { id.clone() };
    (name, colors)
}

/// Presetul ca obiectul din THEME_PRESETS (ce scrie aplicația în nexus_theme_config)
pub fn preset_config(id: &str) -> Option<Value> {
    let p = preset(id)?;
    let name = PRESETS.iter().find(|(i, _)| *i == id).map(|(_, n)| *n).unwrap_or(id);
    Some(serde_json::json!({
        "id": id, "name": name, "mode": p[0],
        "bgPrimary": p[1], "bgSecondary": p[2], "bgCard": p[3],
        "textPrimary": p[4], "textSecondary": p[5], "border": p[6],
        "accentPrimary": p[7], "accentSecondary": p[8], "glowColor": p[9],
        "logoStart": p[10], "logoMid": p[11], "logoEnd": p[12],
        "pattern": preset_pattern(id),
    }))
}

/// Culorile unei configurații de temă (nexus_theme_config sau o temă custom)
pub fn colors_from_config(cfg: &Value) -> ThemeColors {
    let mut values = HashMap::new();
    values.insert("nexus_theme_config".to_string(), cfg.to_string());
    theme(&UiSettings { source: None, values }, None).1
}

pub fn parse_color(hex: &str) -> slint::Color {
    let h = hex.trim_start_matches('#');
    let full: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    let n = u32::from_str_radix(&full[..full.len().min(6)], 16).unwrap_or(0x6366f1);
    slint::Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

// ---------------------------------------------------------------------------------------------
// Traduceri: ui/i18n.json (en / ro; cheile cu sufixul _win sunt variantele pentru Windows)
// ---------------------------------------------------------------------------------------------

/// Limbile interfeței: cod, nume în limba respectivă, steag (ui/icons/flags/<cod>.svg)
pub const LANGUAGES: [(&str, &str); 9] = [
    ("en", "English (UK)"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("uk", "Українська"),
];

/// Codul limbii, sau "en" pentru un cod necunoscut
pub fn normalize_lang(lang: &str) -> &'static str {
    LANGUAGES.iter().find(|(c, _)| *c == lang).map(|(c, _)| *c).unwrap_or("en")
}

pub struct I18n {
    lang: HashMap<String, String>,
    en: HashMap<String, String>,
    code: &'static str,
}

impl I18n {
    pub fn new(language: &str) -> Self {
        let all: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(include_str!("../ui/i18n.json")).unwrap_or_default();
        let en = all.get("en").cloned().unwrap_or_default();
        let code = normalize_lang(language);
        let lang = all.get(code).cloned().unwrap_or_else(|| en.clone());
        I18n { lang, en, code }
    }

    pub fn t(&self, key: &str) -> String {
        // Pe Windows, varianta „_win” a textului, unde există (data-i18n-win din aplicație)
        if crate::win_ui() {
            let win = format!("{key}_win");
            if let Some(v) = self.lang.get(&win).or_else(|| self.en.get(&win)) {
                return v.clone();
            }
        }
        self.lang.get(key).or_else(|| self.en.get(key)).cloned().unwrap_or_else(|| key.to_string())
    }

    /// Forma de plural după {count} (regulile CLDR): „<cheie>.one”, „<cheie>.few” (polonă,
    /// ucraineană: 2–4, 22–24…) și „<cheie>.many” (română: „20 de jocuri”; polonă și ucraineană:
    /// 5–21, 25…). Cheia simplă e forma generală, folosită și când varianta lipsește.
    fn plural_key(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let Some(n) = vars.iter().find(|(k, _)| *k == "count").and_then(|(_, v)| v.trim().parse::<u64>().ok()) else {
            return key.to_string();
        };
        let Some(form) = plural_form(self.code, n) else { return key.to_string() };
        let k = format!("{key}.{form}");
        if self.lang.contains_key(&k) { k } else { key.to_string() }
    }

    pub fn tv(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let mut s = self.t(&self.plural_key(key, vars));
        for (k, v) in vars {
            s = s.replace(&format!("{{{k}}}"), &crate::core_msgs::localize(v));
        }
        s
    }
}

/// Forma de plural a lui n în limba dată; None = forma generală
pub fn plural_form(code: &str, n: u64) -> Option<&'static str> {
    let (m10, m100) = (n % 10, n % 100);
    match code {
        "ro" => {
            if n == 1 {
                Some("one")
            } else if n != 0 && !(1..=19).contains(&m100) {
                Some("many")
            } else {
                None
            }
        }
        "fr" => (n <= 1).then_some("one"),
        "pl" | "uk" => {
            if (code == "pl" && n == 1) || (code == "uk" && m10 == 1 && m100 != 11) {
                Some("one")
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Some("few")
            } else {
                None
            }
        }
        _ => (n == 1).then_some("one"),
    }
}

#[cfg(test)]
mod plural_tests {
    use super::I18n;

    #[test]
    fn game_counts() {
        let en = I18n::new("en");
        let ro = I18n::new("ro");
        let c = |i: &I18n, n: u64| i.tv("sidebar.games_count", &[("count", &n.to_string())]);
        assert_eq!(c(&en, 1), "1 game");
        assert_eq!(c(&en, 4), "4 games");
        assert_eq!(c(&ro, 1), "1 joc");
        assert_eq!(c(&ro, 0), "0 jocuri");
        assert_eq!(c(&ro, 19), "19 jocuri");
        assert_eq!(c(&ro, 20), "20 de jocuri");
        assert_eq!(c(&ro, 102), "102 jocuri");
        assert_eq!(c(&ro, 120), "120 de jocuri");
        // fără variantă de plural: textul obișnuit
        assert_eq!(ro.tv("emu.folders_created", &[("count", "21")]), "Foldere create: 21");
        let pl = I18n::new("pl");
        assert_eq!(c(&pl, 1), "1 gra");
        assert_eq!(c(&pl, 3), "3 gry");
        assert_eq!(c(&pl, 5), "5 gier");
        assert_eq!(c(&pl, 12), "12 gier");
        assert_eq!(c(&pl, 22), "22 gry");
        let uk = I18n::new("uk");
        assert_eq!(c(&uk, 21), "21 гра");
        assert_eq!(c(&uk, 11), "11 ігор");
        assert_eq!(c(&uk, 3), "3 гри");
        let fr = I18n::new("fr");
        assert_eq!(c(&fr, 0), "0 jeu");
        assert_eq!(c(&fr, 2), "2 jeux");
    }

    /// Fiecare limbă are toate cheile din engleză și aceleași {variabile}
    #[test]
    fn all_languages_complete() {
        let all: std::collections::HashMap<String, std::collections::HashMap<String, String>> =
            serde_json::from_str(include_str!("../ui/i18n.json")).unwrap();
        let en = &all["en"];
        let vars = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split('}').next()).map(str::to_string).collect();
            v.sort();
            v.dedup();
            v
        };
        for (code, _) in super::LANGUAGES {
            let l = all.get(code).unwrap_or_else(|| panic!("lipsește limba {code}"));
            for (k, v) in en {
                if k.ends_with(".one") {
                    continue;
                }
                let t = l.get(k).unwrap_or_else(|| panic!("{code}: lipsește {k}"));
                assert_eq!(vars(v), vars(t), "{code}: variabile diferite la {k}");
            }
        }
    }
}
