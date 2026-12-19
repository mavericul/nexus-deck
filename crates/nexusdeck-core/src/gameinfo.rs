// Informații despre un joc pentru pagina lui: descriere scurtă, dezvoltator, editor, data lansării și
// genuri. Sursa principală e magazinul Steam (descrierea e tradusă când dezvoltatorul a tradus-o);
// pentru jocurile care nu sunt pe Steam, introducerea paginii de pe PCGamingWiki.

use serde::Serialize;

#[derive(Debug, Default, Serialize, Clone, PartialEq)]
pub struct GameInfo {
    pub description: String,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub release: String,
    pub genres: Vec<String>,
    /// "steam" sau "pcgamingwiki"
    pub source: String,
    pub url: String,
}

/// Lungimea maximă a descrierii (se taie la sfârșitul unei propoziții)
const MAX_DESCRIPTION: usize = 700;

pub async fn fetch(client: &reqwest::Client, app_id: Option<String>, title: String, lang: String) -> Option<GameInfo> {
    let app_id = app_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()));
    if let Some(id) = app_id {
        if let Some(info) = from_steam(client, &id, &lang).await {
            return Some(info);
        }
    }
    from_pcgamingwiki(client, &title).await
}

async fn from_steam(client: &reqwest::Client, app_id: &str, lang: &str) -> Option<GameInfo> {
    let l = match lang {
        "ro" => "romanian",
        "de" => "german",
        "fr" => "french",
        "it" => "italian",
        "es" => "spanish",
        "pt" => "portuguese",
        "pl" => "polish",
        "uk" => "ukrainian",
        _ => "english",
    };
    let url = format!("https://store.steampowered.com/api/appdetails?appids={app_id}&l={l}");
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    let data = &json[app_id]["data"];
    if !json[app_id]["success"].as_bool().unwrap_or(false) {
        return None;
    }
    let description = clean_html(data["short_description"].as_str().unwrap_or(""));
    if description.is_empty() {
        return None;
    }
    let list = |key: &str| -> Vec<String> {
        data[key]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(|s| clean_html(s)).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    };
    let genres = data["genres"]
        .as_array()
        .map(|a| a.iter().filter_map(|g| g["description"].as_str()).map(|s| s.to_string()).collect())
        .unwrap_or_default();
    Some(GameInfo {
        description: truncate_sentence(&description, MAX_DESCRIPTION),
        developers: list("developers"),
        publishers: list("publishers"),
        release: data["release_date"]["date"].as_str().unwrap_or("").trim().to_string(),
        genres,
        source: "steam".into(),
        url: format!("https://store.steampowered.com/app/{app_id}/"),
    })
}

async fn from_pcgamingwiki(client: &reqwest::Client, title: &str) -> Option<GameInfo> {
    let clean_title = title.replace(['™', '®', '©'], "").trim().to_string();
    if clean_title.is_empty() {
        return None;
    }
    let url = format!(
        "https://www.pcgamingwiki.com/w/api.php?action=query&titles={}&redirects=1&prop=revisions&rvprop=content&rvsection=0&format=json",
        urlencoding::encode(&clean_title)
    );
    let json: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    let pages = json["query"]["pages"].as_object()?;
    let (page_id, page) = pages.iter().next()?;
    if page_id == "-1" {
        return None;
    }
    let wikitext = page["revisions"][0]["*"].as_str()?;
    let page_title = page["title"].as_str().unwrap_or(&clean_title).to_string();
    let mut info = parse_pcgw(wikitext)?;
    info.url = format!("https://www.pcgamingwiki.com/wiki/{}", urlencoding::encode(&page_title.replace(' ', "_")));
    Some(info)
}

/// Extrage descrierea și datele din infobox din wikitext-ul secțiunii 0 a unei pagini PCGamingWiki.
pub fn parse_pcgw(wikitext: &str) -> Option<GameInfo> {
    let intro = template_param(wikitext, "introduction").map(|s| clean_wikitext(&s)).unwrap_or_default();
    if intro.is_empty() {
        return None;
    }
    let genres = template_param(wikitext, "genres")
        .map(|s| clean_wikitext(&s))
        .map(|s| s.split(',').map(|g| g.trim().to_string()).filter(|g| !g.is_empty()).collect())
        .unwrap_or_default();
    Some(GameInfo {
        description: truncate_sentence(&intro, MAX_DESCRIPTION),
        developers: row_values(wikitext, "Infobox game/row/developer", 0),
        publishers: row_values(wikitext, "Infobox game/row/publisher", 0),
        release: row_values(wikitext, "Infobox game/row/date", 1).into_iter().next().unwrap_or_default(),
        genres,
        source: "pcgamingwiki".into(),
        url: String::new(),
    })
}

