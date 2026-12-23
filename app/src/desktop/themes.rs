// Theme Centre (#theme-centre-modal, initThemeCentre din main.js + themeEngine.js): galeria cu
// preseturi și teme salvate, Studio-ul (culori cu roata de culori, contrast, pattern, iconițe),
// importul / exportul .json. Tema aleasă se aplică imediat și se scrie în nexus_theme_config.

use super::*;
use crate::ui_settings::{self, PRESETS};
use serde_json::{json, Map};

/// Câmpurile de culoare din Studio, în ordinea din pagină (ultimele trei: gradientul logo-ului)
const KEYS: [&str; 8] = ["bgPrimary", "bgSecondary", "accentPrimary", "accentSecondary", "glowColor", "logoStart", "logoMid", "logoEnd"];
const LABELS: [&str; 8] = [
    "theme.bg_main",
    "theme.bg_panels",
    "theme.accent_color",
    "theme.secondary_accent",
    "theme.glow_color",
    "theme.logo_bg",
    "theme.logo_bg",
    "theme.logo_bg",
];
const PATTERNS: [&str; 11] = ["none", "dots", "dots-dense", "grid", "blueprint-grid", "diagonal", "crosshatch", "scanlines", "carbon", "plus", CUSTOM_KEY];
const CUSTOM_KEY: &str = "lucide-icons";
const CUSTOM_STORE: &str = "nexus_custom_themes";
const MAX_ICONS: usize = 3;
const SUGGESTIONS: [&str; 28] = [
    "gamepad-2", "joystick", "swords", "sword", "shield", "skull", "ghost", "crown", "trophy", "star", "heart", "zap", "flame", "rocket", "diamond",
    "hexagon", "triangle", "circle", "square", "cpu", "terminal", "code", "music", "headphones", "dices", "puzzle", "target", "sparkles",
];
const COLOR_KEYS: [&str; 12] = [
    "bgPrimary", "bgSecondary", "bgCard", "textPrimary", "textSecondary", "border", "accentPrimary", "accentSecondary", "glowColor", "logoStart", "logoMid", "logoEnd",
];

#[derive(Default)]
pub struct TcUi {
    /// activeThemeConfig
    active: Value,
    /// studioBaseTheme (pentru „Resetare Temă”)
    base: Value,
    dirty: bool,
    name: String,
    light: bool,
    colors: [String; 8],
    pattern: String,
    icons: Vec<String>,
    /// Câmpul de culoare deschis în roata de culori și valoarea ei HSV
    wheel: Option<usize>,
    hsv: (f32, f32, f32),
    /// Browserul de iconițe: categoria ("popular", "all" sau un id) și căutarea
    icon_cat: String,
    icon_query: String,
    /// Grila desenată ultima dată (categorie|căutare), ca s-o refacem doar la nevoie
    icon_key: String,
}

fn default_cfg() -> Value {
    ui_settings::preset_config("nexus-default").unwrap_or(Value::Null)
}

/// { ...THEME_PRESETS["nexus-default"], ...cfg }
fn merged(cfg: &Value) -> Value {
    let mut out = default_cfg();
    if let (Some(o), Some(c)) = (out.as_object_mut(), cfg.as_object()) {
        for (k, v) in c {
            o.insert(k.clone(), v.clone());
        }
        // Fără `pattern` salvat, presetul își păstrează pattern-ul (ca la pornire, ui_settings::theme)
        if !c.contains_key("pattern") {
            if let Some(p) = ui_settings::preset_config(&s(cfg, "id")).and_then(|p| p.get("pattern").cloned()) {
                o.insert("pattern".into(), p);
            }
        }
    }
    out
}

