//! Căutarea coperților (Steam / Lutris / SteamGridDB).
//!
//! Ordinea: App ID-ul Steam al jocului, dacă îl știm (cel mai sigur); coperta pe care Lutris a
//! descărcat-o deja pe disc; SteamGridDB, cu o cheie; căutarea în magazinul Steam după titlu;
//! catalogul lutris.net (după slug sau după titlu, cu coperțile IGDB). La căutările după titlu se
//! acceptă doar un rezultat al cărui nume se potrivește cu titlul (nu editoare, coloane sonore,
//! demo-uri). Orice adresă se verifică înainte să fie întoarsă, ca o copertă care nu există să nu
//! fie raportată ca găsită.

use serde_json::Value;

const STEAM_ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";
const STEAM_CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps/";

/// Imaginile Steam pe care le folosește aplicația
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SteamAsset {
    /// Coperta verticală 600x900
    Capsule,
    /// Fundalul mare (library_hero)
    Hero,
    /// Bannerul orizontal din magazin
    Header,
}

impl SteamAsset {
    fn key(self) -> &'static str {
        match self {
            SteamAsset::Capsule => "library_capsule",
            SteamAsset::Hero => "library_hero",
            SteamAsset::Header => "header",
        }
    }
    fn legacy_file(self) -> &'static str {
        match self {
            SteamAsset::Capsule => "library_600x900.jpg",
            SteamAsset::Hero => "library_hero.jpg",
            SteamAsset::Header => "header.jpg",
        }
    }
}

/// App ID-ul Steam dintr-o adresă de imagine Steam (…/steam/apps/<id>/…) și imaginea cerută
pub fn steam_asset_in_url(url: &str) -> Option<(String, SteamAsset)> {
    let rest = &url[url.find("/steam/apps/")? + "/steam/apps/".len()..];
    let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if id.is_empty() {
        return None;
    }
    let file = rest.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let kind = if file.starts_with("library_600x900") || file.starts_with("library_capsule") {
        SteamAsset::Capsule
    } else if file.starts_with("library_hero") {
        SteamAsset::Hero
    } else if file.starts_with("header") {
        SteamAsset::Header
    } else {
        return None;
    };
    Some((id, kind))
}

/// App ID-ul Steam al unui joc: câmpul steam_app_id sau adresa steam://rungameid/<id>
pub fn steam_app_id_of(steam_app_id: Option<&str>, exe_path: &str, id: &str) -> Option<String> {
    let digits = |s: &str| -> Option<String> {
        let d: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        (!d.is_empty()).then_some(d)
    };
    steam_app_id
        .and_then(|s| digits(s.trim()))
        .or_else(|| exe_path.strip_prefix("steam://rungameid/").and_then(digits))
        .or_else(|| id.strip_prefix("steam_").and_then(digits))
}

/// Adresa actuală a unei imagini Steam. Steam ține imaginile jocurilor mai noi (sau actualizate)
/// sub o cale cu hash, iar adresa veche …/steam/apps/<id>/library_600x900.jpg dă 404 pentru ele;
/// IStoreBrowseService/GetItems întoarce numele real al fișierului.
pub async fn steam_asset_url(app_id: &str, asset: SteamAsset) -> Option<String> {
    let input = serde_json::json!({
        "ids": [{ "appid": app_id.parse::<u64>().ok()? }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true }
    });
    let url = format!(
        "https://api.steampowered.com/IStoreBrowseService/GetItems/v1?input_json={}",
        urlencoding::encode(&input.to_string())
    );
    let client = crate::http::api_client();
    if let Ok(res) = client.get(&url).send().await {
        if let Ok(json) = res.json::<Value>().await {
            let assets = &json["response"]["store_items"][0]["assets"];
            let format = assets["asset_url_format"].as_str();
            let file = assets[asset.key()].as_str();
            if let (Some(format), Some(file)) = (format, file) {
                let candidate = format!("{STEAM_ASSETS}{}", format.replace("${FILENAME}", file));
                if url_alive(&candidate).await {
                    return Some(candidate);
                }
            }
        }
    }
    // API-ul nu a răspuns sau nu are imaginea: adresa veche, dacă există
    let legacy = format!("{STEAM_CDN}{app_id}/{}", asset.legacy_file());
    url_alive(&legacy).await.then_some(legacy)
}