/// Valoarea parametrului `|name = ...` dintr-un șablon: până la următorul parametru sau la sfârșitul
/// șablonului, ținând cont de șabloanele și legăturile imbricate.
fn template_param(text: &str, name: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut search = 0;
    while let Some(rel) = text[search..].find('|') {
        let start = search + rel + 1;
        search = start;
        let rest = &text[start..];
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if !trimmed.starts_with(name) {
            continue;
        }
        let after_name = trimmed[name.len()..].trim_start_matches([' ', '\t']);
        if !after_name.starts_with('=') {
            continue;
        }
        let value_start = text.len() - after_name.len() + 1;
        let mut depth = 0i32;
        let mut i = value_start;
        // Comparații pe octeți: `{`, `[`, `|` sunt ASCII, deci nu cad niciodată în mijlocul unui caracter UTF-8
        let pair = |i: usize, a: u8| bytes[i] == a && bytes.get(i + 1) == Some(&a);
        while i < bytes.len() {
            if pair(i, b'{') || pair(i, b'[') {
                depth += 1;
                i += 2;
                continue;
            }
            if pair(i, b'}') || pair(i, b']') {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                i += 2;
                continue;
            }
            if depth == 0 && bytes[i] == b'|' {
                break;
            }
            i += 1;
        }
        let value = text[value_start..i].trim().to_string();
        return if value.is_empty() { None } else { Some(value) };
    }
    None
}