fn s(cfg: &Value, key: &str) -> String {
    cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn is_preset(id: &str) -> bool {
    PRESETS.iter().any(|(p, _)| *p == id)
}

fn custom_list() -> Vec<Value> {
    ui_settings::load().json(CUSTOM_STORE).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn save_list(list: &[Value]) -> Result<(), String> {
    ui_settings::set(CUSTOM_STORE, Some(&Value::Array(list.to_vec()).to_string()))
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// sanitizePatternIcons: doar nume lucide valide, fără dubluri, cel mult 3
fn sanitize_icons(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.and_then(|v| v.as_array()).into_iter().flatten() {
        let Some(n) = x.as_str() else { continue };
        let n = n.trim().to_lowercase();
        if !n.is_empty() && crate::lucide::exists(&n) && !out.contains(&n) {
            out.push(n);
        }
        if out.len() == MAX_ICONS {
            break;
        }
    }
    out
}

/// sanitizeThemeColors: culorile care nu arată ca o culoare CSS revin la tema implicită
fn sanitize(mut cfg: Value) -> Value {
    if let Some(o) = cfg.as_object_mut() {
        if o.contains_key("patternIcons") {
            let icons = sanitize_icons(o.get("patternIcons"));
            o.insert("patternIcons".into(), json!(icons));
        }
        for k in COLOR_KEYS {
            let ok = o.get(k).and_then(|v| v.as_str()).map(|v| safe_color(v.trim())).unwrap_or(true);
            if !ok {
                o.remove(k);
            }
        }
    }
    cfg
}

fn safe_color(v: &str) -> bool {
    if let Some(h) = v.strip_prefix('#') {
        return (3..=8).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    let l = v.to_lowercase();
    ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|p| l.starts_with(p))
        && l.ends_with(')')
        && l[l.find('(').unwrap() + 1..l.len() - 1].chars().all(|c| c.is_ascii_digit() || ".,% ".contains(c))
}

fn normalize_hex(v: &str) -> Option<String> {
    let h = v.trim().trim_start_matches('#');
    let full: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    (full.len() == 6 && full.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", full.to_lowercase()))
}

fn rgb(hex: &str) -> (f32, f32, f32) {
    let h = normalize_hex(hex).unwrap_or_else(|| "#1e293b".into());
    let n = u32::from_str_radix(&h[1..], 16).unwrap_or(0);
    (((n >> 16) & 255) as f32, ((n >> 8) & 255) as f32, (n & 255) as f32)
}

/// mixHexColors
fn mix(a: &str, b: &str, w: f32) -> String {
    let (r1, g1, b1) = rgb(a);
    let (r2, g2, b2) = rgb(b);
    let m = |x: f32, y: f32| (x * (1.0 - w) + y * w).round() as u8;
    format!("#{:02x}{:02x}{:02x}", m(r1, r2), m(g1, g2), m(b1, b2))
}

fn hex_to_hsv(hex: &str) -> (f32, f32, f32) {
    let (r, g, b) = rgb(&normalize_hex(hex).unwrap_or_else(|| "#6366f1".into()));
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = 0.0;
    if d != 0.0 {
        h = if max == r {
            ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
        } else if max == g {
            ((b - r) / d + 2.0) / 6.0
        } else {
            ((r - g) / d + 4.0) / 6.0
        };
    }
    (h * 360.0, if max == 0.0 { 0.0 } else { d / max }, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let hue = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match hue as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |n: f32| ((n + m) * 255.0).round() as u8;
    (f(r), f(g), f(b))
}

fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let (r, g, b) = hsv_to_rgb(h, s, v);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Roata de culori (nuanța pe unghi, saturația pe rază, la luminozitate maximă)
fn wheel_image() -> Image {
    const N: u32 = 392;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(N, N);
    let r = N as f32 / 2.0;
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let x = (i as u32 % N) as f32 + 0.5 - r;
        let y = (i as u32 / N) as f32 + 0.5 - r;
        let d = (x * x + y * y).sqrt();
        let a = (r - d + 0.5).clamp(0.0, 1.0);
        let (cr, cg, cb) = hsv_to_rgb(y.atan2(x).to_degrees(), (d / r).min(1.0), 1.0);
        *px = slint::Rgba8Pixel { r: cr, g: cg, b: cb, a: (a * 255.0) as u8 };
    }
    Image::from_rgba8(buf)
}

fn icon_image(name: &str) -> Image {
    crate::lucide::image(name)
}

/// Câte iconițe pe rând în browser (flex-wrap din aplicație, pe lățimea panoului)
const BROWSER_COLS: usize = 15;

/// renderIconBrowser: lista de categorii, grila (rânduri) și numărul de iconițe
fn render_browser(ui: &AppWindow, force: bool) {
    let d = ui.global::<Desk>();
    let Some((cat, query, icons, last)) = with_state(|st| {
        let t = &mut st.desk.tc;
        if t.icon_cat.is_empty() {
            t.icon_cat = "popular".into();
        }
        (t.icon_cat.clone(), t.icon_query.clone(), t.icons.clone(), t.icon_key.clone())
    }) else {
        return;
    };
    let cats = crate::lucide::categories();
    if d.get_tc_icon_cats().row_count() == 0 {
        let mut opts = vec![t("theme.icons_popular"), t("theme.icons_all")];
        opts.extend(cats.iter().map(|c| format!("{} ({})", c.1, c.2)));
        d.set_tc_icon_cats(strings(opts));
    }
    let idx = match cat.as_str() {
        "popular" => 0,
        "all" => 1,
        id => cats.iter().position(|c| c.0 == id).map(|i| i as i32 + 2).unwrap_or(0),
    };
    d.set_tc_icon_cat_index(idx);
    let key = format!("{cat}|{}", query.trim().to_lowercase());
    let names = crate::lucide::browse(&cat, &query, &SUGGESTIONS);
    let items: Vec<TcIcon> = names
        .iter()
        .map(|n| TcIcon { name: (*n).into(), img: icon_image(n), on: icons.iter().any(|i| i == n), removable: false })
        .collect();
    d.set_tc_icon_count(if names.is_empty() { t("theme.icons_none_found") } else { tv("theme.icons_count", &[("count", &names.len().to_string())]) }.into());
    let grid: Vec<ModelRc<TcIcon>> = rows(items, BROWSER_COLS, TcIcon::default()).into_iter().map(|r| ModelRc::new(VecModel::from(r))).collect();
    d.set_tc_sugg(ModelRc::new(VecModel::from(grid)));
    if force || key != last {
        d.set_tc_browser_gen(d.get_tc_browser_gen() + 1);
    }
    with_state(|st| st.desk.tc.icon_key = key);
}

/// Raportul de contrast WCAG între două culori
fn contrast(a: slint::Color, b: slint::Color) -> f32 {
    let lum = |c: slint::Color| {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.red()) + 0.7152 * ch(c.green()) + 0.0722 * ch(c.blue())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Avertismentul din Studio: textul secundar prea șters pe fundal (sub 4.5:1), cu o nuanță care trece
fn contrast_warning(pv: &TcCard) -> String {
    let r = contrast(pv.text2, pv.bg).min(contrast(pv.text2, pv.bg2));
    if r >= 4.5 {
        return String::new();
    }
    // Apropie textul secundar de textul principal până trece
    let (a, b) = (pv.text2, pv.text);
    let mut fix = None;
    for i in 1..=20 {
        let f = i as f32 / 20.0;
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
        let c = slint::Color::from_rgb_u8(mix(a.red(), b.red()), mix(a.green(), b.green()), mix(a.blue(), b.blue()));
        if contrast(c, pv.bg).min(contrast(c, pv.bg2)) >= 4.5 {
            fix = Some(c);
            break;
        }
    }
    let ratio = format!("{r:.1}:1");
    match fix {
        Some(c) => tv("tc.contrast_low", &[("ratio", &ratio), ("hex", &format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue()))]),
        None => tv("tc.contrast_low_nofix", &[("ratio", &ratio)]),
    }
}

fn color(hex: &str) -> slint::Color {
    ui_settings::parse_color(hex)
}

fn card(cfg: &Value, active_id: &str, custom: bool) -> TcCard {
    TcCard {
        id: s(cfg, "id").into(),
        name: s(cfg, "name").into(),
        mode: s(cfg, "mode").to_uppercase().into(),
        bg: color(&s(cfg, "bgPrimary")),
        bg2: color(&s(cfg, "bgSecondary")),
        text: color(&s(cfg, "textPrimary")),
        text2: color(&s(cfg, "textSecondary")),
        border: color(&s(cfg, "border")),
        accent: color(&s(cfg, "accentPrimary")),
        accent2: color(&s(cfg, "accentSecondary")),
        glow: color(&s(cfg, "glowColor")),
        logo1: color(&s(cfg, "logoStart")),
        logo2: color(&s(cfg, "logoMid")),
        logo3: color(&s(cfg, "logoEnd")),
        selected: s(cfg, "id") == active_id,
        custom,
        blank: false,
    }
}

/// Rânduri de câte `n` (grila din pagină), completate cu celule goale
fn rows<T: Clone>(items: Vec<T>, n: usize, blank: T) -> Vec<Vec<T>> {
    items
        .chunks(n)
        .map(|c| {
            let mut r = c.to_vec();
            r.resize(n, blank.clone());
            r
        })
        .collect()
}

pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    let active = merged(&ui_settings::load().json("nexus_theme_config").unwrap_or(Value::Null));
    if d.get_tc_wheel_img().size().width == 0 {
        d.set_tc_wheel_img(wheel_image());
    }
    with_state(|s| s.desk.tc.active = active.clone());
    let preset = is_preset(&s(&active, "id"));
    sync_studio(ui, &active, preset);
    d.set_tc_tab("gallery".into());
    render_gallery(ui);
    d.set_modal("themes".into());
}

/// applyThemeConfig: tema se vede imediat și rămâne salvată pentru aplicație
fn apply(ui: &AppWindow, cfg: &Value) -> Value {
    let theme = merged(cfg);
    if let Err(e) = ui_settings::set("nexus_theme_config", Some(&theme.to_string())) {
        dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
    }
    let colors = ui_settings::colors_from_config(&theme);
    crate::apply_theme(ui, &colors);
    let id = s(&theme, "id");
    let name = s(&theme, "name");
    with_state(|st| {
        st.desk.tc.active = theme.clone();
        // Setările rapide din Big Picture arată aceeași temă activă
        st.quick.theme_id = id.clone();
        if !is_preset(&id) {
            st.quick.saved_theme = Some((id.clone(), name.clone(), colors.clone()));
        }
    });
    theme
}

/// O temă proprie aleasă din setările rapide (Big Picture); false dacă nu e în listă
pub fn apply_custom(ui: &AppWindow, id: &str) -> bool {
    let Some(cfg) = custom_list().into_iter().find(|c| s(c, "id") == id) else { return false };
    apply(ui, &cfg);
    true
}

/// syncStudioInputs
fn sync_studio(ui: &AppWindow, cfg: &Value, preset_source: bool) {
    with_state(|st| {
        let t = &mut st.desk.tc;
        t.base = cfg.clone();
        t.light = s(cfg, "mode") == "light";
        let fallback = ["", "", "", "", "", "glowColor", "accentPrimary", "accentSecondary"];
        for (i, k) in KEYS.iter().enumerate() {
            let mut v = s(cfg, k);
            if v.is_empty() && !fallback[i].is_empty() {
                v = s(cfg, fallback[i]);
            }
            t.colors[i] = v;
        }
        t.icons = sanitize_icons(cfg.get("patternIcons"));
        if t.icons.is_empty() {
            t.icons = vec!["gamepad-2".into()];
        }
        t.pattern = cfg.get("pattern").and_then(|v| v.as_str()).unwrap_or("none").to_string();
        let built_in = is_preset(&s(cfg, "id")) || preset_source;
        let name = s(cfg, "name");
        t.name = if built_in { format!("{name} (Copy)") } else if name.is_empty() { "Custom Theme".into() } else { name };
        t.dirty = false;
        t.wheel = None;
    });
    push_studio(ui);
}

/// buildStudioThemeObject
fn build(keep_id: bool) -> Value {
    with_state(|st| {
        let t = &st.desk.tc;
        let active_id = s(&t.active, "id");
        let id = if keep_id && active_id.starts_with("custom_") { active_id } else { "unsaved_custom".into() };
        let mut o: Map<String, Value> = t.active.as_object().cloned().unwrap_or_default();
        let name = t.name.trim();
        let c = &t.colors;
        let pairs = [
            ("id", json!(id)),
            ("name", json!(if name.is_empty() { "Custom Theme" } else { name })),
            ("mode", json!(if t.light { "light" } else { "dark" })),
            ("bgPrimary", json!(c[0])),
            ("bgSecondary", json!(c[1])),
            ("bgCard", json!(c[1])),
            ("textPrimary", json!(if t.light { "#0f172a" } else { "#f8fafc" })),
            ("textSecondary", json!(if t.light { "#475569" } else { "#94a3b8" })),
            ("border", json!(mix(&c[1], &c[2], if t.light { 0.35 } else { 0.28 }))),
            ("accentPrimary", json!(c[2])),
            ("accentSecondary", json!(c[3])),
            ("glowColor", json!(c[4])),
            ("logoStart", json!(c[5])),
            ("logoMid", json!(c[6])),
            ("logoEnd", json!(c[7])),
            ("pattern", json!(t.pattern)),
            ("patternIcons", json!(t.icons)),
        ];
        for (k, v) in pairs {
            o.insert(k.into(), v);
        }
        Value::Object(o)
    })
    .unwrap_or(Value::Null)
}

/// handleCustomChange: fiecare modificare din Studio se aplică pe loc
fn changed(ui: &AppWindow) {
    let updated = build(false);
    apply(ui, &updated);
    with_state(|st| st.desk.tc.dirty = true);
    push_studio(ui);
}

fn push_studio(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some((name, light, colors, pattern, icons, dirty, wheel, hsv)) =
        with_state(|st| {
            let t = &st.desk.tc;
            (t.name.clone(), t.light, t.colors.clone(), t.pattern.clone(), t.icons.clone(), t.dirty, t.wheel, t.hsv)
        })
    else {
        return;
    };
    let preview = build(true);
    let mut pv = card(&preview, "", false);
    pv.mode = if light { "LIGHT" } else { "DARK" }.into();
    d.set_tc_contrast(contrast_warning(&pv).into());
    d.set_tc_preview(pv);
    let c2 = s(&preview, "accentSecondary");
    let glow = s(&preview, "glowColor");
    match crate::pattern::image(&pattern, &c2, &glow, &icons) {
        Some(img) => {
            d.set_tc_preview_pattern(img);
            d.set_tc_preview_has_pattern(true);
        }
        None => d.set_tc_preview_has_pattern(false),
    }
    if d.get_tc_name() != name.as_str() {
        d.set_tc_name(name.into());
    }
    d.set_tc_mode_index(if light { 1 } else { 0 });
    d.set_tc_swatches(ModelRc::new(VecModel::from(colors.iter().map(|c| color(c)).collect::<Vec<_>>())));
    let pats: Vec<TcPattern> = PATTERNS
        .iter()
        .map(|k| {
            let img = crate::pattern::image(k, &c2, &glow, &icons);
            TcPattern {
                key: (*k).into(),
                label: t(&format!("theme.pattern.{k}")).into(),
                has: img.is_some(),
                img: img.unwrap_or_default(),
                on: *k == pattern,
                blank: false,
            }
        })
        .collect();
    let blank = TcPattern { blank: true, ..Default::default() };
    d.set_tc_patterns(ModelRc::new(VecModel::from(
        rows(pats, 5, blank).into_iter().map(|r| ModelRc::new(VecModel::from(r))).collect::<Vec<_>>(),
    )));
    d.set_tc_custom_pattern(pattern == CUSTOM_KEY);
    let slots: Vec<TcIcon> = (0..MAX_ICONS)
        .map(|i| match icons.get(i) {
            Some(n) => TcIcon { name: n.into(), img: icon_image(n), on: true, removable: icons.len() > 1 },
            None => TcIcon::default(),
        })
        .collect();
    d.set_tc_slots(ModelRc::new(VecModel::from(slots)));
    if pattern == CUSTOM_KEY {
        render_browser(ui, false);
    }
    d.set_tc_dirty(dirty);
    d.set_tc_wheel_open(wheel.is_some());
    if let Some(i) = wheel {
        d.set_tc_wheel_index(i as i32);
        let label = match i {
            5 => format!("{} (Start)", t(LABELS[i])),
            6 => format!("{} (Mid)", t(LABELS[i])),
            7 => format!("{} (End)", t(LABELS[i])),
            _ => t(LABELS[i]),
        };
        d.set_tc_wheel_label(label.into());
        d.set_tc_wheel_h(hsv.0);
        d.set_tc_wheel_s(hsv.1);
        d.set_tc_wheel_v(hsv.2);
        d.set_tc_wheel_color(color(&hsv_to_hex(hsv.0, hsv.1, hsv.2)));
        d.set_tc_wheel_hue(color(&hsv_to_hex(hsv.0, hsv.1, 1.0)));
    }
}

fn render_gallery(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let active_id = with_state(|st| s(&st.desk.tc.active, "id")).unwrap_or_default();
    let presets: Vec<TcCard> = PRESETS.iter().filter_map(|(id, _)| ui_settings::preset_config(id)).map(|c| card(&c, &active_id, false)).collect();
    let customs: Vec<TcCard> = custom_list().iter().map(|c| card(&merged(c), &active_id, true)).collect();
    let blank = TcCard { blank: true, ..Default::default() };
    let to_model = |v: Vec<TcCard>| {
        ModelRc::new(VecModel::from(rows(v, 4, blank.clone()).into_iter().map(|r| ModelRc::new(VecModel::from(r))).collect::<Vec<_>>()))
    };
    d.set_tc_custom_count(customs.len() as i32);
    d.set_tc_presets(to_model(presets));
    d.set_tc_customs(to_model(customs));
}

fn tab(ui: &AppWindow, which: &str) {
    with_state(|st| st.desk.tc.wheel = None);
    ui.global::<Desk>().set_tc_tab(which.into());
    if which == "studio" {
        push_studio(ui);
    } else {
        ui.global::<Desk>().set_tc_wheel_open(false);
        render_gallery(ui);
    }
}

/// saveCustomTheme
fn save_custom(theme: &Value) -> Result<Value, String> {
    let mut list = custom_list();
    let id = s(theme, "id");
    let existing = id.starts_with("custom_") && list.iter().any(|t| s(t, "id") == id);
    let id = if existing { id } else { format!("custom_{}", now_ms()) };
    let mut entry = merged(theme);
    let name = s(theme, "name");
    let name = name.trim();
    entry["id"] = json!(id);
    entry["name"] = json!(if name.is_empty() { "My Custom Theme" } else { name });
    match list.iter().position(|t| s(t, "id") == id) {
        Some(i) => list[i] = entry.clone(),
        None => list.push(entry.clone()),
    }
    save_list(&list)?;
    Ok(entry)
}

fn set_wheel_color(ui: &AppWindow, h: f32, sat: f32, v: f32, update_hex: bool) {
    let hex = hsv_to_hex(h, sat, v);
    let Some(Some(i)) = with_state(|st| {
        st.desk.tc.hsv = (h, sat, v);
        let i = st.desk.tc.wheel?;
        st.desk.tc.colors[i] = hex.clone();
        Some(i)
    }) else {
        return;
    };
    let _ = i;
    if update_hex {
        ui.global::<Desk>().set_tc_wheel_hex(hex.to_uppercase().into());
    }
    changed(ui);
}

/// Clic sau tragere pe roată: coordonatele față de centru, în raze (-1..1)
pub fn wheel_pick(ui: &AppWindow, x: f32, y: f32) {
    let h = y.atan2(x).to_degrees().rem_euclid(360.0);
    let sat = (x * x + y * y).sqrt().min(1.0);
    let v = with_state(|st| st.desk.tc.hsv.2).unwrap_or(1.0);
    set_wheel_color(ui, h, sat, v, true);
}

pub fn wheel_value(ui: &AppWindow, v: f32) {
    let Some((h, sat, _)) = with_state(|st| st.desk.tc.hsv) else { return };
    set_wheel_color(ui, h, sat, v.clamp(0.0, 1.0), true);
}

fn set_hex(ui: &AppWindow, hex: &str, update_hex: bool) {
    if let Some(valid) = normalize_hex(hex) {
        let (h, sat, v) = hex_to_hsv(&valid);
        set_wheel_color(ui, h, sat, v, update_hex);
    }
}

pub fn action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "close" => {
            with_state(|st| st.desk.tc.wheel = None);
            d.set_tc_wheel_open(false);
            d.set_modal(SharedString::new());
        }
        "tab" => tab(ui, arg),
        "preset" | "preset-edit" => {
            let Some(p) = ui_settings::preset_config(arg) else { return };
            let active = apply(ui, &p);
            sync_studio(ui, &active, true);
            render_gallery(ui);
            if verb == "preset-edit" {
                tab(ui, "studio");
            }
        }
        "custom" | "custom-edit" => {
            let Some(found) = custom_list().into_iter().find(|c| s(c, "id") == arg) else { return };
            let active = apply(ui, &found);
            sync_studio(ui, &active, false);
            render_gallery(ui);
            if verb == "custom-edit" {
                tab(ui, "studio");
            }
        }
        "delete" => {
            let list: Vec<Value> = custom_list().into_iter().filter(|c| s(c, "id") != arg).collect();
            if let Err(e) = save_list(&list) {
                return dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
            }
            let was_active = with_state(|st| s(&st.desk.tc.active, "id") == arg).unwrap_or(false);
            if was_active {
                let active = apply(ui, &default_cfg());
                sync_studio(ui, &active, true);
            }
            render_gallery(ui);
            dtoast(ui, &t("toast.theme_deleted"), 0);
        }
        // Numele nu schimbă culorile: nu se reaplică tema (ar reface captura pentru blur și
        // câmpul ar pierde focusul după fiecare literă), se actualizează doar previzualizarea
        "name" => {
            with_state(|st| {
                st.desk.tc.name = d.get_tc_name().to_string();
                st.desk.tc.dirty = true;
            });
            push_studio(ui);
        }
        "mode" => {
            with_state(|st| st.desk.tc.light = arg == "1");
            changed(ui);
        }
        "pattern" => {
            with_state(|st| st.desk.tc.pattern = arg.to_string());
            changed(ui);
        }
        // Clic pe o sugestie: o adaugă sau o scoate (cel mult 3; a patra o înlocuiește pe ultima)
        "icon" => {
            with_state(|st| {
                let icons = &mut st.desk.tc.icons;
                if let Some(p) = icons.iter().position(|i| i == arg) {
                    if icons.len() > 1 {
                        icons.remove(p);
                    }
                } else if icons.len() < MAX_ICONS {
                    icons.push(arg.to_string());
                } else {
                    icons[MAX_ICONS - 1] = arg.to_string();
                }
            });
            changed(ui);
        }
        // Categoria și căutarea din browserul de iconițe
        "icon-cat" => {
            let i: usize = arg.parse().unwrap_or(0);
            let id = match i {
                0 => "popular".to_string(),
                1 => "all".to_string(),
                n => crate::lucide::categories().get(n - 2).map(|c| c.0.to_string()).unwrap_or_else(|| "popular".into()),
            };
            with_state(|st| st.desk.tc.icon_cat = id);
            render_browser(ui, true);
        }
        "icon-search" => {
            let q = d.get_tc_icon_query().to_string();
            with_state(|st| st.desk.tc.icon_query = q);
            render_browser(ui, true);
        }
        // Numele tastat într-un slot (iconițele de pe lucide.dev)
        "icon-set" => {
            let (i, name) = arg.split_once(':').unwrap_or((arg, ""));
            let i: usize = i.parse().unwrap_or(99);
            let name = name.trim().to_lowercase();
            if !name.is_empty() && !crate::lucide::exists(&name) {
                dtoast(ui, &tv("toast.icon_not_found", &[("name", &name)]), 3);
                push_studio(ui);
                return;
            }
            with_state(|st| {
                let icons = &mut st.desk.tc.icons;
                if name.is_empty() {
                    if i < icons.len() && icons.len() > 1 {
                        icons.remove(i);
                    }
                } else if let Some(p) = icons.iter().position(|x| *x == name) {
                    let _ = p;
                } else if i < icons.len() {
                    icons[i] = name.clone();
                } else if icons.len() < MAX_ICONS {
                    icons.push(name.clone());
                }
            });
            changed(ui);
        }
        "icon-remove" => {
            let i: usize = arg.parse().unwrap_or(99);
            with_state(|st| {
                if st.desk.tc.icons.len() > 1 && i < st.desk.tc.icons.len() {
                    st.desk.tc.icons.remove(i);
                }
            });
            changed(ui);
        }
        "swatch" => {
            let i: usize = arg.parse().unwrap_or(0).min(7);
            let open = with_state(|st| {
                if st.desk.tc.wheel == Some(i) {
                    st.desk.tc.wheel = None;
                    return false;
                }
                st.desk.tc.wheel = Some(i);
                st.desk.tc.hsv = hex_to_hsv(&st.desk.tc.colors[i]);
                true
            })
            .unwrap_or(false);
            if open {
                let hex = with_state(|st| st.desk.tc.colors[i].clone()).unwrap_or_default();
                d.set_tc_wheel_hex(normalize_hex(&hex).unwrap_or(hex).to_uppercase().into());
            }
            push_studio(ui);
        }
        "wheel-close" => {
            with_state(|st| st.desk.tc.wheel = None);
            d.set_tc_wheel_open(false);
        }
        "hex" => set_hex(ui, &d.get_tc_wheel_hex(), false),
        "wheel-preset" => set_hex(ui, arg, true),
        "reset" => {
            let base = with_state(|st| st.desk.tc.base.clone()).unwrap_or_default();
            let active = apply(ui, &base);
            sync_studio(ui, &active, is_preset(&s(&base, "id")));
            render_gallery(ui);
            dtoast(ui, &t("toast.studio_reverted"), 0);
        }
        "save" => {
            if !with_state(|st| st.desk.tc.dirty).unwrap_or(false) {
                return;
            }
            match save_custom(&build(true)) {
                Ok(saved) => {
                    let active = apply(ui, &saved);
                    sync_studio(ui, &active, false);
                    tab(ui, "gallery");
                    dtoast(ui, &tv("toast.theme_saved", &[("name", &s(&saved, "name"))]), 1);
                }
                Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        }
        "export" => export(ui),
        "import" => {
            let h = gamecfg::home();
            gamecfg::pick(
                ui,
                vec!["--getopenfilename".into(), h, "*.json".into()],
                vec!["--file-selection".into(), "--file-filter=*.json".into()],
                |ui, path| import(ui, &path),
            );
        }
        _ => {}
    }
}

/// exportThemeJson: aplicația descarcă fișierul; aici îl scriem în Descărcări
fn export(ui: &AppWindow) {
    let theme = with_state(|st| st.desk.tc.active.clone()).unwrap_or_default();
    let payload = json!({
        "schema": "nexusdeck-theme-v1",
        "exported_at": chrono_now(),
        "theme": theme,
    });
    let name = s(&theme, "name");
    let name = if name.is_empty() { "custom-theme".to_string() } else { name };
    let safe: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| ".".into());
    let path = dir.join(format!("{safe}.nexustheme.json"));
    match std::fs::write(&path, serde_json::to_string_pretty(&payload).unwrap_or_default()) {
        Ok(()) => dtoast(ui, &format!("{} {}", t("toast.theme_exported"), path.display()), 1),
        Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e.to_string())]), 2),
    }
}

fn chrono_now() -> String {
    // ISO 8601 în UTC, fără dependențe în plus
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// parseImportedThemeJson + sanitizeThemeColors; tema importată se salvează și se aplică
fn import(ui: &AppWindow, path: &str) {
    let parsed = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let data = parsed.map(|p| if p.get("theme").is_some_and(|t| t.is_object()) { p["theme"].clone() } else { p });
    let valid = data.as_ref().is_some_and(|d| d.get("bgPrimary").is_some() && d.get("accentPrimary").is_some());
    let Some(mut data) = data.filter(|_| valid) else {
        return dtoast(ui, &t("toast.theme_invalid"), 2);
    };
    if s(&data, "name").is_empty() {
        data["name"] = json!("Imported Theme");
    }
    let mut imported = sanitize(merged(&data));
    imported["id"] = json!(format!("custom_{}", now_ms()));
    match save_custom(&imported) {
        Ok(saved) => {
            let active = apply(ui, &saved);
            sync_studio(ui, &active, false);
            tab(ui, "gallery");
            dtoast(ui, &tv("toast.theme_imported", &[("name", &s(&saved, "name"))]), 1);
        }
        Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
    }
}
