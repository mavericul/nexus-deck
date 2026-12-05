//! Metadate despre jocuri: titluri și ID-uri Steam, rating ProtonDB, descrierea jocului.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::gameinfo;

pub async fn get_steam_app_title(
    app_id: String,
) -> Result<Option<String>, String> {
    match app_id.as_str() {
        "7" => return Ok(Some("Steamworks Common Redistributables".to_string())),
        "218" => return Ok(Some("Source SDK Base 2007".to_string())),
        "480" => return Ok(Some("Spacewar".to_string())),
        "760" => return Ok(Some("Steam Community".to_string())),
        "1007" => return Ok(Some("Steam Client".to_string())),
        _ => {}
    }

    let store_url = format!(
        "https://store.steampowered.com/api/appdetails?appids={}&filters=basic",
        app_id
    );

    if let Ok(res) = crate::http::api_client().get(&store_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(app_data) = json.get(&app_id) {
                let success = app_data.get("success").and_then(|s| s.as_bool()).unwrap_or(false);
                if success {
                    if let Some(data) = app_data.get("data") {
                        if let Some(name) = data.get("name").and_then(|n| n.as_str()) {
                            return Ok(Some(name.to_string()));
                        }
                    }
                }
            }
        }
    }

    let community_url = format!("https://steamcommunity.com/actions/SearchApps/{}", app_id);
    if let Ok(res) = crate::http::api_client().get(&community_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(arr) = json.as_array() {
                for item in arr {
                    let id_match = item.get("appid").and_then(|i| i.as_str()).unwrap_or("");
                    if id_match == app_id {
                        if let Some(name) = item.get("name").and_then(|n| n.as_str()) {
                            return Ok(Some(name.to_string()));
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}

pub fn normalize_game_title(s: &str) -> String {
    s.to_lowercase()
    .replace('™', "")
    .replace('®', "")
    .replace('©', "")
    .chars()
    .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
    .collect::<String>()
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

pub fn strip_edition_suffix(norm: &str) -> String {
    let suffixes = [
        " premium edition",
        " standard edition",
        " definitive edition",
        " game of the year edition",
        " game of the year",
        " goty edition",
        " goty",
        " complete edition",
        " deluxe edition",
        " gold edition",
        " director s cut",
        " directors cut",
        " enhanced edition",
        " enhanced",
        " ultimate edition",
    ];
    let mut cleaned = norm.to_string();
    for suffix in suffixes {
        if let Some(stripped) = cleaned.strip_suffix(suffix) {
            cleaned = stripped.trim().to_string();
        }
    }
    cleaned
}

pub fn titles_match(candidate: &str, target_norm: &str, target_base: &str) -> bool {
    let cand_norm = normalize_game_title(candidate);
    if cand_norm.is_empty() {
        return false;
    }
    let cand_base = strip_edition_suffix(&cand_norm);
    cand_norm == target_norm
    || cand_norm == target_base
    || cand_base == target_norm
    || cand_base == target_base
}

pub fn extract_pcgw_steam_appid(wikitext: &str) -> Option<String> {
    let lower = wikitext.to_lowercase();
    let idx = lower.find("steam appid")?;
    let after_key = &wikitext[idx + "steam appid".len()..];
    let eq_idx = after_key.find('=')?;
    let after_eq = &after_key[eq_idx + 1..];
    let line_end = after_eq.find(['\n', '|', '}']).unwrap_or(after_eq.len());
    let val_str = after_eq[..line_end].trim();

    for part in val_str.split(',') {
        let digits: String = part
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    None
}

pub async fn resolve_steam_app_id(
    title: String,
) -> Result<Option<String>, String> {
    let norm = normalize_game_title(&title);
    if norm.is_empty() {
        return Ok(None);
    }
    let base_title = strip_edition_suffix(&norm);

    // 1. Mapări instant pentru jocuri delistate de pe Steam sau ediții speciale Epic
    let known_id: Option<&str> = match base_title.as_str() {
        "fall guys" | "fall guys ultimate knockout" => Some("1097150"),
        "rocket league" => Some("252950"),
        "grand theft auto v" | "gta v" | "gta 5" => Some("271590"),
        "grand theft auto v enhanced" => Some("3240220"),
        _ => None,
    };

    if let Some(id) = known_id {
        return Ok(Some(id.to_string()));
    }

    // 2. Steam Store Search (jocuri active pe Steam)
    let mut search_terms = vec![base_title.clone()];
    if norm != base_title {
        search_terms.push(norm.clone());
    }

    for term in &search_terms {
        let store_url = format!(
            "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
            urlencoding::encode(term)
        );
        if let Ok(res) = crate::http::api_client().get(&store_url).send().await {
            if let Ok(json) = res.json::<serde_json::Value>().await {
                if let Some(items) = json["items"].as_array() {
                    for item in items {
                        let name = item["name"].as_str().unwrap_or("");
                        if titles_match(name, &norm, &base_title) {
                            if let Some(id) = item["id"].as_i64() {
                                return Ok(Some(id.to_string()));
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. PCGamingWiki MediaWiki API cu redirects=1 (rezolvă orice joc PC, inclusiv delisted)
    let clean_wiki_title = title
    .replace('™', "")
    .replace('®', "")
    .replace('©', "")
    .trim()
    .to_string();

    let pcgw_url = format!(
        "https://www.pcgamingwiki.com/w/api.php?action=query&titles={}&redirects=1&prop=revisions&rvprop=content&rvsection=0&format=json",
        urlencoding::encode(&clean_wiki_title)
    );

    if let Ok(res) = crate::http::api_client().get(&pcgw_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(pages) = json["query"]["pages"].as_object() {
                for (page_id, page_val) in pages {
                    if page_id == "-1" {
                        continue;
                    }
                    if let Some(revs) = page_val["revisions"].as_array() {
                        if let Some(first_rev) = revs.first() {
                            if let Some(wikitext) = first_rev["*"].as_str() {
                                if let Some(app_id) = extract_pcgw_steam_appid(wikitext) {
                                    return Ok(Some(app_id));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}


/// Descrierea și datele unui joc pentru pagina lui (Steam, apoi PCGamingWiki).
pub async fn get_game_info(
    app_id: Option<String>,
    title: String,
    lang: String,
) -> Result<Option<gameinfo::GameInfo>, String> {
    Ok(gameinfo::fetch(&crate::http::api_client(), app_id, title, lang).await)
}

pub async fn get_protondb_tier(
    app_id: String,
) -> Result<Option<String>, String> {
    let clean_id = app_id.trim();
    if clean_id.is_empty() {
        return Ok(None);
    }

    let pdb_url = format!(
        "https://www.protondb.com/api/v1/reports/summaries/{}.json",
        clean_id
    );

    if let Ok(res) = crate::http::api_client().get(&pdb_url).send().await {
        if res.status().is_success() {
            if let Ok(json) = res.json::<serde_json::Value>().await {
                for key in ["tier", "trendingTier", "bestReportedTier"] {
                    if let Some(t) = json[key].as_str() {
                        let lower = t.to_lowercase();
                        if matches!(
                            lower.as_str(),
                                    "platinum" | "gold" | "silver" | "bronze" | "borked"
                        ) {
                            return Ok(Some(lower));
                        }
                    }
                }
            }
        }
    }

    let store_url = format!(
        "https://store.steampowered.com/api/appdetails?appids={}&filters=platforms",
        clean_id
    );

    if let Ok(res) = crate::http::api_client().get(&store_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if json[clean_id]["data"]["platforms"]["linux"]
                .as_bool()
                .unwrap_or(false)
                {
                    return Ok(Some("native".to_string()));
                }
        }
    }

    Ok(None)
}


pub const NETWORK_CONCURRENCY: usize = 4;

#[derive(Deserialize)]
pub struct ProtonDbRatingRequest {
    pub id: String,
    pub title: String,
    pub app_id: Option<String>,
}

#[derive(Serialize)]
pub struct ProtonDbRatingResult {
    pub tier: Option<String>,
    pub app_id: Option<String>,
}

pub async fn rate_one_game(
    game: &ProtonDbRatingRequest,
) -> ProtonDbRatingResult {
    let mut app_id = game
        .app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    // Joc fără Steam App ID (Epic, GOG, Lutris): îl căutăm după titlu
    if app_id.is_none() {
        app_id = resolve_steam_app_id(game.title.clone())
            .await
            .ok()
            .flatten();
    }

    let tier = match app_id.clone() {
        Some(id) => get_protondb_tier(id).await.ok().flatten(),
        None => None,
    };

    ProtonDbRatingResult { tier, app_id }
}

/// Rezolvă rating-ul ProtonDB pentru mai multe jocuri deodată, cu concurență limitată.
/// Întoarce o intrare pentru FIECARE joc procesat; `tier: None` înseamnă "nu s-au găsit date".
/// Dacă nu există conexiune la internet, întoarce eroare (nu marchează nimic ca "fără date").
pub async fn fetch_protondb_ratings(
    games: Vec<ProtonDbRatingRequest>,
) -> Result<HashMap<String, ProtonDbRatingResult>, String> {
    if games.is_empty() {
        return Ok(HashMap::new());
    }

    // O singură cerere de verificare: dacă picăm aici suntem offline, iar rezultatele
    // "negative" de mai jos ar fi false.
    crate::http::api_client()
        .get("https://store.steampowered.com/api/appdetails?appids=480&filters=basic")
        .send()
        .await
        .map_err(|e| format!("Fără conexiune la Steam/ProtonDB: {}", e))?;

    let total = games.len();
    let queue = Arc::new(games);
    let next_index = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<HashMap<String, ProtonDbRatingResult>>> =
        Arc::new(Mutex::new(HashMap::with_capacity(total)));

    let mut workers = Vec::new();
    for _ in 0..NETWORK_CONCURRENCY.min(total) {
        let queue = Arc::clone(&queue);
        let next_index = Arc::clone(&next_index);
        let results = Arc::clone(&results);

        workers.push(tokio::spawn(async move {
            loop {
                let i = next_index.fetch_add(1, Ordering::Relaxed);
                let Some(game) = queue.get(i) else {
                    break;
                };
                let rating = rate_one_game(game).await;
                if let Ok(mut map) = results.lock() {
                    map.insert(game.id.clone(), rating);
                }
            }
        }));
    }

    for worker in workers {
        let _ = worker.await;
    }

    let map = match results.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => HashMap::new(),
    };
    Ok(map)
}

#[derive(Serialize)]
pub struct SteamTitleInfo {
    pub name: String,
    pub cover_url: Option<String>,
}

/// Rezolvă numele (și coperta) pentru mai multe Steam App ID-uri deodată.
/// Întoarce doar ID-urile pentru care s-a găsit un nume.
pub async fn resolve_steam_titles(
    app_ids: Vec<String>,
) -> Result<HashMap<String, SteamTitleInfo>, String> {
    let mut ids: Vec<String> = app_ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        .collect();
    ids.sort();
    ids.dedup();

    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let total = ids.len();
    let queue = Arc::new(ids);
    let next_index = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<HashMap<String, SteamTitleInfo>>> =
        Arc::new(Mutex::new(HashMap::with_capacity(total)));

    let mut workers = Vec::new();
    for _ in 0..NETWORK_CONCURRENCY.min(total) {
        let queue = Arc::clone(&queue);
        let next_index = Arc::clone(&next_index);
        let results = Arc::clone(&results);

        workers.push(tokio::spawn(async move {
            loop {
                let i = next_index.fetch_add(1, Ordering::Relaxed);
                let Some(id) = queue.get(i) else {
                    break;
                };
                let name = get_steam_app_title(id.clone())
                    .await
                    .ok()
                    .flatten();
                if let Some(name) = name {
                    let info = SteamTitleInfo {
                        name,
                        cover_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                            id
                        )),
                    };
                    if let Ok(mut map) = results.lock() {
                        map.insert(id.clone(), info);
                    }
                }
            }
        }));
    }

    for worker in workers {
        let _ = worker.await;
    }

    let map = match results.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => HashMap::new(),
    };
    Ok(map)
}
