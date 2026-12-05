//! Căutarea coperților (SteamGridDB / Steam).


pub async fn search_cover_art(
    title: String,
) -> Result<Option<String>, String> {
    let clean_title = title
    .split("v0.")
    .next().unwrap_or(&title)
    .split("v1.")
    .next().unwrap_or(&title)
    .trim();

    // Poți folosi o cheie publică sau poți introduce propria cheie de SteamGridDB
    // Notă: SteamGridDB oferă o cheie de test/publică sau utilizatorii își pot genera una gratuit.
    // Cheia de mai jos era un placeholder: fiecare căutare făcea o cerere sortită eșecului (401)
    // înainte de fallback-ul Steam. SteamGridDB se folosește doar cu o cheie reală.
    let api_key = std::env::var("STEAMGRIDDB_API_KEY").unwrap_or_default();

    // 1. Căutăm ID-ul jocului după titlu pe SteamGridDB
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        urlencoding::encode(clean_title)
    );

    let client = &crate::http::api_client();

    let req = if api_key.trim().is_empty() {
        Err(())
    } else {
        client.get(&search_url)
    .header("Authorization", format!("Bearer {}", api_key))
    .send()
    .await
    .map_err(|_| ())
    };

    if let Ok(res) = req {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(data) = json.get("data").and_then(|d| d.as_array()) {
                if let Some(first_game) = data.first() {
                    if let Some(game_id) = first_game.get("id").and_then(|id| id.as_i64()) {

                        // 2. Dacă am găsit jocul, cerem cea mai bună posteră/ocopertă (Grid 600x900)
                        let grids_url = format!(
                            "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900",
                            game_id
                        );

                        if let Ok(grid_res) = client.get(&grids_url)
                            .header("Authorization", format!("Bearer {}", api_key))
                            .send()
                            .await
                            {
                                if let Ok(grid_json) = grid_res.json::<serde_json::Value>().await {
                                    if let Some(grids_data) = grid_json.get("data").and_then(|d| d.as_array()) {
                                        if let Some(first_grid) = grids_data.first() {
                                            if let Some(url) = first_grid.get("url").and_then(|u| u.as_str()) {
                                                return Ok(Some(url.to_string()));
                                            }
                                        }
                                    }
                                }
                            }
                    }
                }
            }
        }
    }

    // Fallback: Dacă SteamGridDB nu întoarce nimic, încercăm vechea metodă prin Steam Store API
    let fallback_url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        urlencoding::encode(clean_title)
    );

    if let Ok(res) = client.get(&fallback_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(items) = json.get("items").and_then(|i| i.as_array()) {
                if let Some(first) = items.first() {
                    if let Some(id) = first.get("id").and_then(|id| id.as_i64()) {
                        return Ok(Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                            id
                        )));
                    }
                }
            }
        }
    }

    Ok(None)
}