/// Adresa răspunde cu o imagine (HEAD; unele servere nu-l acceptă, atunci GET)
pub async fn url_alive(url: &str) -> bool {
    let client = crate::http::api_client();
    let ok = |res: &reqwest::Response| {
        res.status().is_success()
            && res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_none_or(|t| t.starts_with("image/") || t.starts_with("application/octet-stream"))
    };
    match client.head(url).send().await {
        Ok(res) if ok(&res) => true,
        Ok(res) if res.status() == reqwest::StatusCode::NOT_FOUND => false,
        _ => matches!(client.get(url).send().await, Ok(res) if ok(&res)),
    }
}

/// Coperta unui joc, după titlu
pub async fn search_cover_art(title: String) -> Result<Option<String>, String> {
    find_cover(title, None, None).await
}

/// Slug-ul Lutris al unui joc importat din Lutris („lutris:rungame/<slug>”)
pub fn lutris_slug_of(exe_path: &str) -> Option<String> {
    let slug = exe_path.strip_prefix("lutris:rungame/")?.trim();
    (!slug.is_empty() && !slug.contains('/')).then(|| slug.to_string())
}

/// Folderele de date ale lui Lutris (instalarea obișnuită, cea veche din ~/.cache și Flatpak)
fn lutris_dirs(kind: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Some(d) = dirs::data_dir() {
        out.push(d.join("lutris").join(kind));
    }
    if let Some(d) = dirs::cache_dir() {
        out.push(d.join("lutris").join(kind));
    }
    if let Some(h) = dirs::home_dir() {
        out.push(h.join(".var/app/net.lutris.Lutris/data/lutris").join(kind));
        out.push(h.join(".var/app/net.lutris.Lutris/cache/lutris").join(kind));
    }
    out
}

/// Coperta și bannerul pe care Lutris le-a descărcat deja pentru un joc (căi locale)
pub fn lutris_local_art(slug: &str) -> (Option<String>, Option<String>) {
    let find = |kind: &str| {
        lutris_dirs(kind).into_iter().find_map(|dir| {
            ["jpg", "png", "jpeg", "webp"].iter().find_map(|ext| {
                let p = dir.join(format!("{slug}.{ext}"));
                std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() > 0).then(|| p.to_string_lossy().into_owned())
            })
        })
    };
    if slug.is_empty() {
        return (None, None);
    }
    (find("coverart"), find("banners"))
}

/// Coperta din catalogul lutris.net: după slug, apoi după titlu (doar cu un nume potrivit).
/// Coperțile sunt de la IGDB; varianta la rezoluție dublă, dacă există.
async fn lutris_net(title: &str, slug: Option<&str>) -> Option<String> {
    let client = crate::http::api_client();
    let cover_of = |g: &Value| g.get("coverart").and_then(Value::as_str).filter(|u| u.starts_with("http")).map(String::from);
    let mut found: Option<String> = None;
    if let Some(slug) = slug {
        let url = format!("https://lutris.net/api/games/{}", urlencoding::encode(slug));
        if let Ok(res) = client.get(&url).send().await {
            if res.status().is_success() {
                if let Ok(j) = res.json::<Value>().await {
                    found = cover_of(&j);
                }
            }
        }
    }
    if found.is_none() && !title.is_empty() {
        let url = format!("https://lutris.net/api/games?search={}", urlencoding::encode(title));
        let json: Value = client.get(&url).send().await.ok()?.json().await.ok()?;
        let results = json.get("results").and_then(Value::as_array)?;
        let items: Vec<(String, String)> = results
            .iter()
            .enumerate()
            .filter(|(_, g)| cover_of(g).is_some())
            .filter_map(|(i, g)| Some((i.to_string(), g.get("name")?.as_str()?.to_string())))
            .collect();
        let i: usize = best_match(title, &items)?.parse().ok()?;
        found = cover_of(&results[i]);
    }
    let url = found?;
    if let Some(hi) = igdb_hires(&url) {
        if url_alive(&hi).await {
            return Some(hi);
        }
    }
    url_alive(&url).await.then_some(url)
}

