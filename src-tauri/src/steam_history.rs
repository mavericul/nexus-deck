// Istoricul de joc din clientul Steam: ultima rulare și timpul total, per joc.
// Steam le ține în userdata/<cont>/config/localconfig.vdf, la
// UserLocalConfigStore > Software > Valve > Steam > apps > <appid> { "LastPlayed" "<unix>" "Playtime" "<minute>" }.
// Le citim la sincronizare, ca „Continuă” și timpul de joc să aibă date încă de la prima pornire.
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct History {
    /// Secunde Unix (0 = niciodată)
    pub last_played: u64,
    pub playtime_minutes: u64,
}

/// Împarte un rând VDF text în șirurile dintre ghilimele (cheie, valoare).
fn quoted(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

/// Datele din toate blocurile `"apps"` ale unui localconfig.vdf. Doar ID-urile numerice.
pub fn parse_localconfig(content: &str) -> HashMap<u32, History> {
    let mut out: HashMap<u32, History> = HashMap::new();
    let mut depth: usize = 0;
    let mut pending_key: Option<String> = None;
    // Adâncimea la care stau ID-urile jocurilor (în interiorul unui bloc "apps")
    let mut apps_depth: Option<usize> = None;
    let mut current_app: Option<u32> = None;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line == "{" {
            depth += 1;
            if let Some(key) = pending_key.take() {
                if apps_depth.is_none() && key.eq_ignore_ascii_case("apps") {
                    apps_depth = Some(depth);
                } else if apps_depth == Some(depth - 1) {
                    current_app = key.parse().ok();
                }
            }
            continue;
        }
        if line == "}" {
            if apps_depth.is_some() && apps_depth == Some(depth.saturating_sub(1)) {
                current_app = None;
            }
            if apps_depth == Some(depth) {
                apps_depth = None;
            }
            depth = depth.saturating_sub(1);
            pending_key = None;
            continue;
        }
        let parts = quoted(line);
        match parts.as_slice() {
            [key] => pending_key = Some((*key).to_string()),
            [key, value, ..] => {
                pending_key = None;
                let Some(app) = current_app else { continue };
                if apps_depth.map(|d| d + 1) != Some(depth) {
                    continue;
                }
                let Ok(n) = value.parse::<u64>() else { continue };
                let entry = out.entry(app).or_default();
                if key.eq_ignore_ascii_case("LastPlayed") {
                    entry.last_played = entry.last_played.max(n);
                } else if key.eq_ignore_ascii_case("Playtime") {
                    entry.playtime_minutes = entry.playtime_minutes.max(n);
                }
            }
            [] => pending_key = None,
        }
    }
    out.retain(|_, h| h.last_played > 0 || h.playtime_minutes > 0);
    out
}

/// Istoricul din toate conturile Steam de pe PC (pentru fiecare joc, valorile cele mai mari).
pub fn collect(steam_roots: &[std::path::PathBuf]) -> HashMap<u32, History> {
    let mut all: HashMap<u32, History> = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for root in steam_roots {
        let userdata = root.join("userdata");
        let canon = std::fs::canonicalize(&userdata).unwrap_or_else(|_| userdata.clone());
        if !seen.insert(canon) {
            continue;
        }
        let Ok(users) = std::fs::read_dir(&userdata) else { continue };
        for user in users.flatten() {
            let path = user.path().join("config/localconfig.vdf");
            merge_file(&path, &mut all);
        }
    }
    all
}

fn merge_file(path: &Path, all: &mut HashMap<u32, History>) {
    let Ok(content) = std::fs::read_to_string(path) else { return };
    for (app, h) in parse_localconfig(&content) {
        let e = all.entry(app).or_default();
        e.last_played = e.last_played.max(h.last_played);
        e.playtime_minutes = e.playtime_minutes.max(h.playtime_minutes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
"UserLocalConfigStore"
{
	"friends"
	{
		"apps"
		{
		}
	}
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"apps"
				{
					"1245620"
					{
						"LastPlayed"		"1733300000"
						"Playtime"		"8650"
						"Playtime2wks"		"1155"
						"cloud"
						{
							"last_sync_state"		"synchronized"
							"LastPlayed"		"99"
						}
					}
					"413150"
					{
						"LastPlayed"		"1700000000"
					}
					"620"
					{
						"autocloud"
						{
							"lastlaunch"		"1"
						}
					}
				}
			}
		}
	}
}
"#;

    #[test]
    fn reads_last_played_and_playtime() {
        let h = parse_localconfig(SAMPLE);
        assert_eq!(h.get(&1245620), Some(&History { last_played: 1733300000, playtime_minutes: 8650 }));
        assert_eq!(h.get(&413150), Some(&History { last_played: 1700000000, playtime_minutes: 0 }));
        // Fără date de joc: nu apare
        assert!(!h.contains_key(&620));
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn quoted_splits_key_value() {
        assert_eq!(quoted("\"LastPlayed\"\t\t\"17\""), vec!["LastPlayed", "17"]);
        assert_eq!(quoted("\"apps\""), vec!["apps"]);
        assert!(quoted("{").is_empty());
    }
}