/// Valorile de pe poziția `index` din toate apariațiile `{{template|a|b...}}`
fn row_values(text: &str, template: &str, index: usize) -> Vec<String> {
    let needle = format!("{{{{{template}|");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = text[from..].find(&needle) {
        let start = from + pos + needle.len();
        let end = text[start..].find("}}").map(|e| start + e).unwrap_or(text.len());
        from = end;
        if let Some(v) = text[start..end].split('|').nth(index) {
            let v = clean_wikitext(v);
            if !v.is_empty() && !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// Wikitext → text simplu: fără referințe, șabloane, comentarii și formatare; legăturile devin textul lor.
pub fn clean_wikitext(s: &str) -> String {
    let mut text = s.to_string();
    // <!-- comentarii -->
    while let Some(a) = text.find("<!--") {
        let end = text[a..].find("-->").map(|e| a + e + 3).unwrap_or(text.len());
        text.replace_range(a..end, "");
    }
    // <ref>...</ref> și <ref .../>
    while let Some(a) = text.find("<ref") {
        let tag_end = match text[a..].find('>') {
            Some(e) => a + e,
            None => break,
        };
        let end = if text[..tag_end].ends_with('/') {
            tag_end + 1
        } else {
            text[tag_end..].find("</ref>").map(|e| tag_end + e + 6).unwrap_or(tag_end + 1)
        };
        text.replace_range(a..end, "");
    }
    // {{șabloane}}, inclusiv imbricate
    loop {
        let Some(open) = text.find("{{") else { break };
        let bytes = text.as_bytes();
        let mut depth = 0;
        let mut i = open;
        let mut close = None;
        while i + 1 < bytes.len() {
            if bytes[i] == b'{' && bytes[i + 1] == b'{' {
                depth += 1;
                i += 2;
            } else if bytes[i] == b'}' && bytes[i + 1] == b'}' {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            } else {
                i += 1;
            }
        }
        text.replace_range(open..close.unwrap_or(text.len()), "");
    }
    // [[Țintă|text]] → text, [[Text]] → Text (fără prefixe ca „Company:”)
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(a) = rest.find("[[") {
        out.push_str(&rest[..a]);
        let inner_start = a + 2;
        match rest[inner_start..].find("]]") {
            Some(e) => {
                let inner = &rest[inner_start..inner_start + e];
                let shown = inner.rsplit('|').next().unwrap_or(inner);
                let shown = if inner.contains('|') { shown } else { shown.rsplit(':').next().unwrap_or(shown) };
                out.push_str(shown);
                rest = &rest[inner_start + e + 2..];
            }
            None => {
                rest = &rest[inner_start..];
            }
        }
    }
    out.push_str(rest);
    // [http://adresa text] → text
    let mut text = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(a) = rest.find("[http") {
        text.push_str(&rest[..a]);
        match rest[a..].find(']') {
            Some(e) => {
                let inner = &rest[a + 1..a + e];
                if let Some(sp) = inner.find(' ') {
                    text.push_str(&inner[sp + 1..]);
                }
                rest = &rest[a + e + 1..];
            }
            None => {
                rest = &rest[a + 1..];
            }
        }
    }
    text.push_str(rest);
    let text = text.replace("'''", "").replace("''", "");
    clean_html(&text)
}

/// Fără etichete HTML, cu entitățile uzuale decodate și spațiile comprimate.
pub fn clean_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&ndash;", "–")
        .replace("&mdash;", "—")
        .replace("&amp;", "&");
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // Fără spațiu înaintea semnelor de punctuație rămase după eliminarea etichetelor / referințelor
    collapsed.replace(" .", ".").replace(" ,", ",").replace(" ;", ";").replace(" :", ":")
}

/// Taie textul la ultima propoziție întreagă care încape în `max` caractere.
pub fn truncate_sentence(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    match cut.rfind(['.', '!', '?']) {
        Some(p) if p > max / 3 => cut[..=p].to_string(),
        _ => format!("{}…", cut.trim_end()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{{stub}}
{{Infobox game
|cover        = Cyberpunk 2077 cover.jpg
|developers   =
{{Infobox game/row/developer|CD Projekt Red}}
{{Infobox game/row/porter|Something|macOS}}
|publishers   =
{{Infobox game/row/publisher|CD Projekt}}
|release dates=
{{Infobox game/row/date|Windows|December 10, 2020}}
{{Infobox game/row/date|OS X|July 17, 2025}}
|genres       = Action, [[Genre:RPG|RPG]], Open world
|steam appid  = 1091500
}}

{{Introduction
|introduction      = '''''Cyberpunk 2077''''' is an open-world [[Genre:RPG|RPG]] developed by [[Company:CD Projekt Red|CD Projekt Red]], set in Night City.<ref>{{Refurl|url=https://example.com|title=x}}</ref> It is based on the ''Cyberpunk'' tabletop game.{{cn}} See [https://cyberpunk.net the official site].

|release history   = Released on December 10, 2020.

|current state     = Patch 2.3.
}}
"#;

    #[test]
    fn parses_pcgw_intro_and_infobox() {
        let info = parse_pcgw(SAMPLE).expect("info");
        assert_eq!(
            info.description,
            "Cyberpunk 2077 is an open-world RPG developed by CD Projekt Red, set in Night City. It is based on the Cyberpunk tabletop game. See the official site."
        );
        assert_eq!(info.developers, vec!["CD Projekt Red"]);
        assert_eq!(info.publishers, vec!["CD Projekt"]);
        assert_eq!(info.release, "December 10, 2020");
        assert_eq!(info.genres, vec!["Action", "RPG", "Open world"]);
        assert_eq!(info.source, "pcgamingwiki");
    }

    #[test]
    fn no_intro_means_no_info() {
        assert_eq!(parse_pcgw("{{Infobox game\n|genres = RPG\n}}"), None);
        assert_eq!(parse_pcgw("{{Introduction\n|introduction = \n|release history = x\n}}"), None);
    }

    #[test]
    fn handles_non_ascii_text() {
        let w = "{{Introduction\n|introduction = '''Pokémon™''' — an RPG{{cn}} with “quotes”.\n|release history = ț\n}}";
        assert_eq!(parse_pcgw(w).unwrap().description, "Pokémon™ — an RPG with “quotes”.");
    }

    #[test]
    fn cleans_html_and_entities() {
        assert_eq!(clean_html("Fight &amp; <b>survive</b> in &quot;Night City&quot;."), "Fight & survive in \"Night City\".");
    }

    #[test]
    fn truncates_at_sentence() {
        let s = "One sentence here. Another sentence that is quite a bit longer than the first one.";
        assert_eq!(truncate_sentence(s, 40), "One sentence here.");
        assert_eq!(truncate_sentence("short", 40), "short");
    }
}