/// …/media/igdb/cover_big/<id>.jpg → coperta IGDB la rezoluție dublă (528×704 în loc de 264×352)
fn igdb_hires(url: &str) -> Option<String> {
    let (_, file) = url.split_once("/igdb/cover_big/")?;
    let id = file.strip_suffix(".jpg")?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| format!("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/{id}.jpg"))
}

/// Coperta unui joc: întâi după App ID-ul Steam (dacă îl știm), apoi ce a descărcat Lutris,
/// apoi după titlu (SteamGridDB, magazinul Steam, lutris.net)
pub async fn find_cover(title: String, steam_app_id: Option<String>, lutris_slug: Option<String>) -> Result<Option<String>, String> {
    if let Some(id) = steam_app_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some(url) = steam_asset_url(id, SteamAsset::Capsule).await {
            return Ok(Some(url));
        }
    }
    let slug = lutris_slug.as_deref().filter(|s| !s.is_empty());
    if let Some(local) = slug.and_then(|s| lutris_local_art(s).0) {
        return Ok(Some(local));
    }

    let clean = clean_title(&title);
    if clean.is_empty() {
        return Ok(None);
    }

    if let Some(url) = steamgriddb(&clean).await {
        return Ok(Some(url));
    }

    // Magazinul Steam: doar un rezultat cu același nume
    let search = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        urlencoding::encode(&clean)
    );
    let client = crate::http::api_client();
    let steam_res = client.get(&search).send().await;
    let items: Vec<(String, String)> = match steam_res {
        Ok(res) => res
            .json::<Value>()
            .await
            .ok()
            .and_then(|j| j.get("items").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|it| Some((it.get("id")?.as_i64()?.to_string(), it.get("name")?.as_str()?.to_string())))
            .collect(),
        Err(e) => {
            // magazinul Steam nu răspunde: lutris.net poate totuși avea coperta
            return match lutris_net(&clean, slug).await {
                Some(url) => Ok(Some(url)),
                None => Err(e.to_string()),
            };
        }
    };
    if let Some(id) = best_match(&clean, &items) {
        if let Some(url) = steam_asset_url(&id, SteamAsset::Capsule).await {
            return Ok(Some(url));
        }
    }
    Ok(lutris_net(&clean, slug).await)
}

/// SteamGridDB, doar cu o cheie reală (STEAMGRIDDB_API_KEY); primul rezultat cu nume potrivit
async fn steamgriddb(title: &str) -> Option<String> {
    let key = std::env::var("STEAMGRIDDB_API_KEY").unwrap_or_default();
    if key.trim().is_empty() {
        return None;
    }
    let client = crate::http::api_client();
    let auth = format!("Bearer {}", key.trim());
    let url = format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{}", urlencoding::encode(title));
    let json: Value = client.get(&url).header("Authorization", &auth).send().await.ok()?.json().await.ok()?;
    let games: Vec<(String, String)> = json["data"]
        .as_array()?
        .iter()
        .filter_map(|g| Some((g.get("id")?.as_i64()?.to_string(), g.get("name")?.as_str()?.to_string())))
        .collect();
    let id = best_match(title, &games)?;
    let grids = format!("https://www.steamgriddb.com/api/v2/grids/game/{id}?dimensions=600x900");
    let json: Value = client.get(&grids).header("Authorization", &auth).send().await.ok()?.json().await.ok()?;
    for g in json["data"].as_array()?.iter().take(5) {
        if let Some(u) = g["url"].as_str() {
            if url_alive(u).await {
                return Some(u.to_string());
            }
        }
    }
    None
}

