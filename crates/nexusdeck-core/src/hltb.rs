//! Cât durează un joc, de pe HowLongToBeat.
//!
//! HowLongToBeat nu are un API public: se folosește căutarea site-ului (`/api/search/site`),
//! cu tokenul pe care îl dă `/api/search/site/init`, la fel ca pagina lor de căutare.
//! Dacă își schimbă site-ul, căutarea eșuează în liniște și pagina jocului nu arată nimic.
use serde_json::{json, Value};

const BASE: &str = "https://howlongtobeat.com";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HltbTimes {
    pub game_id: u64,
    pub name: String,
    /// Secunde: povestea principală, poveste + extra, completionist (0 = necunoscut)
    pub main: u64,
    pub plus: u64,
    pub full: u64,
}

impl HltbTimes {
    pub fn url(&self) -> String {
        format!("{BASE}/game/{}", self.game_id)
    }

    pub fn to_json(&self) -> Value {
        json!({ "id": self.game_id, "name": self.name, "main": self.main, "plus": self.plus, "full": self.full })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(HltbTimes {
            game_id: v["id"].as_u64()?,
            name: v["name"].as_str().unwrap_or("").to_string(),
            main: v["main"].as_u64().unwrap_or(0),
            plus: v["plus"].as_u64().unwrap_or(0),
            full: v["full"].as_u64().unwrap_or(0),
        })
    }
}

fn norm(t: &str) -> String {
    crate::savepaths::norm_title(&t.replace(['™', '®', '©'], ""))
}

/// Titlul fără sufixe de ediție, pentru căutare
fn search_title(title: &str) -> String {
    let mut t = title.replace(['™', '®', '©', ':', '-', '–'], " ");
    for suffix in ["game of the year edition", "goty edition", "definitive edition", "deluxe edition", "complete edition", "enhanced edition", "remastered"] {
        if let Some(i) = t.to_lowercase().find(suffix) {
            t.truncate(i);
        }
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Alege rezultatul cu titlul identic, altfel pe cel care începe la fel, altfel primul
pub fn pick_result(data: &[Value], title: &str) -> Option<HltbTimes> {
    let want = norm(title);
    let parse = |v: &Value| -> Option<HltbTimes> {
        Some(HltbTimes {
            game_id: v["game_id"].as_u64()?,
            name: v["game_name"].as_str().unwrap_or("").to_string(),
            main: v["comp_main"].as_u64().unwrap_or(0),
            plus: v["comp_plus"].as_u64().unwrap_or(0),
            full: v["comp_100"].as_u64().unwrap_or(0),
        })
    };
    let names = |v: &Value| [v["game_name"].as_str().unwrap_or(""), v["game_alias"].as_str().unwrap_or("")].map(norm);
    data.iter()
        .find(|v| names(v).iter().any(|n| !n.is_empty() && *n == want))
        .or_else(|| data.iter().find(|v| names(v).iter().any(|n| !n.is_empty() && (want.starts_with(n.as_str()) || n.starts_with(&want)))))
        .or_else(|| data.first())
        .and_then(parse)
        .filter(|t| t.main > 0 || t.plus > 0 || t.full > 0)
}

/// Caută jocul pe HowLongToBeat. `Ok(None)`: nu s-a găsit; `Err`: rețea sau site schimbat.
pub async fn lookup(title: String) -> Result<Option<HltbTimes>, String> {
    let q = search_title(&title);
    if q.is_empty() {
        return Ok(None);
    }
    let client = crate::http::api_client();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let init: Value = client
        .get(format!("{BASE}/api/search/site/init?t={now}"))
        .header("Referer", format!("{BASE}/"))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let token = init["token"].as_str().ok_or("no token")?.to_string();
    let body = json!({
        "searchType": "games",
        "searchTerms": q.split(' ').collect::<Vec<_>>(),
        "searchPage": 1,
        "size": 20,
        "searchOptions": {
            "games": {
                "userId": 0,
                "platform": "",
                "sortCategory": "popular",
                "rangeCategory": "main",
                "rangeTime": { "min": null, "max": null },
                "gameplay": { "perspective": "", "flow": "", "genre": "" },
                "year": "",
                "modifier": ""
            },
            "users": { "sortCategory": "postcount" },
            "lists": { "sortCategory": "follows" },
            "filter": "",
            "sort": 0,
            "randomizer": 0
        },
        "useCache": true
    });
    let resp = client
        .post(format!("{BASE}/api/search/site"))
        .header("Content-Type", "application/json")
        .header("x-auth-token", token)
        .header("Referer", format!("{BASE}/"))
        .header("Origin", BASE)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let data = v["data"].as_array().ok_or("unexpected response")?;
    Ok(pick_result(data, &title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_matching_title() {
        let data = vec![
            json!({"game_id": 1, "game_name": "Hades", "comp_main": 80000, "comp_plus": 0, "comp_100": 0}),
            json!({"game_id": 2, "game_name": "Hades II", "game_alias": "", "comp_main": 90000, "comp_plus": 150000, "comp_100": 300000}),
        ];
        let t = pick_result(&data, "Hades II™").unwrap();
        assert_eq!(t.game_id, 2);
        assert_eq!(t.plus, 150000);
        assert_eq!(pick_result(&data, "Hades").unwrap().game_id, 1);
        // Fără timp: nu se afișează
        assert!(pick_result(&[json!({"game_id": 3, "game_name": "X", "comp_main": 0})], "X").is_none());
        let back = HltbTimes::from_json(&t.to_json()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn cleans_search_title() {
        assert_eq!(search_title("The Witcher 3: Wild Hunt – Game of the Year Edition"), "The Witcher 3 Wild Hunt");
        assert_eq!(search_title("DOOM Eternal™ Deluxe Edition"), "DOOM Eternal");
    }
}