/// Titlul fără sufixe de versiune (ex. „Joc v1.2.3”) și fără spații în plus
fn clean_title(title: &str) -> String {
    let mut t = title.trim();
    for sep in [" v0.", " v1.", " v2.", " - v", " (v"] {
        if let Some(i) = t.find(sep) {
            t = &t[..i];
        }
    }
    t.trim().to_string()
}

/// Forma de comparat: litere mici, fără ™®©, „&” → „and”, doar litere și cifre între spații
fn normalize(s: &str) -> String {
    let s = s.to_lowercase().replace('&', " and ");
    let mapped: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuvintele care marchează altceva decât jocul (editor, coloană sonoră, demo…)
const EXTRAS: [&str; 22] = [
    "editor", "soundtrack", "ost", "demo", "dlc", "artbook", "art book", "season pass", "playtest", "server",
    "sdk", "benchmark", "bonus", "wallpaper", "wallpapers", "upgrade", "pack", "expansion", "tools", "tool",
    "trailer", "prologue",
];

fn has_extra(name: &str, query: &str) -> bool {
    let n = format!(" {name} ");
    let q = format!(" {query} ");
    EXTRAS.iter().any(|w| n.contains(&format!(" {w} ")) && !q.contains(&format!(" {w} ")))
}

/// Cel mai bun rezultat pentru titlu: numele identic sau aproape identic (ex. „Hades” față de
/// „Hades II” nu se potrivesc; „Witcher 3 Wild Hunt” față de „The Witcher 3: Wild Hunt” da)
fn best_match(query: &str, items: &[(String, String)]) -> Option<String> {
    let q = normalize(query);
    if q.is_empty() {
        return None;
    }
    let stop = ["the", "a", "an", "of", "edition", "game"];
    let tokens = |s: &str| -> Vec<String> { s.split(' ').filter(|w| !stop.contains(w)).map(String::from).collect() };
    let qt = tokens(&q);
    let mut best: Option<(f64, &String)> = None;
    for (id, name) in items {
        let n = normalize(name);
        if n.is_empty() || has_extra(&n, &q) {
            continue;
        }
        let score = if n == q {
            1.0
        } else {
            let nt = tokens(&n);
            if nt.is_empty() || qt.is_empty() {
                continue;
            }
            // toate cuvintele trebuie să fie în ambele titluri (ordinea nu contează),
            // cu toleranță doar pentru sufixe de ediție
            let common = qt.iter().filter(|w| nt.contains(w)).count();
            let missing_q = qt.len() - common;
            let extra_n: Vec<&String> = nt.iter().filter(|w| !qt.contains(w)).collect();
            let edition_words = ["definitive", "goty", "year", "complete", "remastered", "enhanced", "directors", "cut", "deluxe", "ultimate", "anniversary"];
            if missing_q == 0 && extra_n.iter().all(|w| edition_words.contains(&w.as_str())) {
                0.9 - 0.02 * extra_n.len() as f64
            } else if qt.len() >= 2 && nt.len() > qt.len() && nt.ends_with(&qt) {
                // prefixul seriei în fața titlului („The Elder Scrolls V: Skyrim Special Edition”)
                0.7
            } else {
                continue;
            }
        };
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn rejects_editor_and_other_games() {
        // Football Manager 2024 nu se mai vinde: căutarea întoarce doar editorul
        assert_eq!(best_match("Football Manager 2024", &items(&[("2473420", "Football Manager 2024 In-game Editor")])), None);
        assert_eq!(best_match("Hades", &items(&[("1145350", "Hades II"), ("1145360", "Hades")])), Some("1145360".into()));
        assert_eq!(best_match("Hades", &items(&[("1145350", "Hades II")])), None);
        assert_eq!(best_match("Portal 2", &items(&[("620", "Portal 2"), ("323180", "Portal 2 Sixense Perceptual Pack")])), Some("620".into()));
    }

    #[test]
    fn accepts_close_names() {
        assert_eq!(best_match("Witcher 3 Wild Hunt", &items(&[("292030", "The Witcher® 3: Wild Hunt")])), Some("292030".into()));
        assert_eq!(best_match("Cyberpunk 2077", &items(&[("2138330", "Cyberpunk 2077: Phantom Liberty"), ("1091500", "Cyberpunk 2077")])), Some("1091500".into()));
        assert_eq!(best_match("Skyrim Special Edition", &items(&[("489830", "The Elder Scrolls V: Skyrim Special Edition")])), Some("489830".into()));
        assert_eq!(best_match("Elden Ring", &items(&[("1245620", "ELDEN RING")])), Some("1245620".into()));
        assert_eq!(best_match("Batman Arkham Knight", &items(&[("208650", "Batman™: Arkham Knight"), ("1", "Batman: Arkham Knight Season Pass")])), Some("208650".into()));
    }

    #[test]
    fn steam_ids() {
        assert_eq!(steam_app_id_of(None, "steam://rungameid/2252570", "x"), Some("2252570".into()));
        assert_eq!(steam_app_id_of(Some("620"), "", ""), Some("620".into()));
        assert_eq!(steam_app_id_of(None, "/games/x.exe", "steam_413150"), Some("413150".into()));
        assert_eq!(steam_app_id_of(None, "/games/x.exe", "custom_1"), None);
        assert_eq!(
            steam_asset_in_url("https://cdn.cloudflare.steamstatic.com/steam/apps/3527290/library_600x900.jpg"),
            Some(("3527290".into(), SteamAsset::Capsule))
        );
        assert_eq!(
            steam_asset_in_url("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/620/abc/library_hero.jpg?t=1"),
            Some(("620".into(), SteamAsset::Hero))
        );
        assert_eq!(steam_asset_in_url("https://example.com/cover.jpg"), None);
    }

    #[test]
    fn lutris_helpers() {
        assert_eq!(lutris_slug_of("lutris:rungame/pro-evolution-soccer-2010").as_deref(), Some("pro-evolution-soccer-2010"));
        assert_eq!(lutris_slug_of("lutris:rungameid/12"), None);
        assert_eq!(lutris_slug_of("/games/x.exe"), None);
        assert_eq!(
            igdb_hires("https://lutris.net/media/igdb/cover_big/co3z3i.jpg").as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/co3z3i.jpg")
        );
        assert_eq!(igdb_hires("https://lutris.net/media/igdb/Hades_cover_art.webp"), None);
    }

    #[test]
    fn version_suffix() {
        assert_eq!(clean_title("Some Game v1.2.3"), "Some Game");
        assert_eq!(clean_title("  Celeste  "), "Celeste");
    }
}

#[cfg(test)]
mod live {
    // cargo test --release covers::live -- --ignored --nocapture (cere rețea)
    #[test]
    #[ignore]
    fn live_lookup() {
        use super::*;
        let run = |t: &str, id: Option<&str>| crate::events::block_on(find_cover(t.into(), id.map(String::from), None));
        println!("FM24 id   {:?}", run("Football Manager 2024", Some("2252570")));
        println!("FM24 name {:?}", run("Football Manager 2024", None));
        println!("PEAK id   {:?}", run("PEAK", Some("3527290")));
        println!("PEAK name {:?}", run("PEAK", None));
        println!("Witcher   {:?}", run("Witcher 3 Wild Hunt", None));
        println!("Hades     {:?}", run("Hades", None));
        println!("Skyrim    {:?}", run("Skyrim Special Edition", None));
        println!("Nonsense  {:?}", run("Qwzx Nonexistent Game 9000", None));
        println!("PES 2010  {:?}", run("Pro Evolution Soccer 2010", None));
        let slug = crate::events::block_on(find_cover("PES".into(), None, Some("pro-evolution-soccer-2010".into())));
        println!("PES slug  {:?}", slug);
    }
}
